use crate::commands::gh::body_compare::comment_bodies_equal;
use crate::commands::gh::pr_review::error::PrReviewError;
use crate::commands::gh::pr_review::markdown::ParsedThreadsFile;
use crate::commands::gh::pr_review::models::{Comment, PrData, ReviewThread};
use crate::infra::github::post_attempt::PostAttempt;
use crate::infra::github::{GitHubClient, created_at_is_at_or_after_attempt};

/// An action to apply to GitHub during push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyAction {
    PostReply {
        thread_id: String,
        in_reply_to: i64,
        body: String,
    },
    ResolveThread {
        thread_id: String,
        thread_node_id: String,
    },
}

/// A conflict detected between local and remote state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadConflict {
    pub thread_id: String,
    pub path: String,
    pub reason: String,
}

/// Represents the set of changes to apply from local edits to GitHub.
#[derive(Debug, PartialEq, Eq)]
pub struct ReplyChangeSet {
    pub actions: Vec<ReplyAction>,
    pub conflicts: Vec<ThreadConflict>,
}

impl ReplyChangeSet {
    /// Detect changes between local parsed data and remote state.
    #[cfg(test)]
    pub fn detect(
        local: &ParsedThreadsFile,
        remote: &PrData,
        pulled_at: &str,
        current_user: &str,
    ) -> Self {
        Self::detect_with_retry(
            local,
            remote,
            pulled_at,
            current_user,
            &std::collections::HashMap::new(),
        )
    }

    pub fn detect_with_retry(
        local: &ParsedThreadsFile,
        remote: &PrData,
        pulled_at: &str,
        current_user: &str,
        post_attempts: &std::collections::HashMap<String, PostAttempt>,
    ) -> Self {
        let mut actions = Vec::new();
        let mut conflicts = Vec::new();

        for local_thread in &local.threads {
            let remote_thread = remote
                .threads
                .iter()
                .find(|t| t.id.as_deref() == Some(&local_thread.thread_id));

            let remote_thread = match remote_thread {
                Some(t) => t,
                None => continue,
            };

            let action_start = actions.len();
            let attempt = post_attempts.get(&local_thread.thread_id);

            // Detect draft reply
            // A retry can find the reply on GitHub while the local draft is still unchanged.
            if let Some(draft) = &local_thread.draft_reply
                && let Some(root) = remote_thread.root_comment()
                && !remote_thread
                    .replies()
                    .iter()
                    .any(|reply| is_retry_reply(reply, draft, current_user, attempt))
            {
                actions.push(ReplyAction::PostReply {
                    thread_id: local_thread.thread_id.clone(),
                    in_reply_to: root.database_id,
                    body: draft.clone(),
                });
            }

            // Detect resolve change (only unresolved -> resolved)
            if local_thread.resolve
                && !remote_thread.is_resolved
                && let Some(node_id) = &remote_thread.id
            {
                actions.push(ReplyAction::ResolveThread {
                    thread_id: local_thread.thread_id.clone(),
                    thread_node_id: node_id.clone(),
                });
            }

            // New comments matter only when this thread has an action to apply.
            if actions.len() > action_start
                && has_new_comments_since(
                    remote_thread,
                    pulled_at,
                    local_thread.draft_reply.as_deref(),
                    current_user,
                    attempt,
                )
            {
                conflicts.push(ThreadConflict {
                    thread_id: local_thread.thread_id.clone(),
                    path: local_thread.path.clone(),
                    reason: "New comments added since last pull".to_string(),
                });
            }
        }

        Self { actions, conflicts }
    }

    /// Check whether there are any changes to apply.
    pub fn has_changes(&self) -> bool {
        !self.actions.is_empty()
    }

    /// Check whether there are any conflicts.
    pub fn has_conflicts(&self) -> bool {
        !self.conflicts.is_empty()
    }

    pub fn recovered_reply_threads(
        local: &ParsedThreadsFile,
        remote: &PrData,
        current_user: &str,
        post_attempts: &std::collections::HashMap<String, PostAttempt>,
    ) -> Vec<String> {
        local
            .threads
            .iter()
            .filter(|thread| {
                let (Some(draft), Some(attempt)) = (
                    thread.draft_reply.as_deref(),
                    post_attempts.get(&thread.thread_id),
                ) else {
                    return false;
                };
                comment_bodies_equal(draft, &attempt.body)
                    && remote
                        .threads
                        .iter()
                        .find(|remote_thread| {
                            remote_thread.id.as_deref() == Some(&thread.thread_id)
                        })
                        .is_some_and(|remote_thread| {
                            remote_thread.replies().iter().any(|reply| {
                                is_retry_reply(reply, draft, current_user, Some(attempt))
                            })
                        })
            })
            .map(|thread| thread.thread_id.clone())
            .collect()
    }

    /// Display the change summary to stdout.
    pub fn display(&self) {
        if self.actions.is_empty() {
            println!("No changes to push.");
            return;
        }

        let reply_count = self
            .actions
            .iter()
            .filter(|a| matches!(a, ReplyAction::PostReply { .. }))
            .count();
        let resolve_count = self
            .actions
            .iter()
            .filter(|a| matches!(a, ReplyAction::ResolveThread { .. }))
            .count();

        println!("Changes to push:");
        if reply_count > 0 {
            println!("  - {reply_count} reply(ies) to post");
        }
        if resolve_count > 0 {
            println!("  - {resolve_count} thread(s) to resolve");
        }

        if !self.conflicts.is_empty() {
            println!("\nConflicts detected:");
            for conflict in &self.conflicts {
                println!(
                    "  - Thread {} ({}): {}",
                    conflict.thread_id, conflict.path, conflict.reason
                );
            }
        }
    }

    /// Format conflict details as a string (for error reporting).
    pub fn format_conflicts(&self) -> String {
        self.conflicts
            .iter()
            .map(|c| format!("  - {} ({}): {}", c.thread_id, c.path, c.reason))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Apply all actions to GitHub.
    /// Actions are executed in order: replies first, then resolves.
    pub async fn apply(
        &self,
        client: &GitHubClient,
        owner: &str,
        repo: &str,
        pr_number: u64,
        post_attempt_path: &std::path::Path,
        post_attempts: &mut std::collections::HashMap<String, PostAttempt>,
    ) -> Result<(), PrReviewError> {
        // Post replies first
        for action in &self.actions {
            if let ReplyAction::PostReply {
                thread_id,
                in_reply_to,
                body,
            } = action
            {
                let attempt = PostAttempt::reuse_or_start(post_attempts.get(thread_id), body);
                post_attempts.insert(thread_id.clone(), attempt);
                crate::infra::github::post_attempt::write(post_attempt_path, post_attempts)
                    .map_err(|error| PrReviewError::StorageWriteError {
                        path: post_attempt_path.display().to_string(),
                        details: error.to_string(),
                    })?;
                client
                    .reply_to_pr_review_comment(owner, repo, pr_number, *in_reply_to, body)
                    .await
                    .map_err(|e| PrReviewError::ReplyPostFailed {
                        thread_id: thread_id.clone(),
                        details: e.to_string(),
                    })?;
            }
        }

        // Then resolve threads
        for action in &self.actions {
            if let ReplyAction::ResolveThread {
                thread_id,
                thread_node_id,
            } = action
            {
                client
                    .resolve_review_thread(thread_node_id)
                    .await
                    .map_err(|e| PrReviewError::ResolveFailed {
                        thread_id: thread_id.clone(),
                        details: e.to_string(),
                    })?;
            }
        }

        Ok(())
    }
}

/// Check if a reply is the current user's post of `draft`, created in or after the second
/// the attempt started.
///
/// Uses `chrono::DateTime` parsing to handle format differences (e.g.,
/// fractional seconds) that would break lexicographic string comparison.
fn is_retry_reply(
    reply: &Comment,
    draft: &str,
    current_user: &str,
    attempt: Option<&PostAttempt>,
) -> bool {
    reply.reply_to.is_some()
        && comment_bodies_equal(&reply.body, draft)
        && reply.author_login() == current_user
        && attempt.is_some_and(|attempt| {
            comment_bodies_equal(&reply.body, &attempt.body) && {
                chrono::DateTime::parse_from_rfc3339(&reply.created_at).is_ok_and(|created_at| {
                    created_at_is_at_or_after_attempt(
                        &created_at.with_timezone(&chrono::Utc),
                        &attempt.started_at,
                    )
                })
            }
        })
}

fn has_new_comments_since(
    thread: &ReviewThread,
    pulled_at: &str,
    retry_reply_body: Option<&str>,
    current_user: &str,
    attempt: Option<&PostAttempt>,
) -> bool {
    let Ok(pulled_at_dt) = chrono::DateTime::parse_from_rfc3339(pulled_at) else {
        return false;
    };
    thread.comments.nodes.iter().any(|c| {
        let is_retry_reply =
            retry_reply_body.is_some_and(|body| is_retry_reply(c, body, current_user, attempt));
        !is_retry_reply
            && chrono::DateTime::parse_from_rfc3339(&c.created_at).is_ok_and(|dt| dt > pulled_at_dt)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::gh::pr_review::markdown::ParsedThread;
    use crate::commands::gh::pr_review::markdown::serializer::ThreadsFrontmatter;
    use crate::commands::gh::pr_review::models::{
        Comment,
        comment::{Author, PullRequestReview},
        thread::CommentsNode,
    };
    use rstest::rstest;

    fn make_comment(id: i64, author: &str, created_at: &str) -> Comment {
        Comment {
            database_id: id,
            author: Some(Author {
                login: author.to_string(),
            }),
            body: "comment".to_string(),
            created_at: created_at.to_string(),
            path: Some("src/main.rs".to_string()),
            line: Some(10),
            start_line: None,
            original_line: None,
            original_start_line: None,
            diff_hunk: None,
            reply_to: None,
            pull_request_review: Some(PullRequestReview { database_id: 100 }),
        }
    }

    fn make_reply(id: i64, author: &str, created_at: &str, body: &str) -> Comment {
        let mut comment = make_comment(id, author, created_at);
        comment.body = body.to_string();
        comment.reply_to = Some(crate::commands::gh::pr_review::models::comment::ReplyTo {});
        comment
    }

    fn make_remote_thread(
        node_id: &str,
        comments: Vec<Comment>,
        is_resolved: bool,
    ) -> ReviewThread {
        ReviewThread {
            id: Some(node_id.to_string()),
            is_resolved,
            diff_side: None,
            start_diff_side: None,
            comments: CommentsNode { nodes: comments },
        }
    }

    fn make_local_thread(
        thread_id: &str,
        resolve: bool,
        draft_reply: Option<&str>,
    ) -> ParsedThread {
        ParsedThread {
            thread_id: thread_id.to_string(),
            path: "src/main.rs".to_string(),
            line: Some(10),
            resolve,
            draft_reply: draft_reply.map(|s| s.to_string()),
        }
    }

    fn make_parsed_file(threads: Vec<ParsedThread>) -> ParsedThreadsFile {
        ParsedThreadsFile {
            frontmatter: ThreadsFrontmatter {
                pr: 42,
                repo: "fohte/armyknife".to_string(),
                pulled_at: "2024-01-15T10:00:00Z".to_string(),
                submit: false,
            },
            reviews: vec![],
            threads,
        }
    }

    #[rstest]
    fn test_detect_no_changes() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", false, None)]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![make_comment(1, "user", "2024-01-15T09:00:00Z")],
                false,
            )],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert!(!changeset.has_changes());
        assert!(!changeset.has_conflicts());
    }

    #[rstest]
    fn test_detect_draft_reply() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", false, Some("My reply"))]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![make_comment(1, "user", "2024-01-15T09:00:00Z")],
                false,
            )],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert!(changeset.has_changes());
        assert_eq!(changeset.actions.len(), 1);
        assert!(matches!(
            &changeset.actions[0],
            ReplyAction::PostReply { body, in_reply_to: 1, .. } if body == "My reply"
        ));
    }

    #[rstest]
    #[case::reply_after_attempt_is_a_retry(
        "2024-01-15T10:01:00Z",
        Some("2024-01-15T10:00:00.400Z"),
        false
    )]
    #[case::reply_in_same_second_is_a_retry(
        "2024-01-15T10:00:00Z",
        Some("2024-01-15T10:00:00.400Z"),
        false
    )]
    #[case::older_matching_reply_is_postable(
        "2024-01-15T09:59:59Z",
        Some("2024-01-15T10:00:00.400Z"),
        true
    )]
    #[case::intentional_repeat_without_retry_is_postable("2024-01-15T09:30:00Z", None, true)]
    fn retry_suppression_only_matches_replies_created_at_or_after_the_direct_attempt(
        #[case] reply_created_at: &str,
        #[case] attempt_started_at: Option<&str>,
        #[case] expected_action: bool,
    ) {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", false, Some("My reply"))]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![
                    make_comment(1, "user", "2024-01-15T09:00:00Z"),
                    make_reply(2, "user", reply_created_at, "My reply"),
                ],
                false,
            )],
        };
        let post_attempts = attempt_started_at
            .map(|timestamp| {
                std::collections::HashMap::from([(
                    "RT_abc".to_string(),
                    PostAttempt {
                        started_at: chrono::DateTime::parse_from_rfc3339(timestamp)
                            .expect("fixture retry timestamp should parse")
                            .with_timezone(&chrono::Utc),
                        body: "My reply".to_string(),
                    },
                )])
            })
            .unwrap_or_default();
        let changeset = ReplyChangeSet::detect_with_retry(
            &local,
            &remote,
            "2024-01-15T10:00:00Z",
            "user",
            &post_attempts,
        );
        let expected_actions = if expected_action {
            vec![ReplyAction::PostReply {
                thread_id: "RT_abc".to_string(),
                in_reply_to: 1,
                body: "My reply".to_string(),
            }]
        } else {
            vec![]
        };

        assert_eq!(
            (changeset.actions, changeset.conflicts),
            (expected_actions, vec![])
        );
    }

    #[rstest]
    fn retry_after_a_posted_reply_does_not_block_thread_resolution() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", true, Some("My reply"))]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![
                    make_comment(1, "user", "2024-01-15T09:00:00Z"),
                    make_reply(2, "user", "2024-01-15T10:01:00Z", "My reply"),
                ],
                false,
            )],
        };
        let post_attempts = std::collections::HashMap::from([(
            "RT_abc".to_string(),
            PostAttempt {
                started_at: chrono::DateTime::parse_from_rfc3339("2024-01-15T10:00:00Z")
                    .expect("fixture retry timestamp should parse")
                    .with_timezone(&chrono::Utc),
                body: "My reply".to_string(),
            },
        )]);

        assert_eq!(
            ReplyChangeSet::detect_with_retry(
                &local,
                &remote,
                "2024-01-15T10:00:00Z",
                "user",
                &post_attempts,
            ),
            ReplyChangeSet {
                actions: vec![ReplyAction::ResolveThread {
                    thread_id: "RT_abc".to_string(),
                    thread_node_id: "RT_abc".to_string(),
                }],
                conflicts: vec![],
            },
        );
    }

    #[rstest]
    fn retry_posts_only_threads_without_a_saved_matching_reply_attempt() {
        let local = make_parsed_file(vec![
            make_local_thread("RT_first", false, Some("First reply")),
            make_local_thread("RT_second", false, Some("Second reply")),
        ]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![
                make_remote_thread(
                    "RT_first",
                    vec![
                        make_comment(1, "user", "2024-01-15T09:00:00Z"),
                        make_reply(2, "user", "2024-01-15T10:01:00Z", "First reply"),
                    ],
                    false,
                ),
                make_remote_thread(
                    "RT_second",
                    vec![make_comment(3, "user", "2024-01-15T09:00:00Z")],
                    false,
                ),
            ],
        };
        let post_attempts = std::collections::HashMap::from([(
            "RT_first".to_string(),
            PostAttempt {
                started_at: chrono::DateTime::parse_from_rfc3339("2024-01-15T10:00:00Z")
                    .expect("fixture timestamp should parse")
                    .with_timezone(&chrono::Utc),
                body: "First reply".to_string(),
            },
        )]);

        assert_eq!(
            (
                ReplyChangeSet::detect_with_retry(
                    &local,
                    &remote,
                    "2024-01-15T10:00:00Z",
                    "user",
                    &post_attempts,
                ),
                ReplyChangeSet::recovered_reply_threads(&local, &remote, "user", &post_attempts,),
            ),
            (
                ReplyChangeSet {
                    actions: vec![ReplyAction::PostReply {
                        thread_id: "RT_second".to_string(),
                        in_reply_to: 3,
                        body: "Second reply".to_string(),
                    }],
                    conflicts: vec![],
                },
                vec!["RT_first".to_string()],
            ),
        );
    }

    #[tokio::test]
    async fn reply_attempt_is_saved_before_a_post_error() {
        let mock = crate::infra::github::GitHubMockServer::start().await;
        mock.repo("owner", "repo")
            .pull_request(42)
            .reply_comment_error(500)
            .await;
        let directory = tempfile::tempdir().expect("fixture directory should be created");
        let attempt_path = directory.path().join("threads.md.post-attempt");
        let mut post_attempts = std::collections::HashMap::new();
        let changeset = ReplyChangeSet {
            actions: vec![ReplyAction::PostReply {
                thread_id: "RT_first".to_string(),
                in_reply_to: 1,
                body: "First reply".to_string(),
            }],
            conflicts: vec![],
        };

        let result = changeset
            .apply(
                &mock.client(),
                "owner",
                "repo",
                42,
                &attempt_path,
                &mut post_attempts,
            )
            .await;
        let saved_attempts = crate::infra::github::post_attempt::read::<
            std::collections::HashMap<String, PostAttempt>,
        >(&attempt_path)
        .expect("attempt should be readable");
        let mut saved_attempts = saved_attempts;
        if let Some(attempts) = &mut saved_attempts {
            for attempt in attempts.values_mut() {
                attempt.started_at = chrono::DateTime::parse_from_rfc3339("2024-01-15T10:00:00Z")
                    .expect("fixture timestamp should parse")
                    .with_timezone(&chrono::Utc);
            }
        }

        assert_eq!(
            (result.is_err(), saved_attempts),
            (
                true,
                Some(std::collections::HashMap::from([(
                    "RT_first".to_string(),
                    PostAttempt {
                        started_at: chrono::DateTime::parse_from_rfc3339("2024-01-15T10:00:00Z",)
                            .expect("fixture timestamp should parse")
                            .with_timezone(&chrono::Utc),
                        body: "First reply".to_string(),
                    },
                )])),
            ),
        );
    }

    #[rstest]
    fn test_identical_reply_from_another_user_is_not_treated_as_a_retry() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", false, Some("My reply"))]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![
                    make_comment(1, "user", "2024-01-15T09:00:00Z"),
                    make_reply(2, "other", "2024-01-15T10:01:00Z", "My reply"),
                ],
                false,
            )],
        };

        assert_eq!(
            ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user"),
            ReplyChangeSet {
                actions: vec![ReplyAction::PostReply {
                    thread_id: "RT_abc".to_string(),
                    in_reply_to: 1,
                    body: "My reply".to_string(),
                }],
                conflicts: vec![ThreadConflict {
                    thread_id: "RT_abc".to_string(),
                    path: "src/main.rs".to_string(),
                    reason: "New comments added since last pull".to_string(),
                }],
            },
        );
    }

    #[rstest]
    fn test_detect_resolve() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", true, None)]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![make_comment(1, "user", "2024-01-15T09:00:00Z")],
                false,
            )],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert!(changeset.has_changes());
        assert_eq!(changeset.actions.len(), 1);
        assert!(matches!(
            &changeset.actions[0],
            ReplyAction::ResolveThread { thread_node_id, .. } if thread_node_id == "RT_abc"
        ));
    }

    #[rstest]
    fn test_detect_already_resolved_skipped() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", true, None)]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![make_comment(1, "user", "2024-01-15T09:00:00Z")],
                true, // already resolved
            )],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert!(!changeset.has_changes());
    }

    #[rstest]
    fn test_detect_reply_and_resolve() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", true, Some("Fixed!"))]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![make_comment(1, "user", "2024-01-15T09:00:00Z")],
                false,
            )],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert_eq!(changeset.actions.len(), 2);
        assert!(matches!(
            &changeset.actions[0],
            ReplyAction::PostReply { .. }
        ));
        assert!(matches!(
            &changeset.actions[1],
            ReplyAction::ResolveThread { .. }
        ));
    }

    #[rstest]
    #[case::reply(
        false,
        Some("My reply"),
        ReplyAction::PostReply {
            thread_id: "RT_abc".to_string(),
            in_reply_to: 1,
            body: "My reply".to_string(),
        }
    )]
    #[case::resolve(
        true,
        None,
        ReplyAction::ResolveThread {
            thread_id: "RT_abc".to_string(),
            thread_node_id: "RT_abc".to_string(),
        }
    )]
    fn test_detect_conflict_for_action(
        #[case] resolve: bool,
        #[case] draft_reply: Option<&str>,
        #[case] action: ReplyAction,
    ) {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", resolve, draft_reply)]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![
                    make_comment(1, "user", "2024-01-15T09:00:00Z"),
                    // New comment after pull
                    make_comment(2, "other", "2024-01-15T11:00:00Z"),
                ],
                false,
            )],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert_eq!(
            changeset,
            ReplyChangeSet {
                actions: vec![action],
                conflicts: vec![ThreadConflict {
                    thread_id: "RT_abc".to_string(),
                    path: "src/main.rs".to_string(),
                    reason: "New comments added since last pull".to_string(),
                }],
            }
        );
    }

    #[rstest]
    #[case::inactive_threads(
        vec![
            make_local_thread("RT_idle", false, None),
            make_local_thread("RT_resolved", true, None),
        ],
        vec![
            make_remote_thread(
                "RT_idle",
                vec![make_comment(1, "user", "2024-01-15T11:00:00Z")],
                false,
            ),
            make_remote_thread(
                "RT_resolved",
                vec![make_comment(2, "user", "2024-01-15T11:00:00Z")],
                true,
            ),
        ],
        ReplyChangeSet {
            actions: vec![],
            conflicts: vec![],
        }
    )]
    #[case::unrelated_thread(
        vec![
            make_local_thread("RT_action", false, Some("My reply")),
            make_local_thread("RT_unrelated", false, None),
        ],
        vec![
            make_remote_thread(
                "RT_action",
                vec![make_comment(1, "user", "2024-01-15T09:00:00Z")],
                false,
            ),
            make_remote_thread(
                "RT_unrelated",
                vec![make_comment(2, "user", "2024-01-15T11:00:00Z")],
                false,
            ),
        ],
        ReplyChangeSet {
            actions: vec![ReplyAction::PostReply {
                thread_id: "RT_action".to_string(),
                in_reply_to: 1,
                body: "My reply".to_string(),
            }],
            conflicts: vec![],
        }
    )]
    fn test_detect_ignores_new_comments_without_action(
        #[case] local_threads: Vec<ParsedThread>,
        #[case] remote_threads: Vec<ReviewThread>,
        #[case] expected: ReplyChangeSet,
    ) {
        let local = make_parsed_file(local_threads);
        let remote = PrData {
            reviews: vec![],
            threads: remote_threads,
        };

        assert_eq!(
            ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user"),
            expected
        );
    }

    #[rstest]
    fn test_detect_thread_not_in_remote() {
        let local = make_parsed_file(vec![make_local_thread("RT_missing", false, Some("Reply"))]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert!(!changeset.has_changes());
    }

    #[rstest]
    fn test_detect_conflict_with_fractional_seconds() {
        let local = make_parsed_file(vec![make_local_thread("RT_abc", false, Some("My reply"))]);
        let remote = PrData {
            reviews: vec![],
            threads: vec![make_remote_thread(
                "RT_abc",
                vec![
                    make_comment(1, "user", "2024-01-15T09:00:00Z"),
                    // New comment with fractional seconds (must still be detected)
                    make_comment(2, "other", "2024-01-15T11:00:00.123Z"),
                ],
                false,
            )],
        };

        let changeset = ReplyChangeSet::detect(&local, &remote, "2024-01-15T10:00:00Z", "user");
        assert!(changeset.has_conflicts());
    }
}
