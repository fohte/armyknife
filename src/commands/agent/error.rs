use std::path::PathBuf;

use thiserror::Error;

#[derive(Error, Debug)]
pub enum CcError {
    #[error("Not in a git repository")]
    NotInGitRepo,

    #[error("Cancelled: no prompt provided")]
    Cancelled,

    #[error("Unknown hook event: {0}")]
    UnknownHookEvent(String),

    #[error("No input from stdin")]
    NoStdinInput,

    #[error("Failed to parse JSON from stdin: {0}")]
    JsonParseError(#[from] serde_json::Error),

    #[error("Failed to get cache directory")]
    CacheDirNotFound,

    #[error("Invalid session ID: {0}")]
    InvalidSessionId(String),

    #[error("Session not found: {0}")]
    SessionNotFound(String),

    #[error("Session not found: {0}")]
    OwnSessionNotFound(String),

    #[error("No tracked parent session is recorded for the current session")]
    NoTrackedParent,

    #[error("Parent session '{0}' is not in the tracked session list")]
    ParentSessionNotTracked(String),

    #[error("Cannot notify your own session '{0}'")]
    SelfNotify(String),

    #[error("Cannot adopt your own session '{0}'")]
    CannotAdoptSelf(String),

    #[error("Cannot adopt ancestor session '{0}' because it would create a cycle")]
    CannotAdoptAncestor(String),

    #[error(
        "Session '{session_id}' already has living parent '{parent_id}'; use --force to adopt it"
    )]
    AdoptRequiresForce {
        session_id: String,
        parent_id: String,
    },

    #[error("Session '{0}' is not a direct child of the calling session")]
    NotDirectChild(String),

    #[error("Session '{0}' has no tmux information (was not started in tmux)")]
    NoTmuxInfo(String),

    #[error(
        "Neither ARMYKNIFE_SESSION_ID, CLAUDE_CODE_SESSION_ID, nor CODEX_SESSION_ID is set (not running inside an armyknife-tracked session)"
    )]
    SelfSessionUnknown,

    #[error("Session '{0}' has ended; refusing to notify (the user ended it intentionally)")]
    SessionEnded(String),

    #[error(
        "Session '{0}' has no messaging socket (its Claude Code process predates peer messaging support); cannot notify"
    )]
    NoMessagingSocket(String),

    #[error(
        "Worktree '{}' is in use by agent session(s): {}. Use a different branch name, or close the session(s) with `a agent close <session-id> --keep-worktree`",
        .path.display(),
        .session_ids.join(", ")
    )]
    WorktreeInUse {
        path: PathBuf,
        session_ids: Vec<String>,
    },

    #[error(
        "Another agent session is starting, or has just started, in worktree '{}'. Use a different branch name, or retry in a minute",
        .0.display()
    )]
    WorktreeLaunchInProgress(PathBuf),
}

pub fn is_caller_target_error(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<CcError>()
        .is_some_and(CcError::is_caller_target_error)
}

impl CcError {
    fn is_caller_target_error(&self) -> bool {
        matches!(self, Self::SessionNotFound(_) | Self::SessionEnded(_))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{CcError, is_caller_target_error};

    #[rstest]
    #[case::session_not_found(CcError::SessionNotFound("fixture".to_owned()), true)]
    #[case::session_ended(CcError::SessionEnded("fixture".to_owned()), true)]
    #[case::own_session_not_found(CcError::OwnSessionNotFound("fixture".to_owned()), false)]
    #[case::missing_tmux_info(CcError::NoTmuxInfo("fixture".to_owned()), false)]
    fn classifies_caller_target_errors(#[case] cause: CcError, #[case] expected: bool) {
        let error = anyhow::Error::new(cause).context("command failed");

        assert_eq!(is_caller_target_error(&error), expected);
    }

    #[test]
    fn leaves_untyped_errors_eligible_for_rollback() {
        let error = anyhow::anyhow!("ordinary command failure");
        let expected = false;

        assert_eq!(is_caller_target_error(&error), expected);
    }
}
