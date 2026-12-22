use std::collections::HashSet;
use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Args;
use indoc::formatdoc;

use super::api::{ReplyReviewStatus, fetch_reply_review_status};
use super::markdown::{MarkdownParser, serializer::ThreadsFrontmatter};
use super::storage::ThreadStorage;
use crate::infra::git;
use crate::infra::github::GitHubClient;
use crate::shared::config::load_config;
use crate::shared::human_in_the_loop::{
    CleanupGuard, Document, DocumentSchema, FifoSignalGuard, HumanInTheLoopError,
    Result as HilResult, ReviewDocumentAction, ReviewDocumentActionResult, ReviewFinishReason,
    ReviewHandler, complete_review, exit_code, request_review_finish, start_review_with_completion,
};
use crate::shared::yaml_frontmatter;

const REPLY_REVIEW_STATUS_POLL_INTERVAL: Duration = Duration::from_secs(5 * 60);

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ReviewArgs {
    /// PR number
    pub pr_number: u64,

    /// Target repository (owner/repo)
    #[arg(short = 'R', long = "repo")]
    pub repo: Option<String>,
}

/// Internal command to complete the review process after the editor exits.
#[derive(Args, Clone, PartialEq, Eq)]
pub struct ReviewCompleteArgs {
    /// Path to the threads.md file
    pub filepath: std::path::PathBuf,

    /// PR number
    #[arg(long)]
    pub pr_number: u64,

    /// Target repository (owner/repo)
    #[arg(long)]
    pub repo: String,

    /// tmux session to restore after review
    #[arg(long)]
    pub tmux_target: Option<String>,

    /// Window title for Neovim
    #[arg(long)]
    pub window_title: Option<String>,

    /// Internal: FIFO path to signal completion to the waiting start_review process
    #[arg(long, hide = true)]
    pub done_fifo: Option<std::path::PathBuf>,

    /// Internal: FIFO path for watch-web to request review completion
    #[arg(long, hide = true)]
    pub finish_fifo: Option<std::path::PathBuf>,

    /// Internal: identifier of the lock created by the review launcher
    #[arg(long, hide = true)]
    pub review_lock_id: Option<String>,
}

/// Handler for PR review reply review sessions.
struct PrReviewReplyHandler {
    pr_number: u64,
    repo_slug: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyReviewOutcome {
    Approved,
    NotApproved,
    FinishedByPush,
    FinishedByResolvedThreads,
    FinishedByClosedPr,
    FinishedByMergedPr,
    PostedByWatchWeb,
}

impl ReplyReviewOutcome {
    fn exit_code(self) -> i32 {
        match self {
            Self::Approved => 0,
            Self::NotApproved => exit_code::NOT_APPROVED,
            Self::FinishedByPush
            | Self::FinishedByResolvedThreads
            | Self::FinishedByClosedPr
            | Self::FinishedByMergedPr
            | Self::PostedByWatchWeb => exit_code::NOTHING_TO_SUBMIT,
        }
    }
}

fn reply_review_outcome(
    document: &Document<ThreadsFrontmatter>,
    finish_reason: Option<ReviewFinishReason>,
    action_result: Option<&ReviewDocumentActionResult>,
) -> ReplyReviewOutcome {
    match action_result.filter(|result| result.action == ReviewDocumentAction::PostReplies) {
        Some(result) if result.succeeded => ReplyReviewOutcome::PostedByWatchWeb,
        // The document keeps `submit: true` when the post fails.
        Some(_) => ReplyReviewOutcome::NotApproved,
        None => match finish_reason {
            Some(ReviewFinishReason::RepliesPushed) => ReplyReviewOutcome::FinishedByPush,
            Some(ReviewFinishReason::ReplyThreadsResolved) => {
                ReplyReviewOutcome::FinishedByResolvedThreads
            }
            Some(ReviewFinishReason::PullRequestClosed) => ReplyReviewOutcome::FinishedByClosedPr,
            Some(ReviewFinishReason::PullRequestMerged) => ReplyReviewOutcome::FinishedByMergedPr,
            Some(ReviewFinishReason::ExternalRequest) | None
                if document.frontmatter.is_approved() =>
            {
                ReplyReviewOutcome::Approved
            }
            Some(ReviewFinishReason::ExternalRequest) | None => ReplyReviewOutcome::NotApproved,
        },
    }
}

/// Threads that must all be resolved on GitHub to finish an open review.
///
/// Empty without a reply draft: a resolved thread is pulled with `resolve` ticked,
/// so ticks alone would finish such a review as soon as it opens.
pub(super) fn thread_ids_awaiting_resolution(path: &Path) -> HashSet<String> {
    let result = std::fs::read_to_string(path)
        .map_err(anyhow::Error::from)
        .and_then(|content| MarkdownParser::parse(&content).map_err(Into::into));
    match result {
        Ok(parsed) => {
            let has_draft = parsed
                .threads
                .iter()
                .any(|thread| thread.draft_reply.is_some());
            parsed
                .threads
                .into_iter()
                .filter(|thread| has_draft && (thread.draft_reply.is_some() || thread.resolve))
                .map(|thread| thread.thread_id)
                .collect()
        }
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "Failed to read PR review threads");
            HashSet::new()
        }
    }
}

async fn monitor_reply_review_completion(
    owner: String,
    repo: String,
    pr_number: u64,
    threads_path: PathBuf,
    document_path: PathBuf,
) {
    monitor_reply_review_completion_with(
        owner.clone(),
        repo.clone(),
        pr_number,
        threads_path,
        REPLY_REVIEW_STATUS_POLL_INTERVAL,
        || {
            let owner = owner.clone();
            let repo = repo.clone();
            async move {
                let client = GitHubClient::get()?;
                fetch_reply_review_status(client, &owner, &repo, pr_number).await
            }
        },
        |reason| {
            let document_path = document_path.clone();
            async move {
                tokio::task::spawn_blocking(move || {
                    request_review_finish(&document_path, reason).map_err(Into::into)
                })
                .await?
            }
        },
    )
    .await;
}

pub(super) async fn monitor_reply_review_completion_with<F, Fut, Finish, FinishFut>(
    owner: String,
    repo: String,
    pr_number: u64,
    threads_path: PathBuf,
    poll_interval: Duration,
    mut fetch_status: F,
    mut finish_review: Finish,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = anyhow::Result<ReplyReviewStatus>>,
    Finish: FnMut(ReviewFinishReason) -> FinishFut,
    FinishFut: Future<Output = anyhow::Result<bool>>,
{
    loop {
        // This polls GitHub review status; a pull_request_review webhook could wake the wait.
        // ast-grep-ignore: no-polling-timer
        tokio::time::sleep(poll_interval).await;
        let status = match fetch_status().await {
            Ok(status) => status,
            Err(error) => {
                tracing::warn!(
                    %owner,
                    %repo,
                    pr_number,
                    %error,
                    "Failed to check PR reply review completion; will retry"
                );
                continue;
            }
        };
        let thread_ids = thread_ids_awaiting_resolution(&threads_path);
        let Some(reason) = status.completion_reason(&thread_ids) else {
            continue;
        };

        match finish_review(reason).await {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => tracing::warn!(
                %error,
                "Failed to finish PR reply review; will retry"
            ),
        }
    }
}

impl ReviewHandler<ThreadsFrontmatter> for PrReviewReplyHandler {
    const NOTIFICATION_COMMAND_NAME: &'static str = "pr-review";

    fn build_complete_args(
        &self,
        document_path: &Path,
        tmux_target: Option<&str>,
        window_title: &str,
    ) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            "gh".into(),
            Self::NOTIFICATION_COMMAND_NAME.into(),
            "reply".into(),
            "review-complete".into(),
            document_path.as_os_str().to_os_string(),
            "--pr-number".into(),
            self.pr_number.to_string().into(),
            "--repo".into(),
            self.repo_slug.clone().into(),
        ];

        if let Some(target) = tmux_target {
            args.push("--tmux-target".into());
            args.push(target.into());
        }

        args.push("--window-title".into());
        args.push(window_title.into());

        args
    }

    fn on_review_complete(&self, document: &Document<ThreadsFrontmatter>) -> HilResult<()> {
        document.persist_approval_state()?;
        if document.frontmatter.is_approved() {
            println!(
                "{}",
                formatdoc! {"
                    Replies approved. Run the following command to push:

                        a gh pr-review reply push {pr_number} -R {repo}
                ",
                    pr_number = self.pr_number,
                    repo = self.repo_slug,
                }
            );
        } else {
            println!("Not approved. Set 'submit: true' and save to approve.");
        }

        Ok(())
    }

    fn on_watch_web_review_complete(
        &self,
        document: &Document<ThreadsFrontmatter>,
    ) -> HilResult<()> {
        document.persist_approval_state()
    }

    fn on_review_finished(
        &self,
        document: &Document<ThreadsFrontmatter>,
        reason: ReviewFinishReason,
    ) -> HilResult<()> {
        match reason {
            ReviewFinishReason::ExternalRequest => self.on_review_complete(document),
            ReviewFinishReason::RepliesPushed
            | ReviewFinishReason::ReplyThreadsResolved
            | ReviewFinishReason::PullRequestClosed
            | ReviewFinishReason::PullRequestMerged => {
                let content = std::fs::read_to_string(&document.path)?;
                let updated_content = yaml_frontmatter::reset_bool_fields(&content, &["submit"]);
                if document.frontmatter.submit && updated_content == content {
                    return Err(HumanInTheLoopError::CommandFailed(format!(
                        "Failed to reset submit in frontmatter at {}",
                        document.path.display(),
                    )));
                }
                if updated_content != content {
                    std::fs::write(&document.path, updated_content)?;
                }
                document.remove_approval()?;
                Ok(())
            }
        }
    }
}

pub async fn run_review(args: &ReviewArgs) -> anyhow::Result<()> {
    let (owner, repo) = git::get_repo_owner_and_name(args.repo.as_deref())?;

    let storage = ThreadStorage::new(&owner, &repo, args.pr_number);
    let threads_path = storage.threads_path();

    if !storage.exists() {
        return Err(super::error::PrReviewError::NoPulledData.into());
    }

    let config = load_config()?;
    let window_title = format!("PR Review: {owner}/{repo} #{}", args.pr_number);

    let handler = PrReviewReplyHandler {
        pr_number: args.pr_number,
        repo_slug: format!("{owner}/{repo}"),
    };

    let completion_monitor = tokio::spawn(monitor_reply_review_completion(
        owner,
        repo,
        args.pr_number,
        threads_path.clone(),
        threads_path.clone(),
    ));

    let review_path = threads_path.clone();
    let review = tokio::task::spawn_blocking(move || {
        exit_code::exit_on_review_failure(start_review_with_completion::<ThreadsFrontmatter, _>(
            &review_path,
            &window_title,
            &handler,
            &config.editor,
            config.notification.enabled,
        ))
    })
    .await??;
    completion_monitor.abort();

    let Some(review) = review else {
        crate::shared::run_journal::finish_exit_code(exit_code::ALREADY_OPEN);
        std::process::exit(exit_code::ALREADY_OPEN);
    };

    let outcome = reply_review_outcome(
        &review.document,
        review.finish_reason,
        review.action_result.as_ref(),
    );
    match outcome {
        ReplyReviewOutcome::FinishedByPush => {
            println!("Reply review finished because push succeeded.");
        }
        ReplyReviewOutcome::FinishedByResolvedThreads => {
            println!("Reply review finished because all drafted threads were resolved.");
        }
        ReplyReviewOutcome::FinishedByClosedPr => {
            println!("Reply review finished because the pull request was closed.");
        }
        ReplyReviewOutcome::FinishedByMergedPr => {
            println!("Reply review finished because the pull request was merged.");
        }
        ReplyReviewOutcome::PostedByWatchWeb => {
            println!("Reply review finished because watch-web posted the replies.");
        }
        ReplyReviewOutcome::Approved => {}
        ReplyReviewOutcome::NotApproved => eprintln!("Review not approved."),
    }

    let code = outcome.exit_code();
    if code != 0 {
        crate::shared::run_journal::finish_exit_code(code);
        std::process::exit(code);
    }

    Ok(())
}

pub fn run_review_complete(args: &ReviewCompleteArgs) -> anyhow::Result<()> {
    // Create FIFO guard first to ensure signaling even if load_config fails
    let mut fifo_guard = args.done_fifo.as_deref().map(FifoSignalGuard::new);
    let cleanup_guard = CleanupGuard::from_launcher_args(
        &args.filepath,
        args.review_lock_id.as_deref(),
        args.tmux_target.clone(),
    )?;

    let config = load_config()?;

    let handler = PrReviewReplyHandler {
        pr_number: args.pr_number,
        repo_slug: args.repo.clone(),
    };

    complete_review::<ThreadsFrontmatter, _, _>(
        &args.filepath,
        args.window_title.as_deref(),
        &handler,
        &config.editor,
        args.finish_fifo.as_deref(),
        &cleanup_guard,
        fifo_guard.as_mut(),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::github::PrState;
    use indoc::indoc;

    fn write_review_threads(path: &Path, thread_ids: &[&str]) {
        let threads: Vec<_> = thread_ids
            .iter()
            .map(|id| (*id, "[ ]", "Draft response"))
            .collect();
        write_threads(path, &threads);
    }

    /// Each thread is `(thread_id, resolve_checkbox, draft_reply)`.
    fn write_threads(path: &Path, threads: &[(&str, &str, &str)]) {
        let mut content = indoc! {"
            ---
            pr: 17
            repo: sample-org/sample-repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: false
            ---
        "}
        .to_string();
        for (thread_id, checkbox, draft) in threads {
            content.push_str(&formatdoc! {"
                <!-- thread: {thread_id} path: src/lib.rs:10 -->
                - {checkbox} resolve
                <!-- comment: @reviewer 2024-01-15T10:30:00Z -->
                Review comment
                <!-- /comment -->
                {draft}
            "});
            content.push('\n');
        }
        std::fs::write(path, content).expect("write review threads");
    }

    #[cfg(unix)]
    #[rstest::rstest]
    #[case::with_tmux(
        42,
        Some("sess:1.0"),
        "Test Title",
        vec![
            "gh", "pr-review", "reply", "review-complete",
            "/tmp/threads.md", "--pr-number", "42",
            "--repo", "fohte/armyknife",
            "--tmux-target", "sess:1.0",
            "--window-title", "Test Title",
        ],
    )]
    #[case::without_tmux(
        10,
        None,
        "Title",
        vec![
            "gh", "pr-review", "reply", "review-complete",
            "/tmp/threads.md", "--pr-number", "10",
            "--repo", "fohte/armyknife",
            "--window-title", "Title",
        ],
    )]
    fn review_handler_command_and_build_review_args(
        #[case] pr_number: u64,
        #[case] tmux_target: Option<&str>,
        #[case] window_title: &str,
        #[case] expected: Vec<&str>,
    ) {
        let handler = PrReviewReplyHandler {
            pr_number,
            repo_slug: "fohte/armyknife".to_string(),
        };

        let path = std::path::PathBuf::from("/tmp/threads.md");
        let args = handler.build_complete_args(&path, tmux_target, window_title);

        let args_str: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let expected: Vec<String> = expected.iter().map(|arg| arg.to_string()).collect();
        assert_eq!(
            (PrReviewReplyHandler::NOTIFICATION_COMMAND_NAME, args_str),
            ("pr-review", expected),
        );
    }

    fn reply_document(submit: bool) -> Document<ThreadsFrontmatter> {
        Document::<ThreadsFrontmatter>::from_content(
            std::path::PathBuf::from("threads.md"),
            &formatdoc! {"
                ---
                pr: 123
                repo: example/repo
                pulled_at: '2024-01-15T10:00:00Z'
                submit: {submit}
                ---
                Draft reply
            "},
        )
        .expect("threads document should parse")
    }

    #[rstest::rstest]
    #[case::approved(true, None, ReplyReviewOutcome::Approved, 0)]
    #[case::not_approved(false, None, ReplyReviewOutcome::NotApproved, 1)]
    #[case::external_finish_not_approved(
        false,
        Some(ReviewFinishReason::ExternalRequest),
        ReplyReviewOutcome::NotApproved,
        1
    )]
    #[case::finished_by_push(
        false,
        Some(ReviewFinishReason::RepliesPushed),
        ReplyReviewOutcome::FinishedByPush,
        5
    )]
    #[case::finished_by_resolved_threads(
        false,
        Some(ReviewFinishReason::ReplyThreadsResolved),
        ReplyReviewOutcome::FinishedByResolvedThreads,
        5
    )]
    #[case::finished_by_closed_pr(
        false,
        Some(ReviewFinishReason::PullRequestClosed),
        ReplyReviewOutcome::FinishedByClosedPr,
        5
    )]
    #[case::finished_by_merged_pr(
        false,
        Some(ReviewFinishReason::PullRequestMerged),
        ReplyReviewOutcome::FinishedByMergedPr,
        5
    )]
    fn reply_review_outcome_reports_push_completion(
        #[case] approved: bool,
        #[case] finish_reason: Option<ReviewFinishReason>,
        #[case] expected: ReplyReviewOutcome,
        #[case] expected_exit_code: i32,
    ) {
        let outcome = reply_review_outcome(&reply_document(approved), finish_reason, None);

        assert_eq!(
            (outcome, outcome.exit_code()),
            (expected, expected_exit_code),
        );
    }

    #[rstest::rstest]
    #[case::successful_reply_post(
        true,
        ReviewDocumentAction::PostReplies,
        true,
        ReplyReviewOutcome::PostedByWatchWeb,
        5
    )]
    #[case::failed_reply_post(
        false,
        ReviewDocumentAction::PostReplies,
        false,
        ReplyReviewOutcome::NotApproved,
        1
    )]
    #[case::failed_reply_post_with_submit_remaining(
        true,
        ReviewDocumentAction::PostReplies,
        false,
        ReplyReviewOutcome::NotApproved,
        1
    )]
    #[case::unrelated_action(
        false,
        ReviewDocumentAction::CreatePr,
        true,
        ReplyReviewOutcome::NotApproved,
        1
    )]
    fn reply_review_outcome_follows_the_watch_web_reply_post(
        #[case] submit: bool,
        #[case] action: ReviewDocumentAction,
        #[case] succeeded: bool,
        #[case] expected: ReplyReviewOutcome,
        #[case] expected_exit_code: i32,
    ) {
        let action_result = ReviewDocumentActionResult::new(
            action,
            succeeded,
            "Action result.".to_owned(),
            "document-hash".to_owned(),
            None,
        );

        let outcome = reply_review_outcome(&reply_document(submit), None, Some(&action_result));

        assert_eq!(
            (outcome, outcome.exit_code()),
            (expected, expected_exit_code),
        );
    }

    #[rstest::rstest]
    #[case::unresolved_draft(
        PrState::Open,
        &["PRRT_fake_first"],
        &[],
        None
    )]
    #[case::resolved_draft(
        PrState::Open,
        &["PRRT_fake_first"],
        &["PRRT_fake_first"],
        Some(ReviewFinishReason::ReplyThreadsResolved)
    )]
    #[case::partially_resolved_drafts(
        PrState::Open,
        &["PRRT_fake_first", "PRRT_fake_second"],
        &["PRRT_fake_first"],
        None
    )]
    #[case::no_drafts(
        PrState::Open,
        &[],
        &["PRRT_fake_first"],
        None
    )]
    #[case::closed_pr(
        PrState::Closed,
        &["PRRT_fake_first"],
        &[],
        Some(ReviewFinishReason::PullRequestClosed)
    )]
    #[case::merged_pr(
        PrState::Merged,
        &["PRRT_fake_first"],
        &[],
        Some(ReviewFinishReason::PullRequestMerged)
    )]
    fn reply_review_completion_checks_pr_and_draft_thread_states(
        #[case] state: PrState,
        #[case] drafted_ids: &[&str],
        #[case] resolved_ids: &[&str],
        #[case] expected: Option<ReviewFinishReason>,
    ) {
        let status = ReplyReviewStatus {
            state,
            resolved_thread_ids: resolved_ids.iter().map(|id| (*id).to_string()).collect(),
        };
        let drafted_thread_ids = drafted_ids.iter().map(|id| (*id).to_string()).collect();

        assert_eq!(status.completion_reason(&drafted_thread_ids), expected);
    }

    #[tokio::test]
    async fn monitor_retries_fetch_errors_and_reads_drafts_after_startup() {
        let temp_dir = tempfile::TempDir::new().expect("temporary review directory");
        let threads_path = temp_dir.path().join("threads.md");
        write_review_threads(&threads_path, &[]);
        let mut fetch_count = 0;
        let mut fetch_results = std::collections::VecDeque::from([
            Err(anyhow::anyhow!("transient GitHub failure")),
            Ok(ReplyReviewStatus {
                state: PrState::Open,
                resolved_thread_ids: HashSet::from(["PRRT_fake_unrelated".to_string()]),
            }),
            Ok(ReplyReviewStatus {
                state: PrState::Open,
                resolved_thread_ids: HashSet::new(),
            }),
            Ok(ReplyReviewStatus {
                state: PrState::Open,
                resolved_thread_ids: HashSet::from(["PRRT_fake_first".to_string()]),
            }),
            Ok(ReplyReviewStatus {
                state: PrState::Closed,
                resolved_thread_ids: HashSet::new(),
            }),
        ]);
        let mut finish_reasons = Vec::new();

        monitor_reply_review_completion_with(
            "sample-org".to_string(),
            "sample-repo".to_string(),
            17,
            threads_path.clone(),
            Duration::ZERO,
            || {
                fetch_count += 1;
                if fetch_count == 3 {
                    write_review_threads(&threads_path, &["PRRT_fake_first"]);
                }
                std::future::ready(
                    fetch_results
                        .pop_front()
                        .unwrap_or_else(|| Err(anyhow::anyhow!("no response available"))),
                )
            },
            |reason| {
                finish_reasons.push(reason);
                std::future::ready(Ok(true))
            },
        )
        .await;

        assert_eq!(
            (fetch_count, finish_reasons),
            (4, vec![ReviewFinishReason::ReplyThreadsResolved]),
        );
    }

    #[tokio::test]
    async fn monitor_reloads_drafts_added_while_review_is_open() {
        let temp_dir = tempfile::TempDir::new().expect("temporary review directory");
        let threads_path = temp_dir.path().join("threads.md");
        write_review_threads(&threads_path, &["PRRT_fake_first"]);
        let first_thread = "PRRT_fake_first".to_string();
        let second_thread = "PRRT_fake_second".to_string();
        let mut fetch_count = 0;
        let mut fetch_results = std::collections::VecDeque::from([
            Ok(ReplyReviewStatus {
                state: PrState::Open,
                resolved_thread_ids: HashSet::from([first_thread.clone()]),
            }),
            Ok(ReplyReviewStatus {
                state: PrState::Open,
                resolved_thread_ids: HashSet::from([first_thread.clone(), second_thread.clone()]),
            }),
            Ok(ReplyReviewStatus {
                state: PrState::Closed,
                resolved_thread_ids: HashSet::new(),
            }),
        ]);
        let mut finish_reasons = Vec::new();

        monitor_reply_review_completion_with(
            "sample-org".to_string(),
            "sample-repo".to_string(),
            17,
            threads_path.clone(),
            Duration::ZERO,
            || {
                fetch_count += 1;
                if fetch_count == 1 {
                    write_review_threads(&threads_path, &["PRRT_fake_first", "PRRT_fake_second"]);
                }
                std::future::ready(
                    fetch_results
                        .pop_front()
                        .unwrap_or_else(|| Err(anyhow::anyhow!("no response available"))),
                )
            },
            |reason| {
                finish_reasons.push(reason);
                std::future::ready(Ok(true))
            },
        )
        .await;

        assert_eq!(
            (fetch_count, finish_reasons),
            (2, vec![ReviewFinishReason::ReplyThreadsResolved]),
        );
    }

    #[tokio::test]
    async fn monitor_retries_finish_after_unsaved_editor_rejection() {
        let temp_dir = tempfile::TempDir::new().expect("temporary review directory");
        let threads_path = temp_dir.path().join("threads.md");
        write_review_threads(&threads_path, &[]);
        let mut fetch_count = 0;
        let mut finish_count = 0;

        monitor_reply_review_completion_with(
            "sample-org".to_string(),
            "sample-repo".to_string(),
            17,
            threads_path,
            Duration::ZERO,
            || {
                fetch_count += 1;
                std::future::ready(Ok(ReplyReviewStatus {
                    state: PrState::Closed,
                    resolved_thread_ids: HashSet::new(),
                }))
            },
            |_| {
                finish_count += 1;
                if finish_count == 1 {
                    std::future::ready(Err(anyhow::Error::new(
                        crate::shared::human_in_the_loop::HumanInTheLoopError::
                            ReviewEditorUnsavedInput,
                    )))
                } else {
                    std::future::ready(Ok(true))
                }
            },
        )
        .await;

        assert_eq!((fetch_count, finish_count), (2, 2));
    }

    #[rstest::rstest]
    #[case::unresolved_resolve_only_thread(
        &[("PRRT_fake_first", "[ ]", "Draft response"), ("PRRT_fake_second", "[x]", "")],
        &["PRRT_fake_first"],
        None
    )]
    #[case::resolved_resolve_only_thread(
        &[("PRRT_fake_first", "[ ]", "Draft response"), ("PRRT_fake_second", "[x]", "")],
        &["PRRT_fake_first", "PRRT_fake_second"],
        Some(ReviewFinishReason::ReplyThreadsResolved)
    )]
    #[case::resolve_ticks_without_drafts(
        &[("PRRT_fake_first", "[x]", "")],
        &["PRRT_fake_first"],
        None
    )]
    #[case::untouched_thread_is_ignored(
        &[("PRRT_fake_first", "[ ]", "Draft response"), ("PRRT_fake_second", "[ ]", "")],
        &["PRRT_fake_first"],
        Some(ReviewFinishReason::ReplyThreadsResolved)
    )]
    fn reply_review_completion_waits_for_drafted_and_ticked_threads(
        #[case] threads: &[(&str, &str, &str)],
        #[case] resolved_ids: &[&str],
        #[case] expected: Option<ReviewFinishReason>,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temporary review directory");
        let path = temp_dir.path().join("threads.md");
        write_threads(&path, threads);
        let status = ReplyReviewStatus {
            state: PrState::Open,
            resolved_thread_ids: resolved_ids.iter().map(|id| (*id).to_string()).collect(),
        };

        assert_eq!(
            status.completion_reason(&thread_ids_awaiting_resolution(&path)),
            expected,
        );
    }

    #[rstest::rstest]
    fn push_completion_resets_submit_and_removes_approval() {
        use tempfile::TempDir;

        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().expect("temporary review directory");
        let path = temp_dir.path().join("threads.md");
        let content = indoc! {"
            ---
            pr: 123
            repo: example/repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: true
            ---
            Draft reply
        "};
        std::fs::write(&path, content).expect("write approved reply document");
        let document = Document::<ThreadsFrontmatter>::from_path(path.clone())
            .expect("load approved reply document");
        document.save_approval().expect("save approval");
        let handler = PrReviewReplyHandler {
            pr_number: 123,
            repo_slug: "example/repo".to_string(),
        };

        let outcome = (
            handler
                .on_review_finished(&document, ReviewFinishReason::RepliesPushed)
                .map_err(|error| error.to_string()),
            std::fs::read_to_string(path).expect("read reset reply document"),
            document.approval_manager().exists(),
        );

        assert_eq!(
            outcome,
            (
                Ok(()),
                indoc! {"
                    ---
                    pr: 123
                    repo: example/repo
                    pulled_at: '2024-01-15T10:00:00Z'
                    submit: false
                    ---
                    Draft reply
                "}
                .to_string(),
                false,
            ),
        );
    }

    #[rstest::rstest]
    #[case::resolved_threads(ReviewFinishReason::ReplyThreadsResolved)]
    #[case::closed_pr(ReviewFinishReason::PullRequestClosed)]
    #[case::merged_pr(ReviewFinishReason::PullRequestMerged)]
    fn automatic_completion_clears_approval_without_approving(#[case] reason: ReviewFinishReason) {
        use tempfile::TempDir;

        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().expect("temporary review directory");
        let path = temp_dir.path().join("threads.md");
        let content = indoc! {"
            ---
            pr: 123
            repo: example/repo
            pulled_at: '2024-01-15T10:00:00Z'
            submit: true
            ---
            Draft reply
        "};
        std::fs::write(&path, content).expect("write reply document");
        let document =
            Document::<ThreadsFrontmatter>::from_path(path.clone()).expect("load reply document");
        document.save_approval().expect("save approval");
        let handler = PrReviewReplyHandler {
            pr_number: 123,
            repo_slug: "example/repo".to_string(),
        };

        let actual = (
            handler
                .on_review_finished(&document, reason)
                .map_err(|error| error.to_string()),
            std::fs::read_to_string(path).expect("read updated reply document"),
            document.approval_manager().exists(),
        );

        assert_eq!(
            actual,
            (
                Ok(()),
                indoc! {"
                    ---
                    pr: 123
                    repo: example/repo
                    pulled_at: '2024-01-15T10:00:00Z'
                    submit: false
                    ---
                    Draft reply
                "}
                .to_string(),
                false,
            ),
        );
    }
}
