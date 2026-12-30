use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::close_checks::CloseChecks;

#[derive(Debug)]
pub struct ApiError {
    pub(super) status: StatusCode,
    pub(super) message: String,
    code: Option<&'static str>,
    checks: Option<Box<CloseChecks>>,
}

impl ApiError {
    pub(super) fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
            code: None,
            checks: None,
        }
    }

    pub(super) fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: "session not found".to_string(),
            code: None,
            checks: None,
        }
    }

    pub(super) fn not_found_with(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            ..Self::bad_request(message)
        }
    }

    pub(super) fn unavailable(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            ..Self::bad_request(message)
        }
    }

    pub(super) fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            message: message.into(),
            code: None,
            checks: None,
        }
    }

    pub(super) fn operation(error: impl std::fmt::Display) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            message: crate::infra::tmux::error_message(&error),
            code: None,
            checks: None,
        }
    }

    pub(super) fn launch_operation(error: anyhow::Error) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            message: format!("{error:#}"),
            code: None,
            checks: None,
        }
    }

    pub(super) fn internal(error: impl std::fmt::Display) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
            code: None,
            checks: None,
        }
    }

    pub(super) fn needs_close_checks(&self) -> bool {
        self.code.is_some()
    }

    pub(super) fn set_close_checks(&mut self, checks: CloseChecks) {
        if self.needs_close_checks() {
            self.checks = Some(Box::new(checks));
        }
    }

    pub(super) fn close(error: anyhow::Error) -> Self {
        if error
            .downcast_ref::<crate::commands::agent::close::CloseChildrenChoiceRequired>()
            .is_some()
        {
            return Self::bad_request(format!("{error:#}"));
        }

        if error
            .downcast_ref::<crate::commands::agent::SessionLifecyclePersistenceError>()
            .is_some()
        {
            return Self::internal(format_session_lifecycle_error_chain(&error));
        }

        if error
            .downcast_ref::<crate::shared::worktree_delete::discard::DiscardMismatchError>()
            .is_some()
        {
            return Self {
                status: StatusCode::CONFLICT,
                message: format!("{error:#}"),
                code: Some("close_checks_changed"),
                checks: None,
            };
        }

        if let Some(dirty_worktree) =
            error.downcast_ref::<crate::shared::worktree::DirtyWorktreeError>()
        {
            return Self {
                status: StatusCode::CONFLICT,
                message: format!(
                    "Worktree contains uncommitted changes or untracked files: {}; commit or move them before closing",
                    dirty_worktree.worktree_path().display(),
                ),
                code: Some("dirty_worktree"),
                checks: None,
            };
        }

        if let Some(process_guard) =
            error.downcast_ref::<crate::shared::cleanup::WorktreeProcessGuardError>()
        {
            let message = match process_guard {
                crate::shared::cleanup::WorktreeProcessGuardError::ActiveProcesses {
                    worktree_path,
                    process_list,
                    ..
                } => format!(
                    "Worktree '{}' contains running processes: {process_list}. Stop them and retry, or close the session while keeping the worktree.",
                    worktree_path.display(),
                ),
                crate::shared::cleanup::WorktreeProcessGuardError::InspectionUnavailable {
                    worktree_path,
                } => format!(
                    "Could not inspect processes in worktree '{}'. Close the session while keeping the worktree, then retry.",
                    worktree_path.display(),
                ),
            };
            return Self {
                status: StatusCode::CONFLICT,
                message,
                code: Some("worktree_process_guard"),
                checks: None,
            };
        }

        let code = error
            .downcast_ref::<crate::shared::worktree_delete::UnmergedWorktreeError>()
            .map(|_| "unmerged_worktree");
        Self {
            status: StatusCode::CONFLICT,
            message: format!("{error:#}"),
            code,
            checks: None,
        }
    }
}

fn format_session_lifecycle_error_chain(error: &anyhow::Error) -> String {
    let Some(lifecycle_error) =
        error.downcast_ref::<crate::commands::agent::SessionLifecyclePersistenceError>()
    else {
        return format!("{error:#}");
    };

    let mut messages = error
        .chain()
        .take_while(|cause| {
            cause
                .downcast_ref::<crate::commands::agent::SessionLifecyclePersistenceError>()
                .is_none()
        })
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    messages.push(lifecycle_error.to_string());
    messages.join(": ")
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = match (self.code, self.checks) {
            (Some(code), Some(checks)) => json!({
                "error": self.message,
                "code": code,
                "checks": checks,
            }),
            (Some(code), None) => json!({ "error": self.message, "code": code }),
            (None, _) => json!({ "error": self.message }),
        };
        (self.status, Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operation_errors_keep_a_pty_shortage_under_a_context() {
        let error = ApiError::operation(
            anyhow::Error::new(crate::infra::tmux::TmuxError::PtyLimitReached(None))
                .context("Failed to create tmux layout"),
        );

        assert_eq!(
            (error.status, error.message, error.code),
            (
                StatusCode::BAD_GATEWAY,
                "Failed to create tmux layout: the system pty limit has been reached".to_string(),
                None,
            ),
        );
    }

    #[test]
    fn close_missing_children_choice_is_a_bad_request() {
        let error = ApiError::close(anyhow::Error::new(
            crate::commands::agent::close::CloseChildrenChoiceRequired,
        ));

        assert_eq!(
            (error.status, error.message, error.code),
            (
                StatusCode::BAD_REQUEST,
                "Choose whether to close these sessions with `--children close` or leave them running with `--children keep`".to_string(),
                None,
            ),
        );
    }

    #[test]
    fn close_errors_include_the_full_context_chain() {
        let error = anyhow::Error::new(crate::shared::worktree_delete::UnmergedWorktreeError::new(
            "fixture-branch",
            "no pull request",
        ))
        .context("checking the child worktree")
        .context("Failed to close child session `fixture-session`");

        let api_error = ApiError::close(error);

        assert_eq!(
            (api_error.status, api_error.message, api_error.code),
            (
                StatusCode::CONFLICT,
                "Failed to close child session `fixture-session`: checking the child worktree: Branch `fixture-branch` is not merged (no pull request); close the session while keeping its worktree to continue".to_string(),
                Some("unmerged_worktree"),
            ),
        );
    }

    #[test]
    fn close_lifecycle_persistence_errors_are_internal_server_errors() {
        let error = ApiError::close(anyhow::Error::new(
            crate::commands::agent::SessionLifecyclePersistenceError::new(anyhow::anyhow!(
                "database unavailable"
            )),
        ));

        assert_eq!(
            (error.status, error.message, error.code),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "the session closed, but its lifecycle storage cleanup failed; retry Close when storage is available: database unavailable".to_string(),
                None,
            ),
        );
    }

    #[test]
    fn close_lifecycle_persistence_errors_include_outer_context_without_repeating_the_cause() {
        let error = anyhow::Error::new(
            crate::commands::agent::SessionLifecyclePersistenceError::new(anyhow::anyhow!(
                "database unavailable"
            )),
        )
        .context("Failed to close child session `fixture-session`");

        let api_error = ApiError::close(error);

        assert_eq!(
            (api_error.status, api_error.message, api_error.code),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to close child session `fixture-session`: the session closed, but its lifecycle storage cleanup failed; retry Close when storage is available: database unavailable".to_string(),
                None,
            ),
        );
    }

    #[test]
    fn close_dirty_worktree_errors_have_a_code_and_no_unavailable_force_option() {
        let error = ApiError::close(anyhow::Error::new(
            crate::shared::worktree::DirtyWorktreeError::new(std::path::PathBuf::from(
                "/fictional/worktree-dirty",
            )),
        ));

        assert_eq!(
            (error.status, error.message, error.code),
            (
                StatusCode::CONFLICT,
                "Worktree contains uncommitted changes or untracked files: /fictional/worktree-dirty; commit or move them before closing".to_string(),
                Some("dirty_worktree"),
            ),
        );
    }

    #[test]
    fn close_process_guard_errors_offer_a_keep_worktree_retry() {
        let error = ApiError::close(anyhow::Error::new(
            crate::shared::cleanup::WorktreeProcessGuardError::ActiveProcesses {
                worktree_path: std::path::PathBuf::from("/fictional/worktree-busy"),
                process_list: "42 (editor)".to_string(),
                processes: vec![crate::infra::process::ProcessInPath {
                    pid: 42,
                    comm: "editor".to_string(),
                }],
            },
        ));

        assert_eq!(
            (error.status, error.message, error.code),
            (
                StatusCode::CONFLICT,
                "Worktree '/fictional/worktree-busy' contains running processes: 42 (editor). Stop them and retry, or close the session while keeping the worktree.".to_string(),
                Some("worktree_process_guard"),
            ),
        );
    }

    #[test]
    fn close_process_inspection_errors_offer_a_keep_worktree_retry() {
        let error = ApiError::close(anyhow::Error::new(
            crate::shared::cleanup::WorktreeProcessGuardError::InspectionUnavailable {
                worktree_path: std::path::PathBuf::from("/fictional/worktree-uncheckable"),
            },
        ));

        assert_eq!(
            (error.status, error.message, error.code),
            (
                StatusCode::CONFLICT,
                "Could not inspect processes in worktree '/fictional/worktree-uncheckable'. Close the session while keeping the worktree, then retry.".to_string(),
                Some("worktree_process_guard"),
            ),
        );
    }
}
