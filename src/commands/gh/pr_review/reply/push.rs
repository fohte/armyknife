use std::collections::HashMap;
use std::future::Future;

use clap::Args;

use super::super::api::fetch_pr_data_with_client;
use super::super::changeset::ReplyChangeSet;
use super::super::error::PrReviewError;
use super::super::markdown::serializer::ThreadsFrontmatter;
use super::super::markdown::{MarkdownParser, MarkdownSerializer};
use super::super::models::PrData;
use super::super::storage::ThreadStorage;
use crate::commands::agent::{ensure_no_review_access, is_vibe_enabled};
use crate::infra::git;
use crate::infra::github::GitHubClient;
use crate::infra::github::post_attempt::{self, PostAttempt};
use crate::shared::config::load_config;
use crate::shared::human_in_the_loop::{
    Document, ReviewDocumentAction, ReviewFinishReason, request_review_finish,
    successful_action_result,
};

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ReplyPushArgs {
    /// PR number
    pub pr_number: u64,

    /// Target repository (owner/repo)
    #[arg(short = 'R', long = "repo")]
    pub repo: Option<String>,

    /// Preview changes without applying
    #[arg(long = "dry-run")]
    pub dry_run: bool,

    /// Force push even with conflicts
    #[arg(long = "force")]
    pub force: bool,

    /// Skip editor approval when vibe mode and the target repository are allowed
    #[arg(long)]
    pub no_review: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PushPlan {
    NoChanges,
    DryRun,
    Apply,
}

fn push_plan(changeset: &ReplyChangeSet, dry_run: bool) -> PushPlan {
    if dry_run {
        PushPlan::DryRun
    } else if !changeset.has_changes() {
        PushPlan::NoChanges
    } else {
        PushPlan::Apply
    }
}

fn request_reply_review_finish_after_push(path: &std::path::Path) -> anyhow::Result<bool> {
    request_review_finish(path, ReviewFinishReason::RepliesPushed).map_err(Into::into)
}

fn verify_push_approval(path: &std::path::Path, content: &str) -> anyhow::Result<()> {
    let document = Document::<ThreadsFrontmatter>::from_content(path.to_path_buf(), content)?;
    document
        .approval_manager()
        .verify_content_matches_file(content.as_bytes())?;
    Ok(())
}

fn verify_push_approval_if_required(
    path: &std::path::Path,
    content: &str,
    no_review: bool,
) -> anyhow::Result<()> {
    if no_review {
        return verify_push_content_matches_file(path, content);
    }

    verify_push_approval(path, content)
}

fn verify_push_content_matches_file(path: &std::path::Path, content: &str) -> anyhow::Result<()> {
    if std::fs::read(path)? != content.as_bytes() {
        anyhow::bail!("threads.md changed while preparing the push; no changes were applied");
    }

    Ok(())
}

async fn run_push_after_access<Fut>(
    plan: PushPlan,
    threads_path: &std::path::Path,
    apply_and_refresh: impl FnOnce() -> Fut,
    finish_review: impl FnOnce(&std::path::Path) -> anyhow::Result<bool>,
) -> anyhow::Result<()>
where
    Fut: Future<Output = anyhow::Result<()>>,
{
    match plan {
        PushPlan::NoChanges => {}
        PushPlan::DryRun => return Ok(()),
        PushPlan::Apply => apply_and_refresh().await?,
    }

    if let Err(error) = finish_review(threads_path) {
        eprintln!("Warning: Failed to finish the open PR reply review: {error}");
    }

    Ok(())
}

async fn run_push_with_access<Fut>(
    no_review: bool,
    owner: &str,
    repo: &str,
    access_check: impl FnOnce(&str, &str) -> anyhow::Result<()>,
    push: impl FnOnce() -> Fut,
) -> anyhow::Result<()>
where
    Fut: Future<Output = anyhow::Result<()>>,
{
    if no_review {
        access_check(owner, repo)?;
    }

    push().await
}
pub async fn run_push(args: &ReplyPushArgs) -> anyhow::Result<()> {
    let (owner, repo) = git::get_repo_owner_and_name(args.repo.as_deref())?;

    run_push_with_access(
        args.no_review,
        &owner,
        &repo,
        |owner, repo| ensure_no_review_access(is_vibe_enabled, load_config, owner, repo),
        || run_push_after_access_with_remote_state(args, &owner, &repo),
    )
    .await
}

async fn run_push_after_access_with_remote_state(
    args: &ReplyPushArgs,
    owner: &str,
    repo: &str,
) -> anyhow::Result<()> {
    let storage = ThreadStorage::new(owner, repo, args.pr_number);
    if !storage.exists() {
        return Err(PrReviewError::NoPulledData.into());
    }
    if skip_completed_push(&storage)? {
        return Ok(());
    }

    let client = GitHubClient::get()?;
    run_push_after_access_with_storage(args, owner, repo, &storage, client).await
}

fn skip_completed_push(storage: &ThreadStorage) -> anyhow::Result<bool> {
    if let Some(result) =
        successful_action_result(&storage.threads_path(), ReviewDocumentAction::PostReplies)?
    {
        result.print_for_agent();
        return Ok(true);
    }

    Ok(false)
}

async fn run_push_after_access_with_storage(
    args: &ReplyPushArgs,
    owner: &str,
    repo: &str,
    storage: &ThreadStorage,
    client: &GitHubClient,
) -> anyhow::Result<()> {
    // Read and parse local data
    if !storage.exists() {
        return Err(PrReviewError::NoPulledData.into());
    }

    if skip_completed_push(storage)? {
        return Ok(());
    }

    let content = storage.read_threads()?;
    let local = MarkdownParser::parse(&content)?;
    let post_attempt_path = storage
        .threads_path()
        .with_file_name("threads.md.post-attempt");
    let mut post_attempts =
        post_attempt::read::<HashMap<String, PostAttempt>>(&post_attempt_path)?.unwrap_or_default();

    let include_resolved = local.threads.iter().any(|thread| thread.resolve);

    // Fetch latest remote state
    let remote = fetch_pr_data_with_client(client, owner, repo, args.pr_number, true).await?;

    let current_user = if local
        .threads
        .iter()
        .any(|thread| thread.draft_reply.is_some())
    {
        Some(client.get_current_user().await?)
    } else {
        None
    };

    // Detect changes
    let changeset = ReplyChangeSet::detect_with_retry(
        &local,
        &remote,
        &local.frontmatter.pulled_at,
        current_user.as_deref().unwrap_or_default(),
        &post_attempts,
    );
    let recovered_threads = current_user
        .as_deref()
        .map_or_else(Vec::new, |current_user| {
            ReplyChangeSet::recovered_reply_threads(&local, &remote, current_user, &post_attempts)
        });

    // Check for conflicts
    if changeset.has_conflicts() && !args.force {
        return Err(PrReviewError::ConflictDetected {
            count: changeset.conflicts.len(),
            details: changeset.format_conflicts(),
        }
        .into());
    }

    let plan = push_plan(&changeset, args.dry_run);
    if plan == PushPlan::NoChanges {
        println!("No changes to push.");
    } else if plan == PushPlan::DryRun {
        changeset.display();
    }

    for thread_id in &recovered_threads {
        if args.dry_run {
            println!("Reply already posted in thread {thread_id}; threads.md would be refreshed.");
        } else {
            println!("Reply already posted in thread {thread_id}.");
        }
    }
    if plan == PushPlan::DryRun {
        println!("\n(dry-run mode: no changes applied)");
    }

    if plan == PushPlan::NoChanges && !recovered_threads.is_empty() && !args.dry_run {
        refresh_recovered_threads(
            storage,
            &content,
            &remote,
            (owner, repo),
            args.pr_number,
            &post_attempt_path,
            include_resolved,
        )?;
    }

    let threads_path = storage.threads_path();
    run_push_after_access(
        plan,
        &threads_path,
        || async {
            changeset.display();
            verify_push_approval_if_required(&threads_path, &content, args.no_review)?;
            changeset
                .apply(
                    client,
                    owner,
                    repo,
                    args.pr_number,
                    &post_attempt_path,
                    &mut post_attempts,
                )
                .await?;

            let updated_remote =
                fetch_pr_data_with_client(client, owner, repo, args.pr_number, include_resolved)
                    .await?;

            refresh_threads(
                storage,
                &updated_remote,
                owner,
                repo,
                args.pr_number,
                &post_attempt_path,
            )
        },
        request_reply_review_finish_after_push,
    )
    .await?;

    if plan == PushPlan::Apply {
        println!("\nPush complete.");
    }

    Ok(())
}

fn refresh_recovered_threads(
    storage: &ThreadStorage,
    content: &str,
    remote: &PrData,
    owner_repo: (&str, &str),
    pr_number: u64,
    post_attempt_path: &std::path::Path,
    include_resolved: bool,
) -> anyhow::Result<()> {
    verify_push_content_matches_file(&storage.threads_path(), content)?;
    let remote = if include_resolved {
        remote.clone()
    } else {
        PrData {
            reviews: remote.reviews.clone(),
            threads: remote
                .threads
                .iter()
                .filter(|thread| !thread.is_resolved)
                .cloned()
                .collect(),
        }
    };
    refresh_threads(
        storage,
        &remote,
        owner_repo.0,
        owner_repo.1,
        pr_number,
        post_attempt_path,
    )
}

fn refresh_threads(
    storage: &ThreadStorage,
    remote: &PrData,
    owner: &str,
    repo: &str,
    pr_number: u64,
    post_attempt_path: &std::path::Path,
) -> anyhow::Result<()> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let frontmatter = ThreadsFrontmatter {
        pr: pr_number,
        repo: format!("{owner}/{repo}"),
        pulled_at: now,
        submit: false,
    };
    storage.write_threads(&MarkdownSerializer::serialize(remote, &frontmatter))?;
    post_attempt::remove(post_attempt_path)?;

    Ok(())
}

#[cfg(test)]
mod finish_tests {
    use super::*;
    use rstest::rstest;

    #[cfg(unix)]
    #[rstest]
    #[case::finish_accepted(b'0')]
    #[case::unsaved_editor_rejects_finish(b'2')]
    #[tokio::test]
    async fn successful_no_change_push_succeeds_when_review_finish_is_rejected(
        #[case] acknowledgement: u8,
    ) {
        use std::ffi::CString;
        use std::fs;
        use std::io::{Read, Write};
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::OpenOptionsExt;
        use std::sync::mpsc;
        use std::thread;
        use std::time::{Duration, Instant};

        use crate::shared::human_in_the_loop::{
            LockGuard, finish_ack_fifo_path, finish_request_fifo_path,
        };

        let temp_dir = tempfile::tempdir().expect("temporary review directory");
        let threads_path = temp_dir.path().join("threads.md");
        fs::write(&threads_path, "fixture review").expect("write review document");
        let _review_lock = LockGuard::acquire(&threads_path).expect("active review lock");
        let finish_fifo_path = finish_request_fifo_path(&threads_path);
        let ack_fifo_path = finish_ack_fifo_path(&threads_path);
        for fifo_path in [&finish_fifo_path, &ack_fifo_path] {
            let c_path = CString::new(fifo_path.as_os_str().as_bytes()).expect("valid FIFO path");
            // SAFETY: `c_path` is a valid NUL-terminated path owned by this scope.
            assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        }

        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let review_actor = thread::spawn(move || -> std::io::Result<u8> {
            let mut finish_reader = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&finish_fifo_path)?;
            ready_sender
                .send(())
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let mut signal = [0_u8; 1];
                match finish_reader.read(&mut signal) {
                    Ok(1) => {
                        fs::OpenOptions::new()
                            .write(true)
                            .open(&ack_fifo_path)?
                            .write_all(&[acknowledgement])?;
                        return Ok(signal[0]);
                    }
                    Ok(0) => {}
                    Ok(bytes_read) => {
                        return Err(std::io::Error::other(format!(
                            "unexpected FIFO read size: {bytes_read}"
                        )));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(error) => return Err(error),
                }
                if Instant::now() >= deadline {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "finish request was not received",
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        ready_receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("review actor ready");

        let push_result = run_push_after_access(
            PushPlan::NoChanges,
            &threads_path,
            || async { Ok(()) },
            request_reply_review_finish_after_push,
        )
        .await
        .map_err(|error| error.to_string());
        let finish_reason = review_actor
            .join()
            .expect("review actor thread")
            .map_err(|error| error.to_string());

        assert_eq!((push_result, finish_reason), (Ok(()), Ok(b'p')));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::gh::GhCommands;
    use crate::commands::gh::pr_review::changeset::ReplyAction;
    use crate::commands::gh::pr_review::{PrReviewCommands, ReplyCommands};
    use crate::infra::github::GitHubMockServer;
    use crate::shared::config::Config;
    use crate::shared::human_in_the_loop::{
        HumanInTheLoopError, ReviewDocumentAction, ReviewDocumentActionResult, document_hash,
        save_action_result, successful_action_result,
    };
    use clap::Parser;
    use indoc::indoc;
    use rstest::rstest;
    use tempfile::TempDir;

    #[tokio::test]
    async fn push_reports_a_watch_web_reply_without_pushing_twice() {
        let directory = TempDir::new().expect("fixture directory should be created");
        let storage = ThreadStorage::with_dir(directory.path().join("owner/repository/42"));
        storage
            .write_threads("Approved fixture replies.")
            .expect("fixture threads should be written");
        let document_path = storage.threads_path();
        let result = ReviewDocumentActionResult::new(
            ReviewDocumentAction::PostReplies,
            true,
            "Pull request replies posted.".to_owned(),
            document_hash(&document_path).expect("document hash should be computed"),
            None,
        );
        save_action_result(&document_path, &result).expect("action result should be saved");
        let mock = GitHubMockServer::start().await;
        let client = mock.client();

        let pushed = run_push_after_access_with_storage(
            &ReplyPushArgs {
                pr_number: 42,
                repo: None,
                dry_run: false,
                force: false,
                no_review: false,
            },
            "owner",
            "repository",
            &storage,
            &client,
        )
        .await;

        assert_eq!(
            (
                pushed.map_err(|error| error.to_string()),
                successful_action_result(&document_path, ReviewDocumentAction::PostReplies)
                    .expect("successful action result should remain available"),
            ),
            (Ok(()), Some(result)),
        );
    }

    #[tokio::test]
    async fn push_after_reload_refreshes_threads_when_a_saved_reply_is_already_remote() {
        use indoc::indoc;

        let directory = TempDir::new().expect("fixture directory should be created");
        let storage = ThreadStorage::with_dir(directory.path().join("owner/repository/42"));
        storage
            .write_threads(indoc! {"
                ---
                pr: 42
                repo: owner/repository
                pulled_at: 2024-01-15T10:00:00Z
                submit: true
                ---

                <!-- thread: RT_example path: src/example.rs:9 -->
                - [ ] resolve
                <!-- comment: @reviewer 2024-01-15T09:00:00Z -->
                Review comment
                <!-- /comment -->
                Draft reply

                <!-- thread: RT_resolved path: src/other.rs:3 -->
                - [ ] resolve
                <!-- comment: @reviewer 2024-01-15T08:00:00Z -->
                Resolved review comment
                <!-- /comment -->
                Resolved reply

            "})
            .expect("fixture threads should be written");
        let post_attempt_path = storage
            .threads_path()
            .with_file_name("threads.md.post-attempt");
        let resolved_reply = indoc! {"
            Resolved reply
        "};
        post_attempt::write(
            &post_attempt_path,
            &HashMap::from([
                (
                    "RT_example".to_string(),
                    PostAttempt {
                        started_at: chrono::DateTime::parse_from_rfc3339("2024-01-15T10:00:00Z")
                            .expect("fixture timestamp should parse")
                            .with_timezone(&chrono::Utc),
                        body: "Draft reply".to_string(),
                    },
                ),
                (
                    "RT_resolved".to_string(),
                    PostAttempt {
                        started_at: chrono::DateTime::parse_from_rfc3339("2024-01-15T10:00:00Z")
                            .expect("fixture timestamp should parse")
                            .with_timezone(&chrono::Utc),
                        body: resolved_reply.to_string(),
                    },
                ),
            ]),
        )
        .expect("post attempt should be saved");
        let mock = GitHubMockServer::start().await;
        mock.current_user("testuser").await;
        mock.graphql_pr_review_data(vec![
            serde_json::json!({
                "id": "RT_example",
                "isResolved": false,
                "diffSide": "RIGHT",
                "startDiffSide": null,
                "comments": {
                    "nodes": [
                        {
                            "databaseId": 1,
                            "author": { "login": "reviewer" },
                            "body": "Review comment",
                            "createdAt": "2024-01-15T09:00:00Z",
                            "path": "src/example.rs",
                            "line": 9,
                            "startLine": null,
                            "originalLine": 9,
                            "originalStartLine": null,
                            "diffHunk": "@@ example @@",
                            "replyTo": null,
                            "pullRequestReview": { "databaseId": 1 }
                        },
                        {
                            "databaseId": 2,
                            "author": { "login": "testuser" },
                            "body": "Draft reply",
                            "createdAt": "2024-01-15T10:01:00Z",
                            "path": "src/example.rs",
                            "line": 9,
                            "startLine": null,
                            "originalLine": 9,
                            "originalStartLine": null,
                            "diffHunk": "@@ example @@",
                            "replyTo": { "databaseId": 1 },
                            "pullRequestReview": { "databaseId": 1 }
                        }
                    ]
                }
            }),
            serde_json::json!({
                "id": "RT_resolved",
                "isResolved": true,
                "diffSide": "RIGHT",
                "startDiffSide": null,
                "comments": {
                    "nodes": [
                        {
                            "databaseId": 3,
                            "author": { "login": "reviewer" },
                            "body": "Resolved review comment",
                            "createdAt": "2024-01-15T08:00:00Z",
                            "path": "src/other.rs",
                            "line": 3,
                            "startLine": null,
                            "originalLine": 3,
                            "originalStartLine": null,
                            "diffHunk": "@@ other @@",
                            "replyTo": null,
                            "pullRequestReview": { "databaseId": 1 }
                        },
                        {
                            "databaseId": 4,
                            "author": { "login": "testuser" },
                            "body": "Resolved reply",
                            "createdAt": "2024-01-15T10:01:00Z",
                            "path": "src/other.rs",
                            "line": 3,
                            "startLine": null,
                            "originalLine": 3,
                            "originalStartLine": null,
                            "diffHunk": "@@ other @@",
                            "replyTo": { "databaseId": 3 },
                            "pullRequestReview": { "databaseId": 1 }
                        }
                    ]
                }
            }),
        ])
        .await;
        let client = mock.client();

        let result = run_push_after_access_with_storage(
            &ReplyPushArgs {
                pr_number: 42,
                repo: None,
                dry_run: false,
                force: false,
                no_review: false,
            },
            "owner",
            "repository",
            &storage,
            &client,
        )
        .await
        .map_err(|error| error.to_string());
        let refreshed_threads = MarkdownParser::parse(&storage.read_threads().unwrap()).unwrap();
        let thread_ids = refreshed_threads
            .threads
            .iter()
            .map(|thread| thread.thread_id.clone())
            .collect::<Vec<_>>();
        let draft_replies = refreshed_threads
            .threads
            .into_iter()
            .map(|thread| thread.draft_reply)
            .collect::<Vec<_>>();
        let post_count = mock
            .received_requests()
            .await
            .into_iter()
            .filter(|request| {
                request.method.as_str() == "POST"
                    && request.url.path() == "/repos/owner/repository/pulls/42/comments"
            })
            .count();

        assert_eq!(
            (
                result,
                draft_replies,
                thread_ids,
                post_attempt_path.exists(),
                post_count,
            ),
            (Ok(()), vec![None], vec!["RT_example".to_owned()], false, 0),
        );
    }

    #[test]
    fn recovered_reply_refresh_preserves_edits_made_after_reading_threads() {
        let directory = TempDir::new().expect("fixture directory should be created");
        let storage = ThreadStorage::with_dir(directory.path().join("owner/repository/42"));
        let original_content = "original threads";
        let changed_content = "edited threads";
        storage
            .write_threads(original_content)
            .expect("original threads should be written");
        storage
            .write_threads(changed_content)
            .expect("concurrent edit should be written");
        let post_attempt_path = storage
            .threads_path()
            .with_file_name("threads.md.post-attempt");
        post_attempt::write(&post_attempt_path, &HashMap::<String, PostAttempt>::new())
            .expect("post attempt should be written");

        let result = refresh_recovered_threads(
            &storage,
            original_content,
            &PrData {
                reviews: Vec::new(),
                threads: Vec::new(),
            },
            ("owner", "repository"),
            42,
            &post_attempt_path,
            false,
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (
                result,
                storage
                    .read_threads()
                    .expect("threads should remain readable"),
                post_attempt_path.exists(),
            ),
            (
                Err(
                    "threads.md changed while preparing the push; no changes were applied"
                        .to_owned()
                ),
                changed_content.to_owned(),
                true,
            ),
        );
    }

    #[tokio::test]
    async fn push_posts_a_draft_reply_to_a_thread_resolved_after_pull() {
        let directory = TempDir::new().expect("fixture directory should be created");
        let storage = ThreadStorage::with_dir(directory.path().join("owner/repository/42"));
        storage
            .write_threads(indoc! {"
                ---
                pr: 42
                repo: owner/repository
                pulled_at: 2024-01-15T10:00:00Z
                submit: true
                ---

                <!-- thread: RT_resolved path: src/example.rs:9 -->
                - [ ] resolve
                <!-- comment: @reviewer 2024-01-15T09:00:00Z -->
                Review comment
                <!-- /comment -->
                Draft reply

            "})
            .expect("fixture threads should be written");
        let post_attempt_path = storage
            .threads_path()
            .with_file_name("threads.md.post-attempt");
        let mock = GitHubMockServer::start().await;
        mock.current_user("testuser").await;
        mock.graphql_pr_review_data(vec![serde_json::json!({
            "id": "RT_resolved",
            "isResolved": true,
            "diffSide": "RIGHT",
            "startDiffSide": null,
            "comments": {
                "nodes": [{
                    "databaseId": 1,
                    "author": { "login": "reviewer" },
                    "body": "Review comment",
                    "createdAt": "2024-01-15T09:00:00Z",
                    "path": "src/example.rs",
                    "line": 9,
                    "startLine": null,
                    "originalLine": 9,
                    "originalStartLine": null,
                    "diffHunk": "@@ example @@",
                    "replyTo": null,
                    "pullRequestReview": { "databaseId": 1 }
                }]
            }
        })])
        .await;
        mock.repo("owner", "repository")
            .pull_request(42)
            .reply_comment()
            .await;
        let client = mock.client();

        let result = run_push_after_access_with_storage(
            &ReplyPushArgs {
                pr_number: 42,
                repo: None,
                dry_run: false,
                force: false,
                no_review: true,
            },
            "owner",
            "repository",
            &storage,
            &client,
        )
        .await
        .map_err(|error| error.to_string());
        let refreshed = MarkdownParser::parse(
            &storage
                .read_threads()
                .expect("refreshed threads should be readable"),
        )
        .expect("refreshed threads should parse");
        let post_count = mock
            .received_requests()
            .await
            .into_iter()
            .filter(|request| {
                request.method.as_str() == "POST"
                    && request.url.path() == "/repos/owner/repository/pulls/42/comments"
            })
            .count();

        assert_eq!(
            (
                result,
                post_count,
                refreshed.threads.len(),
                post_attempt_path.exists(),
            ),
            (Ok(()), 1, 0, false),
        );
    }

    #[tokio::test]
    async fn retry_after_a_lost_reply_response_adopts_the_post_without_reposting() {
        let directory = TempDir::new().expect("fixture directory should be created");
        let storage = ThreadStorage::with_dir(directory.path().join("owner/repository/42"));
        storage
            .write_threads(indoc! {"
                ---
                pr: 42
                repo: owner/repository
                pulled_at: 2024-01-15T10:00:00Z
                submit: true
                ---

                <!-- thread: RT_example path: src/example.rs:9 -->
                - [ ] resolve
                <!-- comment: @reviewer 2024-01-15T09:00:00Z -->
                Review comment
                <!-- /comment -->
                Draft reply

            "})
            .expect("fixture threads should be written");
        let post_attempt_path = storage
            .threads_path()
            .with_file_name("threads.md.post-attempt");
        let root_comment = serde_json::json!({
            "databaseId": 1,
            "author": { "login": "reviewer" },
            "body": "Review comment",
            "createdAt": "2024-01-15T09:00:00Z",
            "path": "src/example.rs",
            "line": 9,
            "startLine": null,
            "originalLine": 9,
            "originalStartLine": null,
            "diffHunk": "@@ example @@",
            "replyTo": null,
            "pullRequestReview": { "databaseId": 1 }
        });
        let posted_reply = serde_json::json!({
            "databaseId": 2,
            "author": { "login": "testuser" },
            "body": "Draft reply",
            "createdAt": "2099-01-15T10:01:00Z",
            "path": "src/example.rs",
            "line": 9,
            "startLine": null,
            "originalLine": 9,
            "originalStartLine": null,
            "diffHunk": "@@ example @@",
            "replyTo": { "databaseId": 1 },
            "pullRequestReview": { "databaseId": 1 }
        });
        let thread = |comments| {
            serde_json::json!({
                "id": "RT_example",
                "isResolved": false,
                "diffSide": "RIGHT",
                "startDiffSide": null,
                "comments": { "nodes": comments }
            })
        };
        let mock = GitHubMockServer::start().await;
        mock.current_user("testuser").await;
        mock.graphql_pr_review_data_sequence(vec![
            vec![thread(vec![root_comment.clone()])],
            vec![thread(vec![root_comment, posted_reply])],
        ])
        .await;
        mock.repo("owner", "repository")
            .pull_request(42)
            .reply_comment_error(500)
            .await;
        let client = mock.client();
        let args = ReplyPushArgs {
            pr_number: 42,
            repo: None,
            dry_run: false,
            force: false,
            no_review: true,
        };

        let first_result =
            run_push_after_access_with_storage(&args, "owner", "repository", &storage, &client)
                .await
                .map_err(|error| error.to_string());
        let attempt_saved_after_error = post_attempt_path.exists();
        let second_result =
            run_push_after_access_with_storage(&args, "owner", "repository", &storage, &client)
                .await
                .map_err(|error| error.to_string());
        let refreshed = MarkdownParser::parse(
            &storage
                .read_threads()
                .expect("refreshed threads should be readable"),
        )
        .expect("refreshed threads should parse");
        let draft_replies = refreshed
            .threads
            .into_iter()
            .map(|thread| thread.draft_reply)
            .collect::<Vec<_>>();
        let post_count = mock
            .received_requests()
            .await
            .into_iter()
            .filter(|request| {
                request.method.as_str() == "POST"
                    && request.url.path() == "/repos/owner/repository/pulls/42/comments"
            })
            .count();

        assert_eq!(
            (
                first_result.is_err(),
                attempt_saved_after_error,
                second_result,
                post_count,
                draft_replies,
                post_attempt_path.exists(),
            ),
            (true, true, Ok(()), 1, vec![None], false),
        );
    }

    #[tokio::test]
    async fn retry_after_a_partial_reply_push_posts_only_the_remaining_reply() {
        let directory = TempDir::new().expect("fixture directory should be created");
        let storage = ThreadStorage::with_dir(directory.path().join("owner/repository/42"));
        storage
            .write_threads(indoc! {"
                ---
                pr: 42
                repo: owner/repository
                pulled_at: 2024-01-15T10:00:00Z
                submit: true
                ---

                <!-- thread: RT_first path: src/first.rs:4 -->
                - [ ] resolve
                <!-- comment: @reviewer 2024-01-15T09:00:00Z -->
                First review comment
                <!-- /comment -->
                First reply

                <!-- thread: RT_second path: src/second.rs:8 -->
                - [ ] resolve
                <!-- comment: @reviewer 2024-01-15T09:00:00Z -->
                Second review comment
                <!-- /comment -->
                Second reply

            "})
            .expect("fixture threads should be written");
        let second_draft = indoc! {"
            Second reply
        "};
        let post_attempt_path = storage
            .threads_path()
            .with_file_name("threads.md.post-attempt");
        let comment = |database_id, author, body, created_at, reply_to: Option<i64>, path, line| {
            serde_json::json!({
                "databaseId": database_id,
                "author": { "login": author },
                "body": body,
                "createdAt": created_at,
                "path": path,
                "line": line,
                "startLine": null,
                "originalLine": line,
                "originalStartLine": null,
                "diffHunk": "@@ example @@",
                "replyTo": reply_to.map(|database_id| serde_json::json!({
                    "databaseId": database_id
                })),
                "pullRequestReview": { "databaseId": 1 }
            })
        };
        let thread = |thread_id, path, line, root_id, root_body, reply| {
            let root_comment = comment(
                root_id,
                "reviewer",
                root_body,
                "2024-01-15T09:00:00Z",
                None,
                path,
                line,
            );
            let mut comments = vec![root_comment];
            if let Some(reply) = reply {
                comments.push(reply);
            }
            serde_json::json!({
                "id": thread_id,
                "isResolved": false,
                "diffSide": "RIGHT",
                "startDiffSide": null,
                "comments": { "nodes": comments }
            })
        };
        let first_root = thread(
            "RT_first",
            "src/first.rs",
            4,
            1,
            "First review comment",
            None,
        );
        let second_root = thread(
            "RT_second",
            "src/second.rs",
            8,
            2,
            "Second review comment",
            None,
        );
        let first_reply = comment(
            3,
            "testuser",
            "First reply",
            "2099-01-15T10:01:00Z",
            Some(1),
            "src/first.rs",
            4,
        );
        let second_reply = comment(
            4,
            "testuser",
            "Second reply",
            "2099-01-15T10:01:00Z",
            Some(2),
            "src/second.rs",
            8,
        );
        let mock = GitHubMockServer::start().await;
        mock.current_user("testuser").await;
        mock.graphql_pr_review_data_sequence(vec![
            vec![first_root.clone(), second_root.clone()],
            vec![
                thread(
                    "RT_first",
                    "src/first.rs",
                    4,
                    1,
                    "First review comment",
                    Some(first_reply.clone()),
                ),
                second_root,
            ],
            vec![
                thread(
                    "RT_first",
                    "src/first.rs",
                    4,
                    1,
                    "First review comment",
                    Some(first_reply),
                ),
                thread(
                    "RT_second",
                    "src/second.rs",
                    8,
                    2,
                    "Second review comment",
                    Some(second_reply),
                ),
            ],
        ])
        .await;
        mock.repo("owner", "repository")
            .pull_request(42)
            .reply_comment_status_sequence(vec![201, 500, 201])
            .await;
        let client = mock.client();
        let args = ReplyPushArgs {
            pr_number: 42,
            repo: None,
            dry_run: false,
            force: false,
            no_review: true,
        };

        let first_result =
            run_push_after_access_with_storage(&args, "owner", "repository", &storage, &client)
                .await
                .map_err(|error| error.to_string());
        let attempt_saved_after_error = post_attempt_path.exists();
        let second_result =
            run_push_after_access_with_storage(&args, "owner", "repository", &storage, &client)
                .await
                .map_err(|error| error.to_string());
        let refreshed = MarkdownParser::parse(
            &storage
                .read_threads()
                .expect("refreshed threads should be readable"),
        )
        .expect("refreshed threads should parse");
        let draft_replies = refreshed
            .threads
            .into_iter()
            .map(|thread| thread.draft_reply)
            .collect::<Vec<_>>();
        let posted_bodies = mock
            .received_requests()
            .await
            .into_iter()
            .filter(|request| {
                request.method.as_str() == "POST"
                    && request.url.path() == "/repos/owner/repository/pulls/42/comments"
            })
            .map(|request| {
                serde_json::from_slice::<serde_json::Value>(&request.body)
                    .expect("reply request should be valid JSON")["body"]
                    .as_str()
                    .expect("reply request should include a body")
                    .to_owned()
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (
                first_result.is_err(),
                attempt_saved_after_error,
                second_result,
                posted_bodies,
                draft_replies,
                post_attempt_path.exists(),
            ),
            (
                true,
                true,
                Ok(()),
                vec![
                    "First reply".to_string(),
                    second_draft.to_owned(),
                    second_draft.to_owned(),
                ],
                vec![None, None],
                false,
            ),
        );
    }

    #[rstest]
    #[case::no_changes(false, false, PushPlan::NoChanges)]
    #[case::dry_run_no_changes(false, true, PushPlan::DryRun)]
    #[case::dry_run(true, true, PushPlan::DryRun)]
    #[case::apply(true, false, PushPlan::Apply)]
    fn test_push_plan(
        #[case] has_changes: bool,
        #[case] dry_run: bool,
        #[case] expected_plan: PushPlan,
    ) {
        let changeset = ReplyChangeSet {
            actions: if has_changes {
                vec![ReplyAction::PostReply {
                    thread_id: "RT_test".to_string(),
                    in_reply_to: 1,
                    body: "Reply".to_string(),
                }]
            } else {
                vec![]
            },
            conflicts: vec![],
        };

        assert_eq!(push_plan(&changeset, dry_run), expected_plan);
    }

    #[rstest]
    #[case::no_changes_finishes_review(
        PushPlan::NoChanges,
        false,
        false,
        Ok(()),
        vec!["finish"],
        vec![std::path::PathBuf::from("reply-review.md")],
    )]
    #[case::dry_run_keeps_review_open(
        PushPlan::DryRun,
        false,
        false,
        Ok(()),
        vec![],
        vec![],
    )]
    #[case::applied_push_finishes_review(
        PushPlan::Apply,
        false,
        false,
        Ok(()),
        vec!["apply", "finish"],
        vec![std::path::PathBuf::from("reply-review.md")],
    )]
    #[case::failed_push_keeps_review_open(
        PushPlan::Apply,
        true,
        false,
        Err("push failed".to_string()),
        vec!["apply"],
        vec![],
    )]
    #[case::finish_failure_does_not_fail_push(
        PushPlan::NoChanges,
        false,
        true,
        Ok(()),
        vec!["finish"],
        vec![std::path::PathBuf::from("reply-review.md")],
    )]
    #[tokio::test]
    async fn run_push_after_access_routes_finish_requests_after_successful_pushes(
        #[case] plan: PushPlan,
        #[case] apply_fails: bool,
        #[case] finish_fails: bool,
        #[case] expected_result: Result<(), String>,
        #[case] expected_steps: Vec<&'static str>,
        #[case] expected_finish_paths: Vec<std::path::PathBuf>,
    ) {
        let steps = std::cell::RefCell::new(Vec::new());
        let finish_paths = std::cell::RefCell::new(Vec::new());
        let threads_path = std::path::PathBuf::from("reply-review.md");
        let result = run_push_after_access(
            plan,
            &threads_path,
            || {
                steps.borrow_mut().push("apply");
                async move {
                    if apply_fails {
                        anyhow::bail!("push failed");
                    }
                    Ok(())
                }
            },
            |path| {
                steps.borrow_mut().push("finish");
                finish_paths.borrow_mut().push(path.to_path_buf());
                if finish_fails {
                    anyhow::bail!("finish failed");
                }
                Ok(true)
            },
        )
        .await
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, steps.into_inner(), finish_paths.into_inner()),
            (expected_result, expected_steps, expected_finish_paths)
        );
    }

    #[test]
    fn push_parses_no_review_flag() {
        let parsed = crate::cli::Cli::try_parse_from([
            "a",
            "gh",
            "pr-review",
            "reply",
            "push",
            "42",
            "--no-review",
        ])
        .expect("--no-review should be a valid push option");

        assert!(
            parsed.command
                == crate::cli::Commands::Gh(GhCommands::PrReview {
                    command: PrReviewCommands::Reply {
                        command: ReplyCommands::Push(ReplyPushArgs {
                            pr_number: 42,
                            repo: None,
                            dry_run: false,
                            force: false,
                            no_review: true,
                        }),
                    },
                }),
        );
    }

    #[rstest]
    #[case::vibe_and_repo_allowed(
        true,
        indoc! {"
            orgs:
              example-org:
                vibe: true
        "},
        Ok(())
    )]
    #[case::vibe_disabled(
        false,
        indoc! {"
            orgs:
              example-org:
                vibe: true
        "},
        Err("The --no-review option is only available when vibe mode is enabled.".to_string())
    )]
    #[case::repo_access_denied(
        true,
        "{}",
        Err("Vibe mode is disabled by configuration for repository example-org/example-repo.".to_string())
    )]
    fn no_review_requires_vibe_and_repo_access(
        #[case] vibe_enabled: bool,
        #[case] config_yaml: &str,
        #[case] expected: Result<(), String>,
    ) {
        let config: Config = serde_yaml::from_str(config_yaml).unwrap();

        let result = ensure_no_review_access(
            || Ok(vibe_enabled),
            || Ok(config),
            "example-org",
            "example-repo",
        )
        .map_err(|error| error.to_string());

        assert_eq!(result, expected);
    }

    #[tokio::test]
    async fn no_review_access_denial_stops_push_before_work() {
        let push_started = std::cell::Cell::new(false);

        let result = run_push_with_access(
            true,
            "example-org",
            "example-repo",
            |_, _| anyhow::bail!("vibe access denied"),
            || async {
                push_started.set(true);
                Ok(())
            },
        )
        .await
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, push_started.get()),
            (Err("vibe access denied".to_string()), false)
        );
    }

    #[rstest]
    #[case::approval_still_required(false, false)]
    #[case::approval_skipped_for_no_review(true, true)]
    fn push_approval_is_skipped_only_for_no_review(
        #[case] no_review: bool,
        #[case] expected_success: bool,
    ) {
        let temp_dir = TempDir::new().unwrap();
        let path = temp_dir.path().join("threads.md");
        let content = indoc! {"
            ---
            pr: 1
            repo: example/repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: false
            ---
            Draft reply"};
        std::fs::write(&path, content).unwrap();

        assert_eq!(
            verify_push_approval_if_required(&path, content, no_review).is_ok(),
            expected_success,
        );
    }

    #[test]
    fn no_review_still_rejects_a_threads_file_changed_after_read() {
        let temp_dir = TempDir::new().unwrap();
        let path = temp_dir.path().join("threads.md");
        let content = indoc! {"
            ---
            pr: 1
            repo: example/repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: false
            ---
            Original reply"};
        std::fs::write(&path, content.replace("Original reply", "New reply")).unwrap();

        assert_eq!(
            verify_push_approval_if_required(&path, content, true)
                .map_err(|error| error.to_string()),
            Err("threads.md changed while preparing the push; no changes were applied".to_string()),
        );
    }

    #[rstest]
    #[case::approved(
        indoc! {"
            ---
            pr: 1
            repo: example/repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: true
            ---
            Draft reply"},
        true
    )]
    #[case::not_approved(
        indoc! {"
            ---
            pr: 1
            repo: example/repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: false
            ---
            Draft reply"},
        false
    )]
    fn test_verify_push_approval(#[case] content: &str, #[case] expected: bool) {
        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().unwrap();
        let path = temp_dir.path().join("threads.md");
        std::fs::write(&path, content).unwrap();

        if expected {
            Document::<ThreadsFrontmatter>::from_path(path.clone())
                .unwrap()
                .save_approval()
                .unwrap();
        }

        assert_eq!(verify_push_approval(&path, content).is_ok(), expected);
    }

    #[rstest]
    fn test_verify_push_approval_rejects_file_changed_after_parse() {
        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().unwrap();
        let path = temp_dir.path().join("threads.md");
        let parsed_content = indoc! {"
            ---
            pr: 1
            repo: example/repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: true
            ---
            Approved reply"};
        std::fs::write(&path, parsed_content).unwrap();
        let parsed_content = std::fs::read_to_string(&path).unwrap();
        Document::<ThreadsFrontmatter>::from_path(path.clone())
            .unwrap()
            .save_approval()
            .unwrap();
        std::fs::write(
            &path,
            parsed_content.replace("Approved reply", "Unapproved reply"),
        )
        .unwrap();

        let error = verify_push_approval(&path, &parsed_content).unwrap_err();

        assert!(matches!(
            error.downcast_ref::<HumanInTheLoopError>(),
            Some(HumanInTheLoopError::ModifiedAfterApproval)
        ));
    }
}
