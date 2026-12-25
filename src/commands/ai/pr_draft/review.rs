use clap::Args;
use indoc::formatdoc;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::common::{DraftFile, Frontmatter, RepoInfo};
use super::hooks::{HookContext, HookRunner, PRE_PR_REVIEW_HOOK, default_runner, run_pr_hook};
use crate::shared::config::load_config;
use crate::shared::human_in_the_loop::{
    CleanupGuard, Document, DocumentSchema, FifoSignalGuard, Result as HilResult,
    ReviewDocumentAction, ReviewDocumentActionResult, ReviewHandler, complete_review, exit_code,
    start_review_with_completion,
};

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ReviewArgs {
    /// Path to the draft file (auto-detected if not specified)
    pub filepath: Option<PathBuf>,

    /// Base branch for the PR, recorded in the draft for `submit` to use
    #[arg(long)]
    pub base: Option<String>,
}

/// Internal command to complete the review process after Neovim exits.
/// This is called by WezTerm, not directly by users.
#[derive(Args, Clone, PartialEq, Eq)]
pub struct ReviewCompleteArgs {
    /// Path to the draft file
    pub filepath: PathBuf,

    /// tmux session to restore after review
    #[arg(long)]
    pub tmux_target: Option<String>,

    /// Window title for Neovim
    #[arg(long)]
    pub window_title: Option<String>,

    /// Internal: FIFO path to signal completion to the waiting start_review process
    #[arg(long, hide = true)]
    pub done_fifo: Option<PathBuf>,

    /// Internal: FIFO path for watch-web to request review completion
    #[arg(long, hide = true)]
    pub finish_fifo: Option<PathBuf>,

    /// Internal: identifier of the lock created by the review launcher
    #[arg(long, hide = true)]
    pub review_lock_id: Option<String>,
}

/// Handler for PR draft review sessions.
pub struct PrDraftReviewHandler;

impl ReviewHandler<Frontmatter> for PrDraftReviewHandler {
    const NOTIFICATION_COMMAND_NAME: &'static str = "pr-draft";
    const PENDING_REVIEW_MARKER: Option<&'static str> =
        Some(crate::shared::human_in_the_loop::PR_DRAFT_REVIEW_MARKER);

    fn build_complete_args(
        &self,
        document_path: &Path,
        tmux_target: Option<&str>,
        window_title: &str,
    ) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            "ai".into(),
            Self::NOTIFICATION_COMMAND_NAME.into(),
            "review-complete".into(),
            document_path.as_os_str().to_os_string(),
        ];

        if let Some(target) = tmux_target {
            args.push("--tmux-target".into());
            args.push(target.into());
        }

        args.push("--window-title".into());
        args.push(window_title.into());

        args
    }

    fn on_review_complete(&self, document: &Document<Frontmatter>) -> HilResult<()> {
        document.persist_approval_state()?;
        if document.frontmatter.is_approved() {
            println!(
                "{}",
                formatdoc! {"
                    PR approved. Run the following command to create the PR:

                        a ai pr-draft submit
                "}
            );
        } else {
            println!("PR not approved. Set 'steps.submit: true' and save to approve.");
        }

        Ok(())
    }

    fn on_watch_web_review_complete(&self, document: &Document<Frontmatter>) -> HilResult<()> {
        document.persist_approval_state()
    }
}

pub fn run(args: &ReviewArgs) -> anyhow::Result<()> {
    run_impl(args, default_runner())
}

fn run_impl(args: &ReviewArgs, run_hook: HookRunner<'_>) -> anyhow::Result<()> {
    let (draft_path, owner, repo, branch) = match &args.filepath {
        Some(path) => {
            let (owner, repo, branch) = DraftFile::parse_path(path).ok_or_else(|| {
                let display = path.display();
                anyhow::anyhow!("Invalid draft path: {display}")
            })?;
            (path.clone(), owner, repo, branch)
        }
        None => {
            let repo_info = RepoInfo::from_git_only()?;
            let path = DraftFile::path_for(&repo_info);
            (path, repo_info.owner, repo_info.repo, repo_info.branch)
        }
    };

    let config = load_config()?;
    let window_title = format!("PR: {owner}/{repo} @ {branch}");

    // Read the draft once and reuse it for both the pre-review hook (which
    // needs title + body) and the post-review steps comparison (which only
    // needs frontmatter).
    let mut before = DraftFile::from_path(draft_path.clone())?;
    if let Some(base) = &args.base {
        before.record_base(base)?;
    }

    // Fire pre-pr-review before opening the editor so user-defined lints
    // surface here (where the user is about to edit the file) rather than
    // later at submit time, which would force a round-trip back into review.
    let context = HookContext {
        owner: &owner,
        repo: &repo,
        head_branch: &branch,
        base_branch: "",
        update_pr_number: None,
    };
    run_pr_hook(
        PRE_PR_REVIEW_HOOK,
        &before.frontmatter.title,
        &before.body,
        &context,
        run_hook,
    )?;

    // Approval is signaled by the user flipping `steps.submit` (or
    // `steps.ready-for-translation`) to `true` inside the editor. If those
    // flags already arrive as `true` on disk (e.g. an upstream generator
    // embedded them), force them back to `false` so the flip remains a
    // meaningful gesture.
    if before.reset_approval_flags()? {
        eprintln!(
            "Reset steps.submit / steps.ready-for-translation to false before opening editor."
        );
    }

    let review =
        exit_code::exit_on_review_failure(start_review_with_completion::<Frontmatter, _>(
            &draft_path,
            &window_title,
            &PrDraftReviewHandler,
            &config.editor,
            config.notification.enabled,
        ))?;

    // If the editor was already open, exit with a distinct code so callers
    // can distinguish "already open" from "user did not approve".
    let Some(review) = review else {
        crate::shared::run_journal::finish_exit_code(exit_code::ALREADY_OPEN);
        std::process::exit(exit_code::ALREADY_OPEN);
    };

    let steps_changed = review.document.frontmatter.steps != before.frontmatter.steps;
    let code = review_exit_code(steps_changed, review.action_result.as_ref());
    if code == exit_code::NOT_APPROVED {
        // A failed watch-web action leaves the steps changed.
        let reason = if steps_changed {
            ""
        } else {
            "No steps changed. "
        };
        eprintln!("{reason}Review not approved.");
    } else if steps_changed {
        eprintln!("Review completed. Steps updated.");
    }
    if code != 0 {
        crate::shared::run_journal::finish_exit_code(code);
        std::process::exit(code);
    }

    Ok(())
}

fn review_exit_code(
    steps_changed: bool,
    action_result: Option<&ReviewDocumentActionResult>,
) -> i32 {
    exit_code::for_completed_review(
        steps_changed,
        action_result,
        &[ReviewDocumentAction::CreatePr],
    )
}

pub fn run_complete(args: &ReviewCompleteArgs) -> anyhow::Result<()> {
    // Create FIFO guard first to ensure signaling even if load_config fails
    let mut fifo_guard = args.done_fifo.as_deref().map(FifoSignalGuard::new);
    let cleanup_guard = CleanupGuard::from_launcher_args(
        &args.filepath,
        args.review_lock_id.as_deref(),
        args.tmux_target.clone(),
    )?;

    let config = load_config()?;

    complete_review::<Frontmatter, _, _>(
        &args.filepath,
        args.window_title.as_deref(),
        &PrDraftReviewHandler,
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
    use crate::shared::env_var::EnvVars;
    use indoc::indoc;
    use std::fs;
    use std::sync::Mutex;

    #[rstest::rstest]
    #[case::pr_created_without_step_changes(false, Some(ReviewDocumentAction::CreatePr), true, 5)]
    #[case::pr_created_with_step_changes(true, Some(ReviewDocumentAction::CreatePr), true, 5)]
    #[case::unrelated_successful_action_does_not_approve(
        false,
        Some(ReviewDocumentAction::PostReplies),
        true,
        1
    )]
    #[case::failed_pr_creation_without_step_changes(
        false,
        Some(ReviewDocumentAction::CreatePr),
        false,
        1
    )]
    #[case::failed_pr_creation_with_step_changes(
        true,
        Some(ReviewDocumentAction::CreatePr),
        false,
        1
    )]
    #[case::no_action_and_no_step_changes_remains_unapproved(false, None, false, 1)]
    #[case::editor_step_changes_still_succeed(true, None, false, 0)]
    fn review_exit_code_tells_whether_a_submit_is_left(
        #[case] steps_changed: bool,
        #[case] action: Option<ReviewDocumentAction>,
        #[case] action_succeeded: bool,
        #[case] expected: i32,
    ) {
        let action_result = action.map(|action| {
            ReviewDocumentActionResult::new(
                action,
                action_succeeded,
                "Action result.".to_owned(),
                "document-hash".to_owned(),
                None,
            )
        });

        assert_eq!(
            review_exit_code(steps_changed, action_result.as_ref()),
            expected,
        );
    }

    #[cfg(unix)]
    #[test]
    fn review_handler_uses_notification_command_and_preserves_non_utf_paths() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let mut filename = OsString::from_vec(vec![b'b', b'r', b'a', b'n', b'c', b'h', 0xff]);
        filename.push(".md");
        let draft_path = DraftFile::draft_dir()
            .join("owner")
            .join("repo")
            .join(std::path::PathBuf::from(filename));

        let handler = PrDraftReviewHandler;
        let args = handler.build_complete_args(&draft_path, None, "Draft review");
        assert_eq!(
            (PrDraftReviewHandler::NOTIFICATION_COMMAND_NAME, args),
            (
                "pr-draft",
                vec![
                    "ai".into(),
                    "pr-draft".into(),
                    "review-complete".into(),
                    draft_path.as_os_str().to_os_string(),
                    "--window-title".into(),
                    "Draft review".into(),
                ],
            ),
        );
    }

    #[test]
    fn review_handler_marks_pr_draft_pending_reviews() {
        assert_eq!(
            <PrDraftReviewHandler as ReviewHandler<Frontmatter>>::PENDING_REVIEW_MARKER,
            Some(crate::shared::human_in_the_loop::PR_DRAFT_REVIEW_MARKER),
        );
    }

    /// Write a minimal draft file under [`DraftFile::draft_dir`] so `run_impl`
    /// can locate it via the `--filepath` argument.
    fn write_draft(owner: &str, repo: &str, branch: &str, body: &str) -> PathBuf {
        let repo_info = RepoInfo {
            owner: owner.to_string(),
            repo: repo.to_string(),
            branch: branch.to_string(),
            is_private: true,
        };
        let path = DraftFile::path_for(&repo_info);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        let content = format!(
            indoc! {r#"
                ---
                title: "Review hook test"
                steps:
                  submit: false
                ---
                {body}
            "#},
            body = body,
        );
        fs::write(&path, content).expect("write draft");
        path
    }

    /// Isolate `load_config()` from the developer's real `XDG_CONFIG_HOME` /
    /// `HOME` so tests do not depend on host config state.
    fn with_isolated_config<R>(body: impl FnOnce() -> R) -> R {
        let tmp = tempfile::tempdir().expect("create temp config dir");
        let path = tmp.path().to_string_lossy().to_string();
        temp_env::with_vars(
            [
                ("XDG_CONFIG_HOME", Some(path.as_str())),
                ("HOME", Some(path.as_str())),
            ],
            body,
        )
    }

    #[test]
    fn run_impl_invokes_pre_pr_review_with_body_file() {
        with_isolated_config(|| {
            let draft_path = write_draft(
                "owner",
                "repo_review_hook",
                "feature/review",
                "Body referencing #999",
            );

            let captured = Mutex::new(None);
            let hook = |name: &str, env: &[(&str, &str)]| -> anyhow::Result<()> {
                let body_path = env
                    .iter()
                    .find(|(k, _)| *k == EnvVars::pr_body_file_name())
                    .map(|(_, v)| (*v).to_string())
                    .expect("body file env var present");
                let body_contents = fs::read_to_string(&body_path).expect("body file readable");
                *captured.lock().expect("capture mutex") = Some((name.to_string(), body_contents));
                // Abort before reaching start_review (which would try to launch a
                // terminal in the test environment).
                anyhow::bail!("stop after hook")
            };

            let args = ReviewArgs {
                filepath: Some(draft_path.clone()),
                base: None,
            };
            let err = run_impl(&args, &hook).expect_err("hook bail must abort run_impl");
            assert_eq!(err.to_string(), "stop after hook");

            let (name, body_contents) = captured
                .lock()
                .expect("capture mutex")
                .clone()
                .expect("hook must have been invoked");
            assert_eq!(name, PRE_PR_REVIEW_HOOK);
            assert_eq!(body_contents, "Body referencing #999\n");

            let _ = fs::remove_file(&draft_path);
        });
    }

    #[test]
    fn run_impl_returns_hook_error_to_caller() {
        with_isolated_config(|| {
            let draft_path = write_draft("owner", "repo_review_hook_err", "feature/err", "body");

            let hook = |_name: &str, _env: &[(&str, &str)]| -> anyhow::Result<()> {
                anyhow::bail!("nope")
            };

            let args = ReviewArgs {
                filepath: Some(draft_path.clone()),
                base: None,
            };
            let err = run_impl(&args, &hook).expect_err("hook failure must propagate");
            assert_eq!(err.to_string(), "nope");

            let _ = fs::remove_file(&draft_path);
        });
    }

    #[rstest::rstest]
    #[case::adds(
        "repo_review_base_add",
        indoc! {"
            ---
            title: T
            custom: kept
            steps:
              submit: false
            ---
            body
        "},
        Some("feature/lower"),
        indoc! {"
            ---
            base: feature/lower
            title: T
            custom: kept
            steps:
              submit: false
            ---
            body
        "}
    )]
    #[case::replaces(
        "repo_review_base_replace",
        indoc! {"
            ---
            title: T
            base: feature/old
            ---
            body
        "},
        Some("feature/lower"),
        indoc! {"
            ---
            title: T
            base: feature/lower
            ---
            body
        "}
    )]
    // The quotes would be lost if the file were rewritten.
    #[case::same_value_is_not_written(
        "repo_review_base_same",
        indoc! {r#"
            ---
            title: T
            base: "feature/lower"
            ---
            body
        "#},
        Some("feature/lower"),
        indoc! {r#"
            ---
            title: T
            base: "feature/lower"
            ---
            body
        "#}
    )]
    #[case::omitted_keeps_the_record(
        "repo_review_base_omitted",
        indoc! {"
            ---
            title: T
            base: feature/lower
            ---
            body
        "},
        None,
        indoc! {"
            ---
            title: T
            base: feature/lower
            ---
            body
        "}
    )]
    fn run_impl_records_the_base_branch(
        #[case] repo: &str,
        #[case] draft: &str,
        #[case] base: Option<&str>,
        #[case] expected: &str,
    ) {
        with_isolated_config(|| {
            let draft_path = write_draft("owner", repo, "feature/top", "body");
            fs::write(&draft_path, draft).expect("write draft");
            // Abort before an editor is launched.
            let hook = |_name: &str, _env: &[(&str, &str)]| -> anyhow::Result<()> {
                anyhow::bail!("stop after hook")
            };

            let args = ReviewArgs {
                filepath: Some(draft_path.clone()),
                base: base.map(str::to_string),
            };
            let result = run_impl(&args, &hook).map_err(|error| error.to_string());
            let written = fs::read_to_string(&draft_path).expect("draft should be readable");

            assert_eq!(
                (result, written.as_str()),
                (Err("stop after hook".to_string()), expected),
            );

            let _ = fs::remove_file(&draft_path);
        });
    }
}
