use axum::body::Body;
use axum::http::{Request, StatusCode};
use rstest::rstest;
use serde_json::json;
use tower::ServiceExt;

use super::super::restart_all::{AgentLiveness, PaneBinding, classify_agent_liveness};
use super::{ActionContext, action_context, post, post_empty, response_snapshot, session};
use crate::commands::agent::store;
use crate::commands::agent::types::SessionStatus;

fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

#[rstest]
#[case::running_pane(
    PaneBinding::Matches,
    Some(Ok(vec![17])),
    AgentLiveness::Running
)]
#[case::exited_process(
    PaneBinding::Matches,
    Some(Ok(vec![])),
    AgentLiveness::Exited
)]
#[case::missing_pane(
    PaneBinding::Missing,
    None,
    AgentLiveness::Unknown("recorded tmux pane is unavailable".to_string())
)]
#[case::rebound_pane(
    PaneBinding::Mismatched,
    None,
    AgentLiveness::Unknown("recorded tmux pane belongs to another session".to_string())
)]
#[case::tmux_unavailable(
    PaneBinding::Unknown("tmux probe failed".to_string()),
    None,
    AgentLiveness::Unknown("tmux probe failed".to_string())
)]
#[case::process_snapshot_unavailable(
    PaneBinding::Matches,
    Some(Err("process state could not be read".to_string())),
    AgentLiveness::Unknown("process state could not be read".to_string())
)]
#[case::process_tree_incomplete(
    PaneBinding::Matches,
    Some(Err(
        "tmux pane process tree could not be fully inspected".to_string()
    )),
    AgentLiveness::Unknown("tmux pane process tree could not be fully inspected".to_string())
)]
fn restart_all_liveness_classification(
    #[case] binding: PaneBinding,
    #[case] process_liveness: Option<Result<Vec<u32>, String>>,
    #[case] expected: AgentLiveness,
) {
    assert_eq!(classify_agent_liveness(binding, process_liveness), expected);
}

#[rstest]
#[tokio::test]
async fn restart_all_preview_uses_process_liveness_instead_of_database_status(
    action_context: ActionContext,
) {
    let mut live_paused = session("fixture-live-paused");
    live_paused.status = SessionStatus::Paused;
    let mut exited_paused = session("fixture-exited-paused");
    exited_paused.status = SessionStatus::Paused;
    let exited_waiting = session("fixture-exited-waiting");
    let mut unknown = session("fixture-unknown");
    unknown.status = SessionStatus::Paused;
    let mut live_codex = session("fixture-live-codex");
    live_codex.engine = crate::commands::agent::types::Engine::Codex;
    live_codex.created_at = live_paused.created_at - chrono::Duration::days(1);
    let mut ended = session("fixture-ended");
    ended.status = SessionStatus::Ended;
    let mut archived = session("fixture-archived");
    archived.archived_at = Some(chrono::Utc::now());
    for session in [
        live_paused,
        exited_paused,
        exited_waiting,
        unknown,
        live_codex,
        ended,
        archived,
    ] {
        action_context.save_session(&session);
    }
    *action_context.restart_all_liveness_values.lock().unwrap() =
        std::collections::HashMap::from([
            ("fixture-live-paused".to_string(), AgentLiveness::Running),
            ("fixture-live-codex".to_string(), AgentLiveness::Running),
            ("fixture-exited-paused".to_string(), AgentLiveness::Exited),
            ("fixture-exited-waiting".to_string(), AgentLiveness::Exited),
            (
                "fixture-unknown".to_string(),
                AgentLiveness::Unknown("recorded tmux pane is unavailable".to_string()),
            ),
        ]);

    let response = action_context
        .router()
        .oneshot(get("/restart-all"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "targets": [
                    {"sessionId": "fixture-live-paused", "engine": "claude"},
                    {"sessionId": "fixture-live-codex", "engine": "codex"},
                ],
                "stopped": [{"sessionId": "fixture-exited-paused"}],
                "excluded": [{
                    "sessionId": "fixture-exited-waiting",
                    "reason": "agent process is not running",
                }],
                "unknown": [{
                    "sessionId": "fixture-unknown",
                    "reason": "recorded tmux pane is unavailable",
                }],
            },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_preview_filters_by_engine_before_checking_liveness(
    action_context: ActionContext,
) {
    let mut live_claude = session("fixture-live-claude");
    live_claude.status = SessionStatus::Paused;
    let mut exited_claude = session("fixture-exited-claude");
    exited_claude.status = SessionStatus::Paused;
    let mut live_codex = session("fixture-live-codex");
    live_codex.engine = crate::commands::agent::types::Engine::Codex;
    let mut ended_claude = session("fixture-ended-claude");
    ended_claude.status = SessionStatus::Ended;
    for session in [live_claude, exited_claude, live_codex, ended_claude] {
        action_context.save_session(&session);
    }
    *action_context.restart_all_liveness_values.lock().unwrap() =
        std::collections::HashMap::from([
            ("fixture-live-claude".to_string(), AgentLiveness::Running),
            ("fixture-exited-claude".to_string(), AgentLiveness::Exited),
            ("fixture-live-codex".to_string(), AgentLiveness::Running),
            ("fixture-ended-claude".to_string(), AgentLiveness::Running),
        ]);

    let response = action_context
        .router()
        .oneshot(get("/restart-all?engine=claude"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "targets": [{"sessionId": "fixture-live-claude", "engine": "claude"}],
                "stopped": [{"sessionId": "fixture-exited-claude"}],
                "excluded": [],
                "unknown": [],
            },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_preview_offers_no_stopped_codex_sessions(action_context: ActionContext) {
    let mut exited_codex = session("fixture-exited-codex");
    exited_codex.engine = crate::commands::agent::types::Engine::Codex;
    exited_codex.status = SessionStatus::Paused;
    let mut exited_claude = session("fixture-exited-claude");
    exited_claude.status = SessionStatus::Paused;
    for session in [exited_codex, exited_claude] {
        action_context.save_session(&session);
    }
    *action_context.restart_all_liveness_values.lock().unwrap() =
        std::collections::HashMap::from([
            ("fixture-exited-codex".to_string(), AgentLiveness::Exited),
            ("fixture-exited-claude".to_string(), AgentLiveness::Exited),
        ]);

    let response = action_context
        .router()
        .oneshot(get("/restart-all?engine=codex"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "targets": [],
                "stopped": [],
                "excluded": [{
                    "sessionId": "fixture-exited-codex",
                    "reason": "agent process is not running",
                }],
                "unknown": [],
            },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_preview_rejects_an_unknown_engine(action_context: ActionContext) {
    let response = action_context
        .router()
        .oneshot(get("/restart-all?engine=unknown"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[rstest]
#[tokio::test]
async fn restart_all_excludes_a_session_that_exits_after_preview(action_context: ActionContext) {
    let mut live_paused = session("fixture-live-paused");
    live_paused.status = SessionStatus::Paused;
    action_context.save_session(&live_paused);
    action_context
        .restart_all_liveness_values
        .lock()
        .unwrap()
        .insert(live_paused.session_id.clone(), AgentLiveness::Running);

    let preview = action_context
        .router()
        .oneshot(get("/restart-all"))
        .await
        .unwrap();
    let preview_snapshot = response_snapshot(preview, &action_context).await;
    action_context
        .restart_all_liveness_values
        .lock()
        .unwrap()
        .insert(live_paused.session_id.clone(), AgentLiveness::Exited);

    let restart = action_context
        .router()
        .oneshot(post(
            "/restart-all",
            json!({
                "mode": "immediate",
                "sessionIds": [live_paused.session_id],
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        (
            preview_snapshot,
            response_snapshot(restart, &action_context).await,
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "targets": [{"sessionId": "fixture-live-paused", "engine": "claude"}],
                    "stopped": [],
                    "excluded": [],
                    "unknown": [],
                },
                "calls": [],
            }),
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "results": [{
                        "sessionId": "fixture-live-paused",
                        "outcome": "excluded",
                        "reason": "agent process is not running",
                    }],
                },
                "calls": [],
            }),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_continues_after_a_failure_and_reports_stale_targets(
    action_context: ActionContext,
) {
    let mut live_paused = session("fixture-live-paused");
    live_paused.status = SessionStatus::Paused;
    let failing = session("fixture-failing");
    let mut exited_paused = session("fixture-exited-paused");
    exited_paused.status = SessionStatus::Paused;
    let unknown = session("fixture-unknown");
    let mut ended = session("fixture-ended");
    ended.status = SessionStatus::Ended;
    let mut archived = session("fixture-archived");
    archived.archived_at = Some(chrono::Utc::now());
    for session in [
        live_paused,
        failing,
        exited_paused,
        unknown,
        ended,
        archived,
    ] {
        action_context.save_session(&session);
    }
    *action_context.restart_all_liveness_values.lock().unwrap() =
        std::collections::HashMap::from([
            ("fixture-live-paused".to_string(), AgentLiveness::Running),
            ("fixture-failing".to_string(), AgentLiveness::Running),
            ("fixture-exited-paused".to_string(), AgentLiveness::Exited),
            (
                "fixture-unknown".to_string(),
                AgentLiveness::Unknown("recorded tmux pane is unavailable".to_string()),
            ),
        ]);
    action_context
        .runtime
        .restart_errors_by_session
        .lock()
        .unwrap()
        .insert("fixture-failing".to_string(), "fixture failure".to_string());

    let response = action_context
        .router()
        .oneshot(post(
            "/restart-all",
            json!({
                "mode": "immediate",
                "sessionIds": [
                    "fixture-live-paused",
                    "fixture-failing",
                    "fixture-exited-paused",
                    "fixture-unknown",
                    "fixture-ended",
                    "fixture-archived",
                ],
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "results": [
                    {"sessionId": "fixture-live-paused", "outcome": "restarted"},
                    {
                        "sessionId": "fixture-failing",
                        "outcome": "failed",
                        "reason": "fixture failure",
                    },
                    {
                        "sessionId": "fixture-exited-paused",
                        "outcome": "excluded",
                        "reason": "agent process is not running",
                    },
                    {
                        "sessionId": "fixture-unknown",
                        "outcome": "excluded",
                        "reason": "recorded tmux pane is unavailable",
                    },
                ],
            },
            "calls": [
                {
                    "kind": "restart",
                    "sessionId": "fixture-live-paused",
                    "engine": "claude",
                },
                {
                    "kind": "restart",
                    "sessionId": "fixture-failing",
                    "engine": "claude",
                },
            ],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_when_idle_schedules_the_requested_session(action_context: ActionContext) {
    let pending_session = session("fixture-pending");
    action_context.save_session(&pending_session);
    action_context
        .restart_all_liveness_values
        .lock()
        .unwrap()
        .insert(pending_session.session_id.clone(), AgentLiveness::Running);

    let response = action_context
        .router()
        .oneshot(post(
            "/restart-all",
            json!({
                "mode": "whenIdle",
                "sessionIds": [pending_session.session_id],
            }),
        ))
        .await
        .unwrap();
    let pending =
        store::watch_web_session_states_from(&action_context.temp_dir.path().join("sessions"))
            .unwrap()
            .iter()
            .any(|state| state.session_id == "fixture-pending" && state.restart_when_idle);

    assert_eq!(
        (response_snapshot(response, &action_context).await, pending,),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "results": [{
                        "sessionId": "fixture-pending",
                        "outcome": "scheduled",
                    }],
                },
                "calls": [],
            }),
            true,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_when_idle_reports_an_immediate_restart(action_context: ActionContext) {
    let mut idle_session = session("fixture-idle");
    idle_session.status = SessionStatus::Stopped;
    idle_session.updated_at = chrono::Utc::now() - chrono::Duration::seconds(11);
    action_context.save_session(&idle_session);
    action_context
        .restart_all_liveness_values
        .lock()
        .unwrap()
        .insert(idle_session.session_id.clone(), AgentLiveness::Running);

    let response = action_context
        .router()
        .oneshot(post(
            "/restart-all",
            json!({
                "mode": "whenIdle",
                "sessionIds": [idle_session.session_id],
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "results": [{
                    "sessionId": "fixture-idle",
                    "outcome": "restarted",
                }],
            },
            "calls": [{
                "kind": "restart",
                "sessionId": "fixture-idle",
                "engine": "claude",
            }],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_when_idle_excludes_an_agent_that_exits_before_restart(
    action_context: ActionContext,
) {
    let mut idle_session = session("fixture-idle-exited");
    idle_session.status = SessionStatus::Stopped;
    idle_session.updated_at = chrono::Utc::now() - chrono::Duration::seconds(11);
    action_context.save_session(&idle_session);
    action_context
        .restart_all_liveness_values
        .lock()
        .unwrap()
        .insert(idle_session.session_id.clone(), AgentLiveness::Running);
    *action_context
        .runtime
        .restart_agent_not_running
        .lock()
        .unwrap() = true;

    let response = action_context
        .router()
        .oneshot(post(
            "/restart-all",
            json!({
                "mode": "whenIdle",
                "sessionIds": [idle_session.session_id],
            }),
        ))
        .await
        .unwrap();
    let pending = store::watch_web_restart_when_idle_from(
        &action_context.temp_dir.path().join("sessions"),
        "fixture-idle-exited",
    )
    .unwrap();

    assert_eq!(
        (response_snapshot(response, &action_context).await, pending,),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "results": [{
                        "sessionId": "fixture-idle-exited",
                        "outcome": "excluded",
                        "reason": "agent is not running",
                    }],
                },
                "calls": [{
                    "kind": "restart",
                    "sessionId": "fixture-idle-exited",
                    "engine": "claude",
                }],
            }),
            false,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_cancel_clears_every_pending_reservation(action_context: ActionContext) {
    for session_id in ["fixture-first", "fixture-second"] {
        action_context.save_session(&session(session_id));
        store::set_watch_web_restart_when_idle(
            &action_context.temp_dir.path().join("sessions"),
            session_id,
            true,
        )
        .unwrap();
    }

    let response = action_context
        .router()
        .oneshot(post_empty("/restart-all/cancel"))
        .await
        .unwrap();
    let pending = store::pending_watch_web_restart_when_idle_session_ids_from(
        &action_context.temp_dir.path().join("sessions"),
    )
    .unwrap();

    assert_eq!(
        (response_snapshot(response, &action_context).await, pending,),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "cancelled": ["fixture-first", "fixture-second"],
                    "failed": [],
                },
                "calls": [],
            }),
            Vec::<String>::new(),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_cancel_reports_failed_sessions_and_continues(action_context: ActionContext) {
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    for session_id in ["fixture-first", "fixture-last"] {
        action_context.save_session(&session(session_id));
        store::set_watch_web_restart_when_idle(&sessions_dir, session_id, true).unwrap();
    }
    let connection = store::open_connection(&sessions_dir).unwrap();
    connection
        .execute(
            "INSERT INTO watch_web_session_state (session_id, restart_when_idle)
         VALUES (?1, ?2)",
            rusqlite::params!["fixture-invalid/id", true],
        )
        .unwrap();
    drop(connection);

    let response = action_context
        .router()
        .oneshot(post_empty("/restart-all/cancel"))
        .await
        .unwrap();
    let pending =
        store::pending_watch_web_restart_when_idle_session_ids_from(&sessions_dir).unwrap();

    assert_eq!(
        (response_snapshot(response, &action_context).await, pending,),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "cancelled": ["fixture-first", "fixture-last"],
                    "failed": [{
                        "sessionId": "fixture-invalid/id",
                        "reason": "Invalid session ID: fixture-invalid/id",
                    }],
                },
                "calls": [],
            }),
            vec!["fixture-invalid/id".to_string()],
        ),
    );
}

fn latest_model_updates(context: &ActionContext) -> Vec<(String, String)> {
    let connection = store::open_connection(&context.temp_dir.path().join("sessions")).unwrap();
    let mut statement = connection
        .prepare(
            "SELECT session_id, latest_model_update FROM watch_web_session_state
             WHERE latest_model_update IS NOT NULL ORDER BY session_id",
        )
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn requested(session_ids: &[&str]) -> Vec<(String, String)> {
    session_ids
        .iter()
        .map(|session_id| (session_id.to_string(), "requested".to_string()))
        .collect()
}

#[rstest]
#[tokio::test]
async fn restart_all_with_a_model_update_restarts_only_the_listed_targets(
    action_context: ActionContext,
) {
    let codex = |session_id| {
        let mut session = session(session_id);
        session.engine = crate::commands::agent::types::Engine::Codex;
        session
    };
    let paused = |session_id| {
        let mut session = session(session_id);
        session.status = SessionStatus::Paused;
        session
    };
    for session in [
        session("fixture-live"),
        paused("fixture-exited"),
        codex("fixture-codex"),
        paused("fixture-stopped"),
        session("fixture-resumed-meanwhile"),
        codex("fixture-stopped-codex"),
    ] {
        action_context.save_session(&session);
    }
    *action_context.restart_all_liveness_values.lock().unwrap() =
        std::collections::HashMap::from([
            ("fixture-live".to_string(), AgentLiveness::Running),
            ("fixture-exited".to_string(), AgentLiveness::Exited),
            ("fixture-codex".to_string(), AgentLiveness::Running),
            (
                "fixture-resumed-meanwhile".to_string(),
                AgentLiveness::Running,
            ),
        ]);

    let response = action_context
        .router()
        .oneshot(post(
            "/restart-all",
            json!({
                "mode": "immediate",
                "updateToLatestModel": true,
                "sessionIds": ["fixture-live", "fixture-exited", "fixture-codex"],
                "stoppedSessionIds": [
                    "fixture-stopped",
                    "fixture-resumed-meanwhile",
                    "fixture-stopped-codex",
                    "fixture-missing",
                ],
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        (
            response_snapshot(response, &action_context).await,
            latest_model_updates(&action_context),
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "results": [
                        {"sessionId": "fixture-live", "outcome": "restarted"},
                        {
                            "sessionId": "fixture-exited",
                            "outcome": "excluded",
                            "reason": "agent process is not running",
                        },
                        {"sessionId": "fixture-codex", "outcome": "restarted"},
                        {"sessionId": "fixture-stopped", "outcome": "updatesOnResume"},
                        {"sessionId": "fixture-resumed-meanwhile", "outcome": "updatesOnResume"},
                        {
                            "sessionId": "fixture-missing",
                            "outcome": "failed",
                            "reason": "session not found",
                        },
                    ],
                },
                "calls": [
                    {"kind": "restart", "sessionId": "fixture-live", "engine": "claude"},
                    {"kind": "restart", "sessionId": "fixture-codex", "engine": "codex"},
                ],
            }),
            requested(&[
                "fixture-exited",
                "fixture-live",
                "fixture-resumed-meanwhile",
                "fixture-stopped",
            ]),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_all_without_a_model_update_ignores_stopped_sessions(
    action_context: ActionContext,
) {
    let live = session("fixture-live");
    let mut stopped = session("fixture-stopped");
    stopped.status = SessionStatus::Paused;
    action_context.save_session(&live);
    action_context.save_session(&stopped);
    action_context
        .restart_all_liveness_values
        .lock()
        .unwrap()
        .insert(live.session_id, AgentLiveness::Running);

    let response = action_context
        .router()
        .oneshot(post(
            "/restart-all",
            json!({
                "mode": "immediate",
                "sessionIds": ["fixture-live"],
                "stoppedSessionIds": ["fixture-stopped"],
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        (
            response_snapshot(response, &action_context).await,
            latest_model_updates(&action_context),
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "results": [{"sessionId": "fixture-live", "outcome": "restarted"}],
                },
                "calls": [
                    {"kind": "restart", "sessionId": "fixture-live", "engine": "claude"},
                ],
            }),
            requested(&[]),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancelling_restart_when_idle_drops_only_the_reserved_model_update(
    action_context: ActionContext,
) {
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    for session_id in ["fixture-reserved", "fixture-restarted"] {
        action_context.save_session(&session(session_id));
        store::request_latest_model_update(&sessions_dir, session_id).unwrap();
    }
    store::set_watch_web_restart_when_idle(&sessions_dir, "fixture-reserved", true).unwrap();

    let mut statuses = Vec::new();
    for session_id in ["fixture-reserved", "fixture-restarted"] {
        let uri = format!("/sessions/{session_id}/restart/cancel");
        let response = action_context
            .router()
            .oneshot(post_empty(&uri))
            .await
            .unwrap();
        statuses.push(response.status());
    }

    assert_eq!(
        (statuses, latest_model_updates(&action_context)),
        (vec![StatusCode::OK; 2], requested(&["fixture-restarted"]),),
    );
}
