use std::future::Future;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::Deserialize;

use super::*;

pub(super) async fn run_on_blocking_worker<T, F, Fut>(operation: F) -> Result<T>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || runtime.block_on(operation()))
        .await
        .map_err(anyhow::Error::from)?
}

#[derive(Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct CloseRequest {
    keep_worktree: bool,
    stop_and_close: bool,
    close_children: Option<bool>,
    discard: Option<crate::shared::worktree_delete::discard::ConfirmedDiscards>,
}

pub(super) async fn close(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    request: Option<Json<CloseRequest>>,
) -> Result<Json<Success>, ApiError> {
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session_locks = super::super::session_id::lock_current_action_and_delivery(
        &sessions_dir,
        &id,
        &state.session_action_locks,
    )
    .await
    .map_err(|error| {
        if super::super::is_invalid_session_id_error(&error) {
            ApiError::not_found()
        } else {
            ApiError::internal(error)
        }
    })?;
    let id = session_locks.session_id.clone();
    let _delivery_lock = session_locks.delivery_lock;
    let _session_action_guard = session_locks.session_action_guard;
    let session = load_session(state.clone(), id.clone()).await?;
    let request = request.map(|Json(request)| request).unwrap_or_default();
    if target_discard_conflicts_with_kept_worktree(
        request.keep_worktree,
        &id,
        request.discard.as_ref(),
    ) {
        return Err(ApiError::bad_request(
            "keepWorktree cannot be combined with discarding the target worktree",
        ));
    }
    if let Err(error) = state
        .runtime
        .close_session(
            &session,
            request.keep_worktree,
            request.stop_and_close,
            request.close_children,
            request.discard.clone(),
        )
        .await
    {
        let filter_stopped_agent = request.stop_and_close
            && error
                .downcast_ref::<crate::shared::cleanup::WorktreeProcessGuardError>()
                .is_some();
        log_close_failure(&session.session_id, &error);
        let mut api_error = ApiError::close(error);
        if api_error.needs_close_checks() {
            let checks = (state.close_checks_inspector)(CloseChecksRequest {
                session: session.clone(),
                filter_stopped_agent,
                close_children: request.close_children,
                keep_worktree: request.keep_worktree,
            })
            .await;
            api_error.set_close_checks(checks);
        }
        return Err(api_error);
    }
    let session_id = session.session_id.clone();
    run_blocking(move || store::clear_watch_web_until_done_wait_from(&sessions_dir, &session_id))
        .await?;
    Ok(Json(Success::new()))
}

fn log_close_failure(session_id: &str, error: &anyhow::Error) {
    tracing::warn!(
        event = "agent.watch_web.close_failed",
        session = %session_id,
        error = %error,
    );
}

fn target_discard_conflicts_with_kept_worktree(
    keep_worktree: bool,
    session_id: &str,
    discards: Option<&crate::shared::worktree_delete::discard::ConfirmedDiscards>,
) -> bool {
    keep_worktree && discards.is_some_and(|discards| discards.contains_key(session_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[rstest::rstest]
    #[case::discarding_kept_target(true, &["target"], true)]
    #[case::discarding_only_descendant(true, &["child"], false)]
    #[case::discarding_removed_target(false, &["target"], false)]
    fn only_target_discards_conflict_with_keep_worktree(
        #[case] keep_worktree: bool,
        #[case] discard_ids: &[&str],
        #[case] expected: bool,
    ) {
        let discards = crate::shared::worktree_delete::discard::ConfirmedDiscards::from_iter(
            discard_ids.iter().map(|session_id| {
                (
                    session_id.to_string(),
                    crate::shared::worktree_delete::discard::ConfirmedDiscard {
                        path: "/worktrees/example".to_string(),
                        branch: Some("feature/example".to_string()),
                        changes: Vec::new(),
                        commits: Vec::new(),
                    },
                )
            }),
        );

        assert_eq!(
            target_discard_conflicts_with_kept_worktree(keep_worktree, "target", Some(&discards)),
            expected,
        );
    }

    #[test]
    fn close_failures_are_logged_with_the_session_id_and_error() {
        let error = anyhow::anyhow!("synthetic close failure");
        let (_, events) = crate::shared::testing::capture_json_events(tracing::Level::WARN, || {
            log_close_failure("synthetic-session", &error)
        });

        assert_eq!(
            events,
            vec![serde_json::json!({
                "event": "agent.watch_web.close_failed",
                "session": "synthetic-session",
                "error": "synthetic close failure",
            })],
        );
    }

    #[tokio::test]
    async fn operations_run_on_a_blocking_worker() {
        let request_thread = std::thread::current().id();
        let (sender, receiver) = std::sync::mpsc::channel();

        let result = run_on_blocking_worker(move || async move {
            sender
                .send(std::thread::current().id())
                .map_err(anyhow::Error::from)?;
            Ok(())
        })
        .await;
        let ran_on_blocking_worker = receiver
            .try_recv()
            .ok()
            .is_some_and(|worker_thread| worker_thread != request_thread);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                ran_on_blocking_worker
            ),
            (Ok(()), true),
        );
    }
}
