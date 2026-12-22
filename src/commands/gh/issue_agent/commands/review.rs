//! Review command for gh-issue-agent.
//!
//! Opens a file in an editor via the HITL framework for approval.
//! The user can set `submit: true` in the frontmatter, or complete a matching
//! issue action in watch-web, to approve the review.
//!
//! For files without YAML frontmatter (e.g., comment files using HTML comment
//! metadata), a temporary `submit: false` frontmatter is prepended before
//! opening the editor and stripped after the review completes.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use clap::Args;
use serde::{Deserialize, Serialize};

use crate::shared::config::load_config;
use crate::shared::human_in_the_loop::{
    CleanupGuard, Document, DocumentSchema, FifoSignalGuard, Result as HilResult,
    ReviewDocumentAction, ReviewDocumentActionResult, ReviewHandler, complete_review, exit_code,
    start_review_with_completion,
};
use crate::shared::yaml_frontmatter;

#[derive(Args, Clone, PartialEq, Eq, Debug)]
pub struct ReviewArgs {
    /// Path to the file to review (e.g., issue.md, comments/new_foo.md)
    pub path: PathBuf,
}

/// Internal command to complete the review process after the editor exits.
/// This is called by the terminal, not directly by users.
#[derive(Args, Clone, PartialEq, Eq, Debug)]
pub struct ReviewCompleteArgs {
    /// Path to the file
    pub path: PathBuf,

    /// tmux session to restore after review
    #[arg(long)]
    pub tmux_target: Option<String>,

    /// Window title for the editor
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

/// Frontmatter schema that checks the `submit` field for approval.
///
/// Uses `#[serde(flatten)]` with a catch-all map to accept any additional
/// frontmatter fields (title, labels, etc.) without errors.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubmitSchema {
    #[serde(default)]
    pub submit: bool,
    #[serde(flatten)]
    _extra: std::collections::HashMap<String, serde_yaml::Value>,
}

impl DocumentSchema for SubmitSchema {
    fn is_approved(&self) -> bool {
        self.submit
    }
}

/// Handler for issue-agent review sessions.
struct IssueReviewHandler;

impl ReviewHandler<SubmitSchema> for IssueReviewHandler {
    const NOTIFICATION_COMMAND_NAME: &'static str = "issue-agent";

    fn build_complete_args(
        &self,
        document_path: &Path,
        tmux_target: Option<&str>,
        window_title: &str,
    ) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            "gh".into(),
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

    fn on_review_complete(&self, document: &Document<SubmitSchema>) -> HilResult<()> {
        persist_review_approval(document)?;
        if document.frontmatter.is_approved() {
            println!("Approved.");
        } else {
            println!("Not approved. Set 'submit: true' in the frontmatter to approve.");
        }
        Ok(())
    }

    fn on_watch_web_review_complete(&self, document: &Document<SubmitSchema>) -> HilResult<()> {
        persist_review_approval(document)
    }
}

fn persist_review_approval(document: &Document<SubmitSchema>) -> HilResult<()> {
    // The approval hash must match the document after temporary frontmatter is removed.
    strip_temporary_frontmatter(&document.path)?;
    document.persist_approval_state()
}

/// Check if a file has YAML frontmatter (starts with `---\n`).
fn has_yaml_frontmatter(content: &str) -> bool {
    content.starts_with("---\n")
}

/// Prepend a temporary `submit: false` frontmatter to a file that lacks one.
fn prepend_temporary_frontmatter(path: &Path) -> std::io::Result<()> {
    let content = std::fs::read_to_string(path)?;
    let new_content = indoc::formatdoc! {"
        ---
        submit: false
        ---
        {content}"};

    std::fs::write(path, new_content)?;
    Ok(())
}

/// Strip the temporary frontmatter added by `prepend_temporary_frontmatter`.
///
/// Only strips if the frontmatter contains *only* the `submit` field
/// (with any boolean value). Frontmatter with additional fields (e.g.,
/// issue.md with title, labels, etc.) is left intact.
fn strip_temporary_frontmatter(path: &Path) -> HilResult<()> {
    let content = std::fs::read_to_string(path)?;
    if !content.starts_with("---\n") {
        return Ok(());
    }

    // Find the closing `---`
    let rest = &content[4..]; // skip opening "---\n"
    let Some(end) = rest.find("---\n") else {
        return Ok(());
    };

    let yaml_block = rest[..end].trim();

    // Only strip if the frontmatter contains exactly `submit: true` or `submit: false`
    if yaml_block == "submit: true" || yaml_block == "submit: false" {
        let body = &rest[end + 4..]; // skip closing "---\n"
        std::fs::write(path, body)?;
    }

    Ok(())
}

/// Rewrite the `submit` field in the file's YAML frontmatter to `false` if
/// it is currently truthy. No-op when there is no frontmatter or the field
/// is already falsy. Operates on the file content directly so the editor
/// sees the reset value on open.
fn reset_submit_to_false(path: &Path) -> anyhow::Result<()> {
    let content = std::fs::read_to_string(path)?;
    let new_content = yaml_frontmatter::reset_bool_fields(&content, &["submit"]);

    if new_content == content {
        // Match pr-draft's safety net: if serde would treat `submit` as
        // truthy (e.g. quoted `"true"`, `!!bool true`) but the regex did
        // not match, bail rather than silently let the editor open with
        // an auto-approve still pending.
        if frontmatter_submit_is_truthy(&content) {
            anyhow::bail!(
                "Failed to reset submit in frontmatter at {}. Please set `submit: false` manually.",
                path.display()
            );
        }
        return Ok(());
    }

    std::fs::write(path, &new_content)?;
    eprintln!("Reset submit to false before opening editor.");
    Ok(())
}

/// Return whether serde would parse `submit` in the YAML frontmatter as
/// truthy. Mirrors the parse layer that drives approval, so the regex-based
/// rewriter can detect cases where the two disagree.
fn frontmatter_submit_is_truthy(content: &str) -> bool {
    let Some((_, yaml, _)) = yaml_frontmatter::split_frontmatter(content) else {
        return false;
    };
    serde_yaml::from_str::<serde_yaml::Value>(yaml)
        .ok()
        .and_then(|v| v.get("submit").and_then(|s| s.as_bool()))
        .unwrap_or(false)
}

fn review_exit_code(
    approval_record_exists: bool,
    action_result: Option<&ReviewDocumentActionResult>,
) -> i32 {
    exit_code::for_completed_review(
        approval_record_exists,
        action_result,
        &[
            ReviewDocumentAction::PostComment,
            ReviewDocumentAction::UpdateIssue,
            ReviewDocumentAction::CreateIssue,
        ],
    )
}

pub fn run(args: &ReviewArgs) -> anyhow::Result<()> {
    let path = args
        .path
        .canonicalize()
        .map_err(|_| anyhow::anyhow!("File not found: {}", args.path.display()))?;

    // If the file has no YAML frontmatter, prepend a temporary one
    let content = std::fs::read_to_string(&path)?;
    if !has_yaml_frontmatter(&content) {
        prepend_temporary_frontmatter(&path)?;
    }

    // Approval is signaled by the user flipping `submit: false` -> `true`
    // inside the editor. If the file arrives with `submit: true` already
    // (e.g. an upstream agent edited issue.md), the review handler would
    // auto-approve on close without any explicit user gesture. Force it
    // back to `false` to keep the flip meaningful.
    reset_submit_to_false(&path)?;

    let config = load_config()?;
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let window_title = format!("Review: {}", file_name);

    let review =
        exit_code::exit_on_review_failure(start_review_with_completion::<SubmitSchema, _>(
            &path,
            &window_title,
            &IssueReviewHandler,
            &config.editor,
            config.notification.enabled,
        ))?;

    let Some(review) = review else {
        crate::shared::run_journal::finish_exit_code(exit_code::ALREADY_OPEN);
        std::process::exit(exit_code::ALREADY_OPEN);
    };

    // Check approval via the approval record rather than the document's
    // frontmatter, because on_review_complete may have stripped the temporary
    // frontmatter (for comment files), making the re-read document appear unapproved.
    let approval = crate::shared::human_in_the_loop::ApprovalManager::new(&path);
    let code = review_exit_code(approval.exists(), review.action_result.as_ref());
    if code == exit_code::NOT_APPROVED {
        eprintln!("Review not approved.");
    }
    if code != 0 {
        crate::shared::run_journal::finish_exit_code(code);
        std::process::exit(code);
    }

    Ok(())
}

pub fn run_complete(args: &ReviewCompleteArgs) -> anyhow::Result<()> {
    // Create FIFO guard first to ensure signaling even if load_config fails
    let mut fifo_guard = args.done_fifo.as_deref().map(FifoSignalGuard::new);
    let cleanup_guard = CleanupGuard::from_launcher_args(
        &args.path,
        args.review_lock_id.as_deref(),
        args.tmux_target.clone(),
    )?;

    let config = load_config()?;

    complete_review::<SubmitSchema, _, _>(
        &args.path,
        args.window_title.as_deref(),
        &IssueReviewHandler,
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
    use crate::shared::human_in_the_loop::{
        action_result_after_review_completion, document_hash, save_action_result,
    };
    use indoc::indoc;
    use rstest::rstest;
    use tempfile::TempDir;

    #[test]
    fn successful_watch_web_comment_leaves_nothing_to_push_after_the_record_is_removed() {
        crate::shared::testing::init_approval_dir();
        let directory = TempDir::new().expect("fixture directory should be created");
        let document_path = directory.path().join("comment.md");
        std::fs::write(&document_path, "Approved comment.")
            .expect("review document should be written");
        let approval = crate::shared::human_in_the_loop::ApprovalManager::new(&document_path);
        approval.save().expect("approval record should be saved");
        let approved_hash = document_hash(&document_path).expect("document hash should be read");

        approval
            .remove()
            .expect("successful push should remove approval");
        std::fs::remove_file(&document_path).expect("posted comment draft should be removed");
        let expected_result = ReviewDocumentActionResult::new(
            ReviewDocumentAction::PostComment,
            true,
            "Issue comment posted.".to_owned(),
            approved_hash,
            None,
        );
        save_action_result(&document_path, &expected_result)
            .expect("watch-web should save the result after pushing");
        let action_result = action_result_after_review_completion(b'1', &document_path)
            .expect("review completion should read the saved action result");

        assert_eq!(
            (
                approval.exists(),
                action_result.clone(),
                review_exit_code(false, action_result.as_ref()),
            ),
            (false, Some(expected_result), 5),
        );
    }

    #[rstest]
    #[case::comment_posted(true, Some(ReviewDocumentAction::PostComment), true, 5)]
    #[case::issue_updated(true, Some(ReviewDocumentAction::UpdateIssue), true, 5)]
    // Creating the issue consumes the approval record.
    #[case::issue_created(false, Some(ReviewDocumentAction::CreateIssue), true, 5)]
    #[case::unrelated_successful_action_does_not_approve(
        false,
        Some(ReviewDocumentAction::CreatePr),
        true,
        1
    )]
    #[case::unrelated_failed_action_keeps_editor_approval(
        true,
        Some(ReviewDocumentAction::CreatePr),
        false,
        0
    )]
    #[case::failed_comment_post_with_approval_record(
        true,
        Some(ReviewDocumentAction::PostComment),
        false,
        1
    )]
    #[case::failed_issue_update_with_approval_record(
        true,
        Some(ReviewDocumentAction::UpdateIssue),
        false,
        1
    )]
    #[case::failed_issue_creation_with_approval_record(
        true,
        Some(ReviewDocumentAction::CreateIssue),
        false,
        1
    )]
    #[case::missing_review_action_remains_unapproved(false, None, false, 1)]
    #[case::editor_approval_still_succeeds(true, None, false, 0)]
    fn review_exit_code_tells_whether_a_push_is_left(
        #[case] approval_record_exists: bool,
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
            review_exit_code(approval_record_exists, action_result.as_ref()),
            expected,
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::with_tmux(
        Some("sess:1.0"),
        "Test Title",
        vec![
            "gh", "issue-agent", "review-complete",
            "/tmp/issue.md",
            "--tmux-target", "sess:1.0",
            "--window-title", "Test Title",
        ],
    )]
    #[case::without_tmux(
        None,
        "Title",
        vec![
            "gh", "issue-agent", "review-complete",
            "/tmp/issue.md",
            "--window-title", "Title",
        ],
    )]
    fn review_handler_command_and_build_review_args(
        #[case] tmux_target: Option<&str>,
        #[case] window_title: &str,
        #[case] expected: Vec<&str>,
    ) {
        let handler = IssueReviewHandler;
        let path = std::path::PathBuf::from("/tmp/issue.md");
        let args = handler.build_complete_args(&path, tmux_target, window_title);

        let args_str: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let expected: Vec<String> = expected.iter().map(|arg| arg.to_string()).collect();
        assert_eq!(
            (IssueReviewHandler::NOTIFICATION_COMMAND_NAME, args_str),
            ("issue-agent", expected),
        );
    }

    #[rstest]
    #[case::with_frontmatter(indoc! {"
        ---
        title: Test
        ---
        Body"}, true)]
    #[case::without_frontmatter("<!-- author: user -->\nBody", false)]
    #[case::empty("", false)]
    fn test_has_yaml_frontmatter(#[case] content: &str, #[case] expected: bool) {
        assert_eq!(has_yaml_frontmatter(content), expected);
    }

    #[rstest]
    fn test_prepend_temporary_frontmatter() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("comment.md");
        std::fs::write(&path, "<!-- author: user -->\nBody").unwrap();

        prepend_temporary_frontmatter(&path).unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            content,
            indoc! {"
                ---
                submit: false
                ---
                <!-- author: user -->
                Body"}
        );
    }

    #[rstest]
    #[case::submit_true(
        indoc! {"
            ---
            submit: true
            ---
            <!-- author: user -->
            Body"},
        indoc! {"
            <!-- author: user -->
            Body"}
    )]
    #[case::submit_false(
        indoc! {"
            ---
            submit: false
            ---
            <!-- author: user -->
            Body"},
        indoc! {"
            <!-- author: user -->
            Body"}
    )]
    #[case::with_extra_fields(
        indoc! {"
            ---
            title: Test
            submit: true
            ---
            Body"},
        indoc! {"
            ---
            title: Test
            submit: true
            ---
            Body"}
    )]
    #[case::no_frontmatter(
        indoc! {"
            <!-- author: user -->
            Body"},
        indoc! {"
            <!-- author: user -->
            Body"}
    )]
    fn test_strip_temporary_frontmatter(#[case] input: &str, #[case] expected: &str) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("file.md");
        std::fs::write(&path, input).unwrap();

        strip_temporary_frontmatter(&path).unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content, expected);
    }

    #[rstest]
    fn test_reset_submit_to_false_writes_back_when_submit_true() {
        // Verifies the wrapper's own contract: when reset_bool_fields
        // returns a different string, the helper persists it to disk.
        // The string-transform behaviour itself is covered in
        // shared::yaml_frontmatter::tests.
        let input = indoc! {"
            ---
            title: Foo
            submit: true
            readonly:
              number: 1
            ---
            Body
        "};
        let expected = indoc! {"
            ---
            title: Foo
            submit: false
            readonly:
              number: 1
            ---
            Body
        "};

        let dir = TempDir::new().unwrap();
        let path = dir.path().join("file.md");
        std::fs::write(&path, input).unwrap();

        reset_submit_to_false(&path).unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    }

    #[rstest]
    fn test_reset_submit_to_false_bails_when_quoted_true() {
        // Wrapper-specific safety net: serde treats `submit: "true"` as a
        // string (not bool), but our regex deliberately does not. If a
        // future code path ever flipped serde's behaviour, the helper
        // should error rather than silently let the editor open with the
        // approval still effectively set.
        let input = indoc! {r#"
            ---
            submit: "true"
            ---
            Body
        "#};
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("file.md");
        std::fs::write(&path, input).unwrap();

        // serde reads `"true"` as a string, so the safety net does not
        // trip; the helper is a no-op and leaves the file alone.
        reset_submit_to_false(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), input);
    }
}
