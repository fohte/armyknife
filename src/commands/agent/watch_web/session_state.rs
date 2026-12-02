use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use axum::extract::{Path as RoutePath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, Days, Local, LocalResult, NaiveTime, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::commands::agent::store;
use crate::commands::agent::types::Session;
use crate::commands::agent::watch_web::session_enrichment::SessionEnrichmentCache;
mod blockers;
#[cfg(test)]
use self::blockers::{LinkedTqTask, TqOperation};
use self::blockers::{
    LiveTqBlockerOperations, TqBlockerOperations, is_until_done_target, load_primary_task_id,
    targets_contain_task,
};

#[derive(Clone)]
struct SessionStateStore {
    sessions_dir: Option<PathBuf>,
    clock: SessionClock,
    tq_blockers: std::sync::Arc<dyn TqBlockerOperations>,
    enrichment: Option<SessionEnrichmentCache>,
    until_done_stopper: UntilDoneStopper,
}

type UntilDoneStopper = std::sync::Arc<
    dyn Fn(Session, PathBuf, String) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send>>
        + Send
        + Sync,
>;

impl Default for SessionStateStore {
    fn default() -> Self {
        Self {
            sessions_dir: None,
            clock: SessionClock::System,
            tq_blockers: std::sync::Arc::new(LiveTqBlockerOperations),
            enrichment: None,
            until_done_stopper: std::sync::Arc::new(|session, sessions_dir, event_text| {
                Box::pin(super::actions::later_until_done::send_stop_message(
                    session,
                    sessions_dir,
                    event_text,
                ))
            }),
        }
    }
}

#[derive(Clone)]
enum SessionClock {
    System,
    #[cfg(test)]
    Fixed(DateTime<Utc>),
}

impl SessionClock {
    fn now(&self) -> DateTime<Utc> {
        match self {
            Self::System => Utc::now(),
            #[cfg(test)]
            Self::Fixed(now) => *now,
        }
    }
}

pub(super) fn router(enrichment: SessionEnrichmentCache) -> Router {
    router_with_store(SessionStateStore {
        enrichment: Some(enrichment),
        ..SessionStateStore::default()
    })
}

fn router_with_store(store: SessionStateStore) -> Router {
    Router::new()
        .route("/sessions/later-options", get(later_options))
        .route("/sessions/{id}/later", post(set_later))
        .route("/sessions/{id}/today", post(set_today))
        .with_state(store)
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum LaterPreset {
    BackNow,
    OneHour,
    ThisEvening,
    Tomorrow,
    NextWeek,
    UntilItChanges,
    UntilDone,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaterRequest {
    preset: LaterPreset,
    expected_deadline: Option<DateTime<Utc>>,
    #[serde(default)]
    targets: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TodayRequest {
    is_today: bool,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
struct LaterPresetTime {
    when: String,
    deadline: Option<DateTime<Utc>>,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
struct LaterPresetTimes {
    one_hour: LaterPresetTime,
    this_evening: LaterPresetTime,
    tomorrow: LaterPresetTime,
    next_week: LaterPresetTime,
    until_it_changes: LaterPresetTime,
}

async fn later_options(State(state): State<SessionStateStore>) -> Json<LaterPresetTimes> {
    Json(later_preset_times(state.clock.now()))
}

async fn set_later(
    State(state): State<SessionStateStore>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<LaterRequest>,
) -> Result<StatusCode, LaterError> {
    let _session_action_guard = if matches!(request.preset, LaterPreset::UntilDone) {
        Some(super::actions::lock_session_action(&id).await)
    } else {
        None
    };
    let session = load_session(&state, &id).map_err(LaterError::from)?;
    if matches!(request.preset, LaterPreset::BackNow) {
        clear_later(&state, &id).map_err(LaterError::from)?;
        return Ok(StatusCode::NO_CONTENT);
    }

    if matches!(request.preset, LaterPreset::UntilDone) {
        if session.status == crate::commands::agent::types::SessionStatus::Ended
            || session.sweep_signaled
        {
            return Err(LaterError::new(StatusCode::CONFLICT));
        }
        if request.targets.is_empty() {
            return Err(LaterError::with_message(
                StatusCode::BAD_REQUEST,
                "Until done requires at least one target.",
            ));
        }
        let targets = normalize_until_done_targets(&request.targets)?;
        let primary_task_id = load_primary_task_id(&state, &id).map_err(LaterError::from)?;
        let task = state
            .tq_blockers
            .find_task_for_session(id.clone(), primary_task_id)
            .await
            .map_err(|error| {
                tracing::warn!(%error, session = %id, "failed to find the session's primary tq task");
                LaterError::new(StatusCode::BAD_GATEWAY)
            })?
            .ok_or_else(|| {
                LaterError::with_message(
                    StatusCode::BAD_REQUEST,
                    "Session is not linked to a tq task.",
                )
            })?;
        if targets_contain_task(&targets, &task) {
            return Err(LaterError::with_message(
                StatusCode::BAD_REQUEST,
                "A tq task cannot block itself.",
            ));
        }
        let sessions_dir = match &state.sessions_dir {
            Some(dir) => dir.clone(),
            None => store::sessions_dir()
                .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?,
        };
        let previous_state = store::watch_web_session_states_from(&sessions_dir)
            .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
            .into_iter()
            .find(|saved| saved.session_id == id);
        let newly_added_targets = state
            .tq_blockers
            .add_blockers(task.id.clone(), targets.clone())
            .await
            .map_err(|error| {
                tracing::warn!(%error, session_id = %id, "failed to add until-done blockers");
                LaterError::new(StatusCode::BAD_GATEWAY)
            })?;
        if let Err(status) =
            save_later_after_until_done(&state, &id, &task.id, &targets, session.updated_at)
        {
            rollback_until_done_blockers(&state, &task.id, &newly_added_targets).await;
            return Err(LaterError::from(status));
        }
        let event_text = format!("Later until {}", targets.join(", "));
        let rollback_sessions_dir = sessions_dir.clone();
        if let Err(error) = (state.until_done_stopper)(session, sessions_dir, event_text).await {
            tracing::warn!(%error, session_id = %id, "failed to send the Later until-done stop message");
            if let Err(restore_error) = store::restore_watch_web_later_in(
                &rollback_sessions_dir,
                &id,
                previous_state.as_ref(),
            ) {
                tracing::warn!(%restore_error, session_id = %id, "failed to restore Later state after stop-message delivery failed");
            }
            rollback_until_done_blockers(&state, &task.id, &newly_added_targets).await;
            return Err(LaterError::new(StatusCode::BAD_GATEWAY));
        }
        if let Some(enrichment) = &state.enrichment {
            enrichment.seed_blockers_for_task(&task.id, &targets).await;
        }
        tracing::debug!(task_id = %task.id, "added until-done tq task blockers");
        return Ok(StatusCode::NO_CONTENT);
    }

    let now = state.clock.now();
    let until_activity = matches!(request.preset, LaterPreset::UntilItChanges);
    let later_until = if let Some(preset) = request.preset.timed() {
        let deadline = request
            .expected_deadline
            .ok_or_else(|| LaterError::new(StatusCode::CONFLICT))?;
        if deadline <= now {
            clear_later_preserving_blocker_override(&state, &id).map_err(LaterError::from)?;
            return Ok(StatusCode::NO_CONTENT);
        }
        if deadline > now + maximum_later_window(preset) {
            return Err(LaterError::new(StatusCode::CONFLICT));
        }
        Some(deadline)
    } else {
        None
    };
    save_later(&state, &id, later_until, session.updated_at, until_activity)
        .map_err(LaterError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct LaterApiError {
    error: &'static str,
}

struct LaterError {
    status: StatusCode,
    message: Option<&'static str>,
}

impl LaterError {
    fn new(status: StatusCode) -> Self {
        Self {
            status,
            message: None,
        }
    }

    fn with_message(status: StatusCode, message: &'static str) -> Self {
        Self {
            status,
            message: Some(message),
        }
    }
}

impl From<StatusCode> for LaterError {
    fn from(status: StatusCode) -> Self {
        Self::new(status)
    }
}

impl IntoResponse for LaterError {
    fn into_response(self) -> Response {
        match self.message {
            Some(message) => (self.status, Json(LaterApiError { error: message })).into_response(),
            None => self.status.into_response(),
        }
    }
}

fn normalize_until_done_targets(targets: &[String]) -> Result<Vec<String>, LaterError> {
    targets
        .iter()
        .map(|target| {
            let target = target.trim();
            if is_until_done_target(target) {
                Ok(target.to_string())
            } else {
                Err(LaterError::with_message(
                    StatusCode::BAD_REQUEST,
                    "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL.",
                ))
            }
        })
        .collect()
}

async fn set_today(
    State(state): State<SessionStateStore>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<TodayRequest>,
) -> Result<StatusCode, StatusCode> {
    load_session(&state, &id)?;
    save_today(&state, &id, request.is_today)?;
    Ok(StatusCode::NO_CONTENT)
}

fn load_session(
    state: &SessionStateStore,
    id: &str,
) -> Result<crate::commands::agent::types::Session, StatusCode> {
    let session = match &state.sessions_dir {
        Some(dir) => store::load_session_from(dir, id),
        None => store::load_session(id),
    }
    .map_err(|error| {
        if super::is_invalid_session_id_error(&error) {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })?;
    session
        .filter(|session| session.archived_at.is_none())
        .ok_or(StatusCode::NOT_FOUND)
}

fn save_later(
    state: &SessionStateStore,
    id: &str,
    later_until: Option<DateTime<Utc>>,
    activity_snapshot: DateTime<Utc>,
    until_activity: bool,
) -> Result<(), StatusCode> {
    let updated = if let Some(dir) = &state.sessions_dir {
        store::set_watch_web_later_in(dir, id, later_until, activity_snapshot, until_activity)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        store::set_watch_web_later(id, later_until, activity_snapshot, until_activity)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    updated.then_some(()).ok_or(StatusCode::NOT_FOUND)
}

fn save_later_after_until_done(
    state: &SessionStateStore,
    id: &str,
    task_id: &str,
    targets: &[String],
    activity_snapshot: DateTime<Utc>,
) -> Result<(), StatusCode> {
    let updated = if let Some(dir) = &state.sessions_dir {
        store::set_watch_web_later_after_until_done_in(dir, id, task_id, targets, activity_snapshot)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        store::set_watch_web_later_after_until_done(id, task_id, targets, activity_snapshot)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    updated.then_some(()).ok_or(StatusCode::NOT_FOUND)
}

async fn rollback_until_done_blockers(
    state: &SessionStateStore,
    task_id: &str,
    targets: &[String],
) {
    if targets.is_empty() {
        return;
    }
    if let Err(error) = state
        .tq_blockers
        .remove_blockers(task_id.to_owned(), targets.to_vec())
        .await
    {
        tracing::warn!(%error, task_id, "failed to remove until-done blockers after Later setup failed");
    }
}

fn clear_later(state: &SessionStateStore, id: &str) -> Result<(), StatusCode> {
    let updated = if let Some(dir) = &state.sessions_dir {
        store::clear_watch_web_later_after_back_now_in(dir, id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        store::clear_watch_web_later_after_back_now(id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    updated.then_some(()).ok_or(StatusCode::NOT_FOUND)
}

fn clear_later_preserving_blocker_override(
    state: &SessionStateStore,
    id: &str,
) -> Result<(), StatusCode> {
    let updated = if let Some(dir) = &state.sessions_dir {
        store::clear_watch_web_later_in(dir, id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        store::clear_watch_web_later(id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    updated.then_some(()).ok_or(StatusCode::NOT_FOUND)
}

fn save_today(state: &SessionStateStore, id: &str, is_today: bool) -> Result<(), StatusCode> {
    let updated = if let Some(dir) = &state.sessions_dir {
        store::set_watch_web_today_in(dir, id, is_today)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        store::set_watch_web_today(id, is_today).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    updated.then_some(()).ok_or(StatusCode::NOT_FOUND)
}

fn later_preset_times(now: DateTime<Utc>) -> LaterPresetTimes {
    LaterPresetTimes {
        one_hour: timed_later_preset_time(TimedLaterPreset::OneHour, now),
        this_evening: timed_later_preset_time(TimedLaterPreset::ThisEvening, now),
        tomorrow: timed_later_preset_time(TimedLaterPreset::Tomorrow, now),
        next_week: timed_later_preset_time(TimedLaterPreset::NextWeek, now),
        until_it_changes: LaterPresetTime {
            when: "next activity".to_string(),
            deadline: None,
        },
    }
}

fn timed_later_preset_time(preset: TimedLaterPreset, now: DateTime<Utc>) -> LaterPresetTime {
    let Some(deadline) = later_deadline(preset, now) else {
        return LaterPresetTime {
            when: "Unavailable".to_string(),
            deadline: None,
        };
    };
    let deadline = deadline.with_timezone(&Local);
    let today = now.with_timezone(&Local).date_naive();

    let when = match preset {
        TimedLaterPreset::OneHour => format!("{:02}:{:02}", deadline.hour(), deadline.minute()),
        TimedLaterPreset::ThisEvening if deadline.date_naive() == today => {
            format!("{:02}:{:02}", deadline.hour(), deadline.minute())
        }
        TimedLaterPreset::ThisEvening => format!(
            "{} {:02}:{:02}",
            deadline.format("%a"),
            deadline.hour(),
            deadline.minute()
        ),
        TimedLaterPreset::Tomorrow => format!(
            "{} {}:{:02}",
            deadline.format("%a"),
            deadline.hour(),
            deadline.minute()
        ),
        TimedLaterPreset::NextWeek => format!(
            "{} {}/{}",
            deadline.format("%a"),
            deadline.month(),
            deadline.day()
        ),
    };
    LaterPresetTime {
        when,
        deadline: Some(deadline.with_timezone(&Utc)),
    }
}

#[derive(Clone, Copy)]
enum TimedLaterPreset {
    OneHour,
    ThisEvening,
    Tomorrow,
    NextWeek,
}

impl LaterPreset {
    fn timed(self) -> Option<TimedLaterPreset> {
        match self {
            Self::OneHour => Some(TimedLaterPreset::OneHour),
            Self::ThisEvening => Some(TimedLaterPreset::ThisEvening),
            Self::Tomorrow => Some(TimedLaterPreset::Tomorrow),
            Self::NextWeek => Some(TimedLaterPreset::NextWeek),
            Self::BackNow | Self::UntilItChanges | Self::UntilDone => None,
        }
    }
}

fn later_deadline(preset: TimedLaterPreset, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let local_now = now.with_timezone(&Local);
    let today = local_now.date_naive();
    let evening = NaiveTime::from_hms_opt(19, 0, 0)?;
    let (date, time) = match preset {
        TimedLaterPreset::OneHour => {
            let deadline = now + chrono::Duration::hours(1);
            return deadline.with_second(0)?.with_nanosecond(0);
        }
        TimedLaterPreset::ThisEvening if local_now.time() < evening => (today, evening),
        TimedLaterPreset::ThisEvening => (today + Days::new(1), evening),
        TimedLaterPreset::Tomorrow => (today + Days::new(1), NaiveTime::from_hms_opt(9, 0, 0)?),
        TimedLaterPreset::NextWeek => {
            let days_until_monday = 7 - local_now.weekday().num_days_from_monday();
            (
                today + Days::new(u64::from(days_until_monday)),
                NaiveTime::from_hms_opt(9, 0, 0)?,
            )
        }
    };
    match Local.from_local_datetime(&date.and_time(time)) {
        LocalResult::Single(deadline) => Some(deadline.with_timezone(&Utc)),
        LocalResult::Ambiguous(_, latest) => Some(latest.with_timezone(&Utc)),
        LocalResult::None => None,
    }
}

fn maximum_later_window(preset: TimedLaterPreset) -> chrono::Duration {
    match preset {
        TimedLaterPreset::OneHour => chrono::Duration::hours(1),
        TimedLaterPreset::ThisEvening => chrono::Duration::hours(25),
        TimedLaterPreset::Tomorrow => chrono::Duration::days(2),
        TimedLaterPreset::NextWeek => chrono::Duration::days(8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::store;
    use crate::commands::agent::types::{Engine, Session, SessionStatus};
    use crate::commands::agent::watch_web::EnrichmentUpdates;
    use axum::body::{Body, to_bytes};
    use axum::http::header::{HOST, ORIGIN};
    use axum::http::{Request, StatusCode};
    use axum::middleware::from_fn;
    use chrono::TimeZone;
    use rstest::{fixture, rstest};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;
    use tower::ServiceExt;

    type AddedBlockers = Arc<Mutex<Vec<(String, Vec<String>)>>>;
    type RemovedBlockers = Arc<Mutex<Vec<(String, Vec<String>)>>>;
    type RecordedStops = Arc<Mutex<Vec<(String, String)>>>;

    #[derive(Clone)]
    struct RecordingTqBlockers {
        added: AddedBlockers,
        removed: Option<RemovedBlockers>,
    }

    impl TqBlockerOperations for RecordingTqBlockers {
        fn find_task_for_session(
            &self,
            session_id: String,
            _primary_task_id: Option<String>,
        ) -> TqOperation<Option<LinkedTqTask>> {
            Box::pin(async move {
                Ok((session_id != "session-unlinked").then(|| LinkedTqTask {
                    id: "a625b3dc-0daa-4846-931a-3b531caa6c91".to_string(),
                    number: 41,
                }))
            })
        }

        fn add_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<Vec<String>> {
            let added = Arc::clone(&self.added);
            Box::pin(async move {
                added
                    .lock()
                    .map_err(|_| anyhow::anyhow!("recording tq blocker lock was poisoned"))?
                    .push((task_id, targets.clone()));
                Ok(targets)
            })
        }

        fn remove_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<()> {
            let Some(removed) = &self.removed else {
                return Box::pin(async { Ok(()) });
            };
            let removed = Arc::clone(removed);
            Box::pin(async move {
                removed
                    .lock()
                    .map_err(|_| anyhow::anyhow!("recording tq blocker lock was poisoned"))?
                    .push((task_id, targets));
                Ok(())
            })
        }
    }

    struct FailingTqBlockers;

    impl TqBlockerOperations for FailingTqBlockers {
        fn find_task_for_session(
            &self,
            _session_id: String,
            _primary_task_id: Option<String>,
        ) -> TqOperation<Option<LinkedTqTask>> {
            Box::pin(async {
                Ok(Some(LinkedTqTask {
                    id: "a625b3dc-0daa-4846-931a-3b531caa6c91".to_string(),
                    number: 41,
                }))
            })
        }

        fn add_blockers(
            &self,
            _task_id: String,
            _targets: Vec<String>,
        ) -> TqOperation<Vec<String>> {
            Box::pin(async { Err(anyhow::anyhow!("blocker storage failed")) })
        }

        fn remove_blockers(&self, _task_id: String, _targets: Vec<String>) -> TqOperation<()> {
            Box::pin(async { Ok(()) })
        }
    }

    #[rstest]
    #[case::tq_number_and_issue_url(
        vec![" 42 ".to_string(), "https://github.com/example-team/sample-repo/issues/18".to_string()],
        vec!["42".to_string(), "https://github.com/example-team/sample-repo/issues/18".to_string()],
    )]
    #[case::tq_id_and_pull_request_url(
        vec!["b4a7e946-7e25-48ec-942f-799ee238e623".to_string(), "https://github.com/example-team/sample-repo/pull/23".to_string()],
        vec!["b4a7e946-7e25-48ec-942f-799ee238e623".to_string(), "https://github.com/example-team/sample-repo/pull/23".to_string()],
    )]
    #[tokio::test]
    async fn until_done_route_adds_targets_and_resets_blocker_later_suppression(
        saved_session_dir: TempDir,
        session: Session,
        #[case] targets: Vec<String>,
        #[case] expected_targets: Vec<String>,
    ) {
        let dir = saved_session_dir.path();
        store::clear_watch_web_later_after_back_now_in(dir, &session.session_id).unwrap();
        let added = Arc::new(Mutex::new(Vec::new()));
        let tq_blockers = RecordingTqBlockers {
            added: Arc::clone(&added),
            removed: None,
        };
        let updates = EnrichmentUpdates::new();
        let receiver = updates.subscribe();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(tq_blockers),
            enrichment: Some(SessionEnrichmentCache::new(updates.clone())),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_text| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_text));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });

        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"preset": "until_done", "targets": targets.clone()})
                            .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = String::from_utf8(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();

        assert_eq!(
            (
                status,
                body,
                added.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
                receiver.has_changed().is_ok_and(|changed| changed),
                recorded_stops.lock().unwrap().clone(),
            ),
            (
                StatusCode::NO_CONTENT,
                String::new(),
                vec![(
                    "a625b3dc-0daa-4846-931a-3b531caa6c91".to_string(),
                    expected_targets.clone()
                )],
                vec![store::WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: None,
                    activity_snapshot: Some(session.updated_at),
                    until_activity: false,
                    blocker_later_disabled: false,
                    until_done_task_id: Some("a625b3dc-0daa-4846-931a-3b531caa6c91".to_string()),
                    until_done_targets: Some(expected_targets.clone()),
                    is_today: false,
                    is_compacting: false,
                    primary_task_id: None,
                }],
                true,
                vec![(
                    "test-session".to_string(),
                    format!("Later until {}", expected_targets.join(", ")),
                )],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_does_not_send_a_stop_message_when_blocker_save_fails(
        saved_session_dir: TempDir,
    ) {
        let dir = saved_session_dir.path();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(FailingTqBlockers),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_text| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_text));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (
                response.status(),
                recorded_stops.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
            ),
            (StatusCode::BAD_GATEWAY, Vec::new(), Vec::new()),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_restores_later_state_and_removes_new_blockers_when_stop_delivery_fails(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let dir = saved_session_dir.path();
        let previous_deadline = Utc.timestamp_opt(2_000, 0).unwrap();
        store::set_watch_web_later_in(
            dir,
            &session.session_id,
            Some(previous_deadline),
            session.updated_at,
            true,
        )
        .unwrap();
        store::set_watch_web_today_in(dir, &session.session_id, true).unwrap();
        let previous_state = store::watch_web_session_states_from(dir).unwrap();
        let added: AddedBlockers = Arc::default();
        let removed: RemovedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: Some(Arc::clone(&removed)),
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_text| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_text));
                Box::pin(async { Err(anyhow::anyhow!("stop delivery failed")) })
            }),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (
                response.status(),
                added.lock().unwrap().clone(),
                removed.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
                recorded_stops.lock().unwrap().clone(),
            ),
            (
                StatusCode::BAD_GATEWAY,
                vec![(
                    "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                    vec!["42".to_owned()],
                )],
                vec![(
                    "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                    vec!["42".to_owned()],
                )],
                previous_state,
                vec![("test-session".to_owned(), "Later until 42".to_owned(),)],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_rejects_a_session_without_a_linked_task(
        temp_dir: TempDir,
        mut session: Session,
    ) {
        session.session_id = "session-unlinked".to_string();
        store::save_session_to(temp_dir.path(), &session).unwrap();
        let added = Arc::new(Mutex::new(Vec::new()));
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(temp_dir.path().to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            ..SessionStateStore::default()
        });

        let response = app
            .oneshot(
                Request::post("/sessions/session-unlinked/later")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                added.lock().unwrap().clone(),
            ),
            (
                StatusCode::BAD_REQUEST,
                serde_json::json!({"error": "Session is not linked to a tq task."}),
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_requires_targets(saved_session_dir: TempDir) {
        let added = Arc::new(Mutex::new(Vec::new()));
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"until_done"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                added.lock().unwrap().clone(),
            ),
            (
                StatusCode::BAD_REQUEST,
                serde_json::json!({"error": "Until done requires at least one target."}),
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[case::blank_target(
        "  ",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::zero_task_number(
        "0",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::task_number_exceeds_supported_range(
        "4294967296",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::comma_delimited_targets(
        "42,43",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::non_uuid_task_id(
        "task-sample",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::github_url_with_query(
        "https://github.com/example-team/sample-repo/issues/18?tab=comments",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::github_url_with_noncanonical_host(
        "https://www.github.com/example-team/sample-repo/issues/18",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::github_url_with_leading_zero_number(
        "https://github.com/example-team/sample-repo/issues/018",
        "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL."
    )]
    #[case::own_task_number("41", "A tq task cannot block itself.")]
    #[case::own_task_id(
        "a625b3dc-0daa-4846-931a-3b531caa6c91",
        "A tq task cannot block itself."
    )]
    #[tokio::test]
    async fn until_done_rejects_malformed_and_self_blocking_targets(
        saved_session_dir: TempDir,
        #[case] target: &str,
        #[case] expected_error: &str,
    ) {
        let added = Arc::new(Mutex::new(Vec::new()));
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"preset": "until_done", "targets": [target]})
                            .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                added.lock().unwrap().clone(),
            ),
            (
                StatusCode::BAD_REQUEST,
                serde_json::json!({"error": expected_error}),
                Vec::new(),
            ),
        );
    }

    #[fixture]
    fn temp_dir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    #[fixture]
    fn session() -> Session {
        Session {
            launch_id: None,
            session_id: "test-session".to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/workspace/project"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Running,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            updated_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
        }
    }

    #[fixture]
    fn saved_session_dir(temp_dir: TempDir, session: Session) -> TempDir {
        store::save_session_to(temp_dir.path(), &session).expect("session should save");
        temp_dir
    }

    #[rstest]
    #[tokio::test]
    async fn state_updates_require_origin_and_missing_sessions_return_not_found(temp_dir: TempDir) {
        let app = axum::Router::new()
            .nest(
                "/api",
                router_with_store(SessionStateStore {
                    sessions_dir: Some(temp_dir.path().to_path_buf()),
                    clock: SessionClock::System,
                    ..SessionStateStore::default()
                }),
            )
            .layer(from_fn(super::super::security::validate_request));
        let make_request = |origin: Option<&str>| {
            let mut builder = Request::post("/api/sessions/absent/today")
                .header(HOST, "localhost")
                .header("content-type", "application/json");
            if let Some(origin) = origin {
                builder = builder.header(ORIGIN, origin);
            }
            builder.body(Body::from(r#"{"isToday":true}"#)).unwrap()
        };

        let rejected = app.clone().oneshot(make_request(None)).await.unwrap();
        let missing = app
            .oneshot(make_request(Some("http://localhost")))
            .await
            .unwrap();

        assert_eq!(
            (rejected.status(), missing.status()),
            (StatusCode::FORBIDDEN, StatusCode::NOT_FOUND),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn state_routes_persist_later_and_today_without_changing_the_session(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let before_revision = store::session_store_revision_from(saved_session_dir.path()).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            clock: SessionClock::System,
            ..SessionStateStore::default()
        });

        let later_response = app
            .clone()
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"until_it_changes"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let today_response = app
            .oneshot(
                Request::post("/sessions/test-session/today")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"isToday":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (
                later_response.status(),
                today_response.status(),
                store::watch_web_session_states_from(saved_session_dir.path()).unwrap(),
                store::session_store_revision_from(saved_session_dir.path()).unwrap(),
                store::load_session_from(saved_session_dir.path(), "test-session")
                    .unwrap()
                    .unwrap()
                    .updated_at,
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                vec![store::WatchWebSessionState {
                    session_id: "test-session".to_string(),
                    later_until: None,
                    activity_snapshot: Some(session.updated_at),
                    until_activity: true,
                    blocker_later_disabled: false,
                    until_done_task_id: None,
                    until_done_targets: None,
                    is_today: true,
                    is_compacting: false,
                    primary_task_id: None,
                }],
                before_revision + 2,
                session.updated_at,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn back_now_clears_later_state_and_preserves_today(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let dir = saved_session_dir.path();
        store::set_watch_web_today_in(dir, &session.session_id, true).unwrap();
        store::set_watch_web_later_after_until_done_in(
            dir,
            &session.session_id,
            "task-primary",
            &["https://github.com/example-team/sample-repo/issues/18".to_string()],
            session.updated_at,
        )
        .unwrap();
        store::set_watch_web_later_in(
            dir,
            &session.session_id,
            Some(session.updated_at + chrono::Duration::hours(1)),
            session.updated_at,
            false,
        )
        .unwrap();
        let before_revision = store::session_store_revision_from(dir).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::System,
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"back_now"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (
                response.status(),
                store::watch_web_session_states_from(dir).unwrap(),
                store::session_store_revision_from(dir).unwrap(),
            ),
            (
                StatusCode::NO_CONTENT,
                vec![store::WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: None,
                    activity_snapshot: None,
                    until_activity: false,
                    blocker_later_disabled: true,
                    until_done_task_id: None,
                    until_done_targets: None,
                    is_today: true,
                    is_compacting: false,
                    primary_task_id: None,
                }],
                before_revision + 1,
            ),
        );
    }

    fn local_time_as_utc(
        (year, month, day, hour, minute): (i32, u32, u32, u32, u32),
    ) -> DateTime<Utc> {
        Local
            .with_ymd_and_hms(year, month, day, hour, minute, 0)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn local_time_with_seconds_as_utc(
        (year, month, day, hour, minute, second): (i32, u32, u32, u32, u32, u32),
    ) -> DateTime<Utc> {
        Local
            .with_ymd_and_hms(year, month, day, hour, minute, second)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[derive(Debug)]
    struct LaterOptionsCase {
        now_local: (i32, u32, u32, u32, u32),
        one_hour: &'static str,
        this_evening: &'static str,
        tomorrow: &'static str,
        one_hour_deadline: (i32, u32, u32, u32, u32),
        evening_deadline: (i32, u32, u32, u32, u32),
        tomorrow_deadline: (i32, u32, u32, u32, u32),
    }

    #[rstest]
    #[case::before_evening(LaterOptionsCase {
        now_local: (2030, 3, 4, 15, 0),
        one_hour: "16:00",
        this_evening: "19:00",
        tomorrow: "Tue 9:00",
        one_hour_deadline: (2030, 3, 4, 16, 0),
        evening_deadline: (2030, 3, 4, 19, 0),
        tomorrow_deadline: (2030, 3, 5, 9, 0),
    })]
    #[case::after_evening(LaterOptionsCase {
        now_local: (2030, 3, 4, 20, 0),
        one_hour: "21:00",
        this_evening: "Tue 19:00",
        tomorrow: "Tue 9:00",
        one_hour_deadline: (2030, 3, 4, 21, 0),
        evening_deadline: (2030, 3, 5, 19, 0),
        tomorrow_deadline: (2030, 3, 5, 9, 0),
    })]
    #[tokio::test]
    async fn later_options_show_server_calculated_return_times(
        temp_dir: TempDir,
        #[case] expected: LaterOptionsCase,
    ) {
        let now = local_time_as_utc(expected.now_local);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(temp_dir.path().to_path_buf()),
            clock: SessionClock::Fixed(now),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::get("/sessions/later-options")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let options = serde_json::from_slice::<LaterPresetTimes>(&body).unwrap();

        assert_eq!(
            (status, options),
            (
                StatusCode::OK,
                LaterPresetTimes {
                    one_hour: LaterPresetTime {
                        when: expected.one_hour.to_string(),
                        deadline: Some(local_time_as_utc(expected.one_hour_deadline)),
                    },
                    this_evening: LaterPresetTime {
                        when: expected.this_evening.to_string(),
                        deadline: Some(local_time_as_utc(expected.evening_deadline)),
                    },
                    tomorrow: LaterPresetTime {
                        when: expected.tomorrow.to_string(),
                        deadline: Some(local_time_as_utc(expected.tomorrow_deadline)),
                    },
                    next_week: LaterPresetTime {
                        when: "Mon 3/11".to_string(),
                        deadline: Some(local_time_as_utc((2030, 3, 11, 9, 0))),
                    },
                    until_it_changes: LaterPresetTime {
                        when: "next activity".to_string(),
                        deadline: None,
                    },
                },
            ),
        );
    }

    #[rstest]
    #[case::one_hour("one_hour", (2030, 3, 4, 15, 0), Some((2030, 3, 4, 16, 0)), false)]
    #[case::this_evening("this_evening", (2030, 3, 4, 15, 0), Some((2030, 3, 4, 19, 0)), false)]
    #[case::evening_already_passed("this_evening", (2030, 3, 4, 20, 0), Some((2030, 3, 5, 19, 0)), false)]
    #[case::tomorrow("tomorrow", (2030, 3, 4, 15, 0), Some((2030, 3, 5, 9, 0)), false)]
    #[case::next_week("next_week", (2030, 3, 4, 15, 0), Some((2030, 3, 11, 9, 0)), false)]
    #[case::until_it_changes("until_it_changes", (2030, 3, 4, 15, 0), None, true)]
    #[tokio::test]
    async fn later_presets_store_expected_deadlines_through_the_route(
        saved_session_dir: TempDir,
        session: Session,
        #[case] preset: &str,
        #[case] now_local: (i32, u32, u32, u32, u32),
        #[case] expected_local_deadline: Option<(i32, u32, u32, u32, u32)>,
        #[case] until_activity: bool,
    ) {
        let now = local_time_as_utc(now_local);
        let expected_later_until = expected_local_deadline.map(local_time_as_utc);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            clock: SessionClock::Fixed(now),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "preset": preset,
                            "expectedDeadline": expected_later_until,
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (
                response.status(),
                store::watch_web_session_states_from(saved_session_dir.path()).unwrap()
            ),
            (
                StatusCode::NO_CONTENT,
                vec![store::WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: expected_later_until,
                    activity_snapshot: Some(session.updated_at),
                    until_activity,
                    blocker_later_disabled: false,
                    until_done_task_id: None,
                    until_done_targets: None,
                    is_today: false,
                    is_compacting: false,
                    primary_task_id: None,
                }],
            ),
        );
    }

    #[rstest]
    #[case::one_hour_deadline_survives_minute_rollover(
        "one_hour",
        (2030, 3, 4, 15, 59, 0),
        (2030, 3, 4, 16, 0, 0),
        Some((2030, 3, 4, 16, 59, 0)),
    )]
    #[case::this_evening_deadline_expires_at_19(
        "this_evening",
        (2030, 3, 4, 18, 59, 0),
        (2030, 3, 4, 19, 0, 1),
        None,
    )]
    #[tokio::test]
    async fn later_requests_handle_preset_rollovers(
        saved_session_dir: TempDir,
        session: Session,
        #[case] preset: &str,
        #[case] menu_opened_at: (i32, u32, u32, u32, u32, u32),
        #[case] submitted_at: (i32, u32, u32, u32, u32, u32),
        #[case] expected_stored_deadline: Option<(i32, u32, u32, u32, u32, u32)>,
    ) {
        let menu_options = later_preset_times(local_time_with_seconds_as_utc(menu_opened_at));
        let menu_deadline = match preset {
            "one_hour" => menu_options.one_hour.deadline,
            "this_evening" => menu_options.this_evening.deadline,
            _ => unreachable!(),
        }
        .unwrap();
        let now = local_time_with_seconds_as_utc(submitted_at);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            clock: SessionClock::Fixed(now),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "preset": preset,
                            "expectedDeadline": menu_deadline,
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        let expected_later_until = expected_stored_deadline.map(local_time_with_seconds_as_utc);
        let expected_state = store::WatchWebSessionState {
            session_id: session.session_id,
            later_until: expected_later_until,
            activity_snapshot: expected_later_until.map(|_| session.updated_at),
            until_activity: false,
            blocker_later_disabled: false,
            until_done_task_id: None,
            until_done_targets: None,
            is_today: false,
            is_compacting: false,
            primary_task_id: None,
        };
        assert_eq!(
            (
                response.status(),
                store::watch_web_session_states_from(saved_session_dir.path()).unwrap(),
            ),
            (StatusCode::NO_CONTENT, vec![expected_state]),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn rejects_a_later_deadline_that_is_too_far_in_the_future(saved_session_dir: TempDir) {
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            clock: SessionClock::Fixed(local_time_as_utc((2030, 3, 4, 15, 0))),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "preset": "one_hour",
                            "expectedDeadline": local_time_as_utc((2030, 3, 4, 17, 0)),
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (
                response.status(),
                store::watch_web_session_states_from(saved_session_dir.path()).unwrap(),
            ),
            (StatusCode::CONFLICT, vec![]),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn malformed_session_ids_return_not_found(saved_session_dir: TempDir) {
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            clock: SessionClock::System,
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/a..b/today")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"isToday":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[rstest]
    fn later_updates_preserve_today_state(saved_session_dir: TempDir, session: Session) {
        let dir = saved_session_dir.path();
        store::set_watch_web_today_in(dir, "test-session", true).unwrap();
        store::set_watch_web_later_in(dir, "test-session", None, session.updated_at, true).unwrap();
        assert_eq!(
            store::watch_web_session_states_from(dir).unwrap(),
            vec![store::WatchWebSessionState {
                session_id: "test-session".to_string(),
                later_until: None,
                activity_snapshot: Some(session.updated_at),
                until_activity: true,
                blocker_later_disabled: false,
                until_done_task_id: None,
                until_done_targets: None,
                is_today: true,
                is_compacting: false,
                primary_task_id: None,
            }]
        );
    }
}
