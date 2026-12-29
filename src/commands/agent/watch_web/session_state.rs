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
pub(super) use blockers::is_canonical_github_blocker_url;
mod until_done;
pub(super) use self::blockers::{
    LinkedTqTask, LiveTqBlockerOperations, TqBlockerOperations, TqOperation, saved_primary_task_id,
};

#[derive(Clone)]
pub(super) struct SessionStateStore {
    sessions_dir: Option<PathBuf>,
    session_action_locks: super::actions::SessionActionLocks,
    clock: SessionClock,
    tq_blockers: std::sync::Arc<dyn TqBlockerOperations>,
    enrichment: Option<SessionEnrichmentCache>,
    until_done_stopper: UntilDoneStopper,
}

#[derive(Clone)]
pub(super) struct SessionState {
    config: SessionStateStore,
    pub(super) read_store: store::WatchWebReadStore,
}

impl std::ops::Deref for SessionState {
    type Target = SessionStateStore;

    fn deref(&self) -> &Self::Target {
        &self.config
    }
}

type UntilDoneStopper = std::sync::Arc<
    dyn Fn(
            Session,
            PathBuf,
            store::WatchWebActionEventData,
        ) -> Pin<Box<dyn Future<Output = Result<(), UntilDoneStopError>> + Send>>
        + Send
        + Sync,
>;

#[derive(Debug, thiserror::Error)]
pub(in crate::commands::agent::watch_web) enum UntilDoneStopError {
    #[error("stop-message delivery failed: {0}")]
    Delivery(#[source] anyhow::Error),
    #[error("Later stop action could not be completed after recording: {0}")]
    Committed(#[source] anyhow::Error),
}

impl Default for SessionStateStore {
    fn default() -> Self {
        Self {
            sessions_dir: None,
            session_action_locks: super::actions::SessionActionLocks::default(),
            clock: SessionClock::System,
            tq_blockers: std::sync::Arc::new(LiveTqBlockerOperations),
            enrichment: None,
            until_done_stopper: std::sync::Arc::new(|session, sessions_dir, event_data| {
                Box::pin(super::actions::later_until_done::send_stop_message(
                    session,
                    sessions_dir,
                    event_data,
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

pub(super) fn router(
    read_store: store::WatchWebReadStore,
    enrichment: SessionEnrichmentCache,
    session_action_locks: super::actions::SessionActionLocks,
) -> Router {
    router_with_read_store(
        SessionStateStore {
            enrichment: Some(enrichment),
            session_action_locks,
            ..SessionStateStore::default()
        },
        read_store,
    )
}

fn router_with_read_store(
    config: SessionStateStore,
    read_store: store::WatchWebReadStore,
) -> Router {
    Router::new()
        .route("/sessions/later-options", get(later_options))
        .route("/sessions/{id}/later", post(set_later))
        .route("/sessions/{id}/today", post(set_today))
        .with_state(SessionState { config, read_store })
}

#[cfg(test)]
fn router_with_store(config: SessionStateStore) -> Router {
    let read_store = store::WatchWebReadStore::open(
        config
            .sessions_dir
            .as_deref()
            .expect("test session state should have a sessions directory"),
    );
    router_with_read_store(config, read_store)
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

async fn later_options(State(state): State<SessionState>) -> Json<LaterPresetTimes> {
    Json(later_preset_times(state.clock.now()))
}

async fn set_later(
    State(state): State<SessionState>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<LaterRequest>,
) -> Result<StatusCode, LaterError> {
    let (id, _locks) = if matches!(request.preset, LaterPreset::BackNow) {
        let sessions_dir = match &state.sessions_dir {
            Some(dir) => dir.clone(),
            None => store::sessions_dir()
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
                .map_err(LaterError::from)?,
        };
        let session_locks = super::session_id::lock_current_action_and_delivery(
            &sessions_dir,
            &id,
            &state.session_action_locks,
        )
        .await
        .map_err(|error| {
            if super::is_invalid_session_id_error(&error) {
                LaterError::new(StatusCode::NOT_FOUND)
            } else {
                LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
            }
        })?;
        let id = session_locks.session_id.clone();
        (
            id,
            Some((
                session_locks.delivery_lock,
                session_locks.session_action_guard,
            )),
        )
    } else if matches!(request.preset, LaterPreset::UntilDone) {
        let sessions_dir = match &state.sessions_dir {
            Some(dir) => dir.clone(),
            None => store::sessions_dir()
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
                .map_err(LaterError::from)?,
        };
        let id = super::session_id::resolve_current(&sessions_dir, &id)
            .await
            .map_err(|error| {
                if super::is_invalid_session_id_error(&error) {
                    LaterError::new(StatusCode::NOT_FOUND)
                } else {
                    LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
                }
            })?;
        (id, None)
    } else {
        (id, None)
    };
    let session = load_session(&state, &id).map_err(LaterError::from)?;
    if matches!(request.preset, LaterPreset::BackNow) {
        clear_later(&state, &id).map_err(LaterError::from)?;
        clear_until_done_needs_action(&state, &id).map_err(LaterError::from)?;
        return Ok(StatusCode::NO_CONTENT);
    }

    if matches!(request.preset, LaterPreset::UntilDone) {
        return until_done::set_later(&state, session, &id, &request.targets).await;
    }

    let now = state.clock.now();
    let until_activity = matches!(request.preset, LaterPreset::UntilItChanges);
    let later_until = if let Some(preset) = request.preset.timed() {
        let deadline = request
            .expected_deadline
            .ok_or_else(|| LaterError::new(StatusCode::CONFLICT))?;
        if deadline <= now {
            clear_later_preserving_blocker_override(&state, &id).map_err(LaterError::from)?;
            clear_until_done_needs_action(&state, &id).map_err(LaterError::from)?;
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
    clear_until_done_needs_action(&state, &id).map_err(LaterError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct LaterApiError {
    error: &'static str,
}

#[derive(Debug)]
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

async fn set_today(
    State(state): State<SessionState>,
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

fn clear_until_done_needs_action(state: &SessionStateStore, id: &str) -> Result<(), StatusCode> {
    let sessions_dir = match &state.sessions_dir {
        Some(dir) => dir.clone(),
        None => store::sessions_dir().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    };
    store::set_watch_web_until_done_needs_action_from(&sessions_dir, id, "", false)
        .map(|_| ())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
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
    mod approval_targets;

    use super::*;
    use crate::commands::agent::store;
    use crate::commands::agent::tq_session_tasks::SessionTask;
    use crate::commands::agent::types::{Engine, Session, SessionStatus};
    use crate::commands::agent::watch_web::EnrichmentUpdates;
    use crate::commands::agent::watch_web::session_state::blockers::BlockerAddition;
    use axum::body::{Body, to_bytes};
    use axum::http::header::{HOST, ORIGIN};
    use axum::http::{Request, StatusCode};
    use axum::middleware::from_fn;
    use chrono::TimeZone;
    use rstest::{fixture, rstest};
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;
    use tower::ServiceExt;

    type AddedBlockers = Arc<Mutex<Vec<(String, Vec<String>)>>>;
    type RemovedBlockers = Arc<Mutex<Vec<(String, Vec<String>)>>>;
    type RecordedStops = Arc<Mutex<Vec<(String, store::WatchWebActionEventData)>>>;
    const FIXTURE_TASK_42_ID: &str = "c9d48a62-5e36-4a3c-bd71-902ef013a4b8";
    const FIXTURE_PRIMARY_TASK_ID: &str = "a625b3dc-0daa-4846-931a-3b531caa6c91";

    fn normalize_permission_request_timestamp(
        request: Option<store::PermissionRequestData>,
    ) -> Option<store::PermissionRequestData> {
        request.map(|mut data| {
            data.requested_at = data.requested_at.map(|_| DateTime::UNIX_EPOCH);
            data
        })
    }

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

        fn add_blockers(
            &self,
            task_id: String,
            targets: Vec<String>,
        ) -> TqOperation<BlockerAddition> {
            let added = Arc::clone(&self.added);
            Box::pin(async move {
                let targets = targets
                    .into_iter()
                    .map(|target| {
                        if target == "42" {
                            "sample-task-prerequisite-id".to_owned()
                        } else {
                            target
                        }
                    })
                    .collect::<Vec<_>>();
                added
                    .lock()
                    .map_err(|_| anyhow::anyhow!("recording tq blocker lock was poisoned"))?
                    .push((task_id, targets.clone()));
                Ok(blocker_addition(targets))
            })
        }

        fn resolve_targets(
            &self,
            _task_id: String,
            targets: Vec<String>,
        ) -> TqOperation<Vec<store::WatchWebWaitTarget>> {
            Box::pin(async move {
                Ok(targets
                    .iter()
                    .map(|target| test_wait_target(target))
                    .collect())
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

    #[fixture]
    fn recording_tq_blockers() -> Arc<RecordingTqBlockers> {
        Arc::new(RecordingTqBlockers {
            added: Arc::default(),
            removed: None,
        })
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
        ) -> TqOperation<BlockerAddition> {
            Box::pin(async { Err(anyhow::anyhow!("blocker storage failed")) })
        }

        fn resolve_targets(
            &self,
            _task_id: String,
            targets: Vec<String>,
        ) -> TqOperation<Vec<store::WatchWebWaitTarget>> {
            Box::pin(async move {
                Ok(targets
                    .iter()
                    .map(|target| test_wait_target(target))
                    .collect())
            })
        }

        fn remove_blockers(&self, _task_id: String, _targets: Vec<String>) -> TqOperation<()> {
            Box::pin(async { Ok(()) })
        }
    }

    struct FailingTargetResolution {
        added: AddedBlockers,
        removed: RemovedBlockers,
    }

    impl TqBlockerOperations for FailingTargetResolution {
        fn find_task_for_session(
            &self,
            _session_id: String,
            _primary_task_id: Option<String>,
        ) -> TqOperation<Option<LinkedTqTask>> {
            Box::pin(async {
                Ok(Some(LinkedTqTask {
                    id: "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                    number: 41,
                }))
            })
        }

        fn add_blockers(
            &self,
            task_id: String,
            targets: Vec<String>,
        ) -> TqOperation<BlockerAddition> {
            let added = Arc::clone(&self.added);
            Box::pin(async move {
                added
                    .lock()
                    .map_err(|_| anyhow::anyhow!("recording tq blocker lock was poisoned"))?
                    .push((task_id, targets.clone()));
                Ok(blocker_addition(targets))
            })
        }

        fn resolve_targets(
            &self,
            _task_id: String,
            _targets: Vec<String>,
        ) -> TqOperation<Vec<store::WatchWebWaitTarget>> {
            Box::pin(async { Err(anyhow::anyhow!("target metadata lookup failed")) })
        }

        fn remove_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<()> {
            let removed = Arc::clone(&self.removed);
            Box::pin(async move {
                removed
                    .lock()
                    .map_err(|_| anyhow::anyhow!("recording tq blocker lock was poisoned"))?
                    .push((task_id, targets));
                Ok(())
            })
        }
    }

    struct SessionStoppedDuringTq {
        sessions_dir: PathBuf,
        updated_at: chrono::DateTime<Utc>,
    }

    impl TqBlockerOperations for SessionStoppedDuringTq {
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
            targets: Vec<String>,
        ) -> TqOperation<BlockerAddition> {
            let sessions_dir = self.sessions_dir.clone();
            let updated_at = self.updated_at;
            Box::pin(async move {
                store::update_session_in(&sessions_dir, "test-session", |session| {
                    session.status = SessionStatus::Stopped;
                    session.updated_at = updated_at;
                    true
                })?;
                Ok(blocker_addition(targets))
            })
        }

        fn resolve_targets(
            &self,
            _task_id: String,
            targets: Vec<String>,
        ) -> TqOperation<Vec<store::WatchWebWaitTarget>> {
            Box::pin(async move {
                Ok(targets
                    .iter()
                    .map(|target| test_wait_target(target))
                    .collect())
            })
        }

        fn remove_blockers(&self, _task_id: String, _targets: Vec<String>) -> TqOperation<()> {
            Box::pin(async { Ok(()) })
        }
    }

    fn blocker_addition(targets: Vec<String>) -> BlockerAddition {
        BlockerAddition {
            newly_added_targets: targets.clone(),
            targets,
        }
    }

    fn test_wait_target(reference: &str) -> store::WatchWebWaitTarget {
        if let Some(path) = reference.strip_prefix("https://github.com/") {
            let is_pull_request = path.split('/').nth(2) == Some("pull");
            return store::WatchWebWaitTarget {
                id: reference.to_owned(),
                kind: if is_pull_request {
                    store::WatchWebWaitTargetKind::GithubPullRequest
                } else {
                    store::WatchWebWaitTargetKind::GithubIssue
                },
                reference: reference.to_owned(),
                title: if is_pull_request {
                    "Fixture pull request".to_owned()
                } else {
                    "Fixture issue".to_owned()
                },
                url: Some(reference.to_owned()),
                state: "waiting".to_owned(),
                condition: is_pull_request.then_some(store::WatchWebTargetCondition::Merged),
            };
        }
        let reference = if reference == "42" {
            "sample-task-prerequisite-id"
        } else {
            reference
        };
        store::WatchWebWaitTarget {
            id: reference.to_owned(),
            kind: store::WatchWebWaitTargetKind::TqTask,
            reference: reference.to_owned(),
            title: "Fixture task".to_owned(),
            url: None,
            state: "waiting".to_owned(),
            condition: None,
        }
    }

    fn save_pending_question(dir: &Path, session: &mut Session, request_id: &str) {
        save_pending_question_for_agent(dir, session, "main", request_id);
    }

    fn save_pending_question_for_agent(
        dir: &Path,
        session: &mut Session,
        agent_key: &str,
        request_id: &str,
    ) {
        session.status = SessionStatus::WaitingInput;
        session
            .pending_permission_agent_ids
            .insert(agent_key.to_owned());
        session
            .pending_permission_request_ids
            .insert(agent_key.to_owned(), request_id.to_owned());
        let lock = store::lock_session_for_update(dir, &session.session_id).unwrap();
        lock.register_permission_request(
            agent_key,
            request_id,
            Some("AskUserQuestion"),
            &serde_json::json!({"questions": [{"question": "Choose a fixture option."}]}),
        )
        .unwrap();
        lock.save(session).unwrap();
    }

    fn record_sent_later_event(
        session: &Session,
        sessions_dir: &Path,
        mut event_data: store::WatchWebActionEventData,
    ) -> store::WatchWebActionEventData {
        let request_ids: Vec<String> = session
            .pending_permission_request_ids
            .iter()
            .filter_map(|(agent_key, request_id)| {
                if !session
                    .pending_permission_agent_ids
                    .contains(agent_key.as_str())
                {
                    return None;
                }
                let request =
                    store::permission_request_data(sessions_dir, &session.session_id, request_id)
                        .unwrap()?;
                (request.tool_name.as_deref() == Some("AskUserQuestion") && request.pending)
                    .then(|| request_id.clone())
            })
            .collect();
        event_data.attempted_question_request_ids = request_ids.clone();
        event_data.sent_question_request_ids = request_ids;
        let message_id = format!("armyknife-action:{}", uuid::Uuid::new_v4());
        store::insert_watch_web_later_until_done_event_from(
            sessions_dir,
            &session.session_id,
            &message_id,
            "Later until Fixture task",
            &event_data,
        )
        .unwrap();
        event_data
    }

    #[rstest]
    #[case::tq_number_and_issue_url(
        vec![" 42 ".to_string(), "https://github.com/example-team/sample-repo/issues/18".to_string()],
        vec!["sample-task-prerequisite-id".to_string(), "https://github.com/example-team/sample-repo/issues/18".to_string()],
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
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            session_action_locks: super::super::actions::SessionActionLocks::default(),
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(tq_blockers),
            enrichment: Some(SessionEnrichmentCache::with_session_tasks(
                updates.clone(),
                Default::default(),
                Default::default(),
                Default::default(),
            )),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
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
                    until_done_registered_at: Some(configured_at),
                    is_today: false,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
                true,
                vec![(
                    "test-session".to_string(),
                    store::WatchWebActionEventData {
                        targets: expected_targets
                            .iter()
                            .map(|target| test_wait_target(target))
                            .collect(),
                        set_at: configured_at,
                        attempted_question_request_ids: Vec::new(),
                        sent_question_request_ids: Vec::new(),
                        recorded_without_delivery: false,
                    },
                )],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_sets_later_for_active_sessions_on_the_same_task(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.created_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &sibling).unwrap();
        let mut other_task = session.clone();
        other_task.session_id = "other-task-session".to_owned();
        other_task.created_at += chrono::Duration::seconds(2);
        store::save_session_to(dir, &other_task).unwrap();
        let mut other_primary = session.clone();
        other_primary.session_id = "other-primary-session".to_owned();
        other_primary.created_at += chrono::Duration::seconds(5);
        store::save_session_to(dir, &other_primary).unwrap();
        let mut ended_sibling = session.clone();
        ended_sibling.session_id = "ended-sibling".to_owned();
        ended_sibling.status = SessionStatus::Ended;
        ended_sibling.created_at += chrono::Duration::seconds(3);
        store::save_session_to(dir, &ended_sibling).unwrap();
        let mut archived_sibling = session.clone();
        archived_sibling.session_id = "archived-sibling".to_owned();
        archived_sibling.archived_at = Some(Utc.timestamp_opt(2_000, 0).unwrap());
        archived_sibling.created_at += chrono::Duration::seconds(4);
        store::save_session_to(dir, &archived_sibling).unwrap();

        let task_link = |task_id: &str| SessionTask {
            task_id: task_id.to_owned(),
            task_number: 41,
            task_title: "Fixture task".to_owned(),
            parent_task_id: None,
            is_closed: false,
        };
        let updates = EnrichmentUpdates::new();
        let enrichment = SessionEnrichmentCache::with_session_tasks(
            updates.clone(),
            [
                (
                    session.session_id.clone(),
                    vec![task_link(FIXTURE_PRIMARY_TASK_ID)],
                ),
                (
                    sibling.session_id.clone(),
                    vec![task_link(FIXTURE_PRIMARY_TASK_ID)],
                ),
                (
                    other_task.session_id.clone(),
                    vec![task_link("other-task-id")],
                ),
                (
                    other_primary.session_id.clone(),
                    vec![
                        task_link("other-task-id"),
                        task_link(FIXTURE_PRIMARY_TASK_ID),
                    ],
                ),
                (
                    ended_sibling.session_id.clone(),
                    vec![task_link(FIXTURE_PRIMARY_TASK_ID)],
                ),
                (
                    archived_sibling.session_id.clone(),
                    vec![task_link(FIXTURE_PRIMARY_TASK_ID)],
                ),
            ]
            .into_iter()
            .collect(),
            Default::default(),
            Default::default(),
        );
        let added = Arc::new(Mutex::new(Vec::new()));
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            enrichment: Some(enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });

        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"preset": "until_done", "targets": ["42"]}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let mut stopped = stops
            .lock()
            .unwrap()
            .iter()
            .map(|(session_id, event_data)| (session_id.clone(), event_data.targets.clone()))
            .collect::<Vec<_>>();
        stopped.sort_by(|left, right| left.0.cmp(&right.0));
        let mut later_ids = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .filter(|saved| saved.until_done_task_id.is_some())
            .map(|saved| saved.session_id)
            .collect::<Vec<_>>();
        later_ids.sort();

        assert_eq!(
            (
                response.status(),
                stopped,
                later_ids,
                added.lock().unwrap().clone(),
            ),
            (
                StatusCode::NO_CONTENT,
                vec![
                    (
                        "sibling-session".to_owned(),
                        vec![test_wait_target("sample-task-prerequisite-id")],
                    ),
                    (
                        "test-session".to_owned(),
                        vec![test_wait_target("sample-task-prerequisite-id")],
                    ),
                ],
                vec!["sibling-session".to_owned(), "test-session".to_owned()],
                vec![(
                    FIXTURE_PRIMARY_TASK_ID.to_owned(),
                    vec!["sample-task-prerequisite-id".to_owned()],
                )],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_stops_siblings_before_returning_a_committed_primary_error(
        saved_session_dir: TempDir,
        session: Session,
        task_linked_enrichment: SessionEnrichmentCache,
        recording_tq_blockers: Arc<RecordingTqBlockers>,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.created_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &sibling).unwrap();
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let dir_for_sender = dir.to_path_buf();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: recording_tq_blockers,
            enrichment: Some(task_linked_enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                let event_data =
                    record_sent_later_event(&stopped_session, &dir_for_sender, event_data);
                let stop_result = if stopped_session.session_id == "test-session" {
                    Err(UntilDoneStopError::Committed(anyhow::anyhow!(
                        "primary stop was recorded before delivery failed"
                    )))
                } else {
                    Ok(())
                };
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id.clone(), event_data));
                Box::pin(async move { stop_result })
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
        let mut later_ids = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .filter(|saved| saved.until_done_task_id.is_some())
            .map(|saved| saved.session_id)
            .collect::<Vec<_>>();
        later_ids.sort();

        assert_eq!(
            (
                response.status(),
                later_ids,
                stops
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(session_id, _)| session_id.clone())
                    .collect::<Vec<_>>(),
            ),
            (
                StatusCode::BAD_GATEWAY,
                vec!["sibling-session".to_owned(), "test-session".to_owned()],
                vec!["test-session".to_owned(), "sibling-session".to_owned()],
            ),
        );
    }

    #[rstest]
    #[case::sibling_with_a_delivered_stop(
        false,
        &["test-session", "sibling-session"],
        &["sibling-session", "test-session"]
    )]
    #[case::primary_with_an_already_stopped_question(true, &["test-session"], &["test-session"])]
    #[tokio::test]
    async fn until_done_registration_without_a_new_stop_updates_the_registration_time(
        saved_session_dir: TempDir,
        mut session: Session,
        task_linked_enrichment: SessionEnrichmentCache,
        recording_tq_blockers: Arc<RecordingTqBlockers>,
        #[case] with_question: bool,
        #[case] stopped_ids: &[&str],
        #[case] waiting_ids: &[&str],
    ) {
        let dir = saved_session_dir.path();
        if with_question {
            save_pending_question(dir, &mut session, "question-request-first");
        }
        session.status = SessionStatus::Stopped;
        store::save_session_to(dir, &session).unwrap();
        if !with_question {
            let mut sibling = session.clone();
            sibling.session_id = "sibling-session".to_owned();
            sibling.created_at += chrono::Duration::seconds(1);
            store::save_session_to(dir, &sibling).unwrap();
        }
        let stops: RecordedStops = Arc::default();
        let app_at = |registered_at| {
            let stops = Arc::clone(&stops);
            let dir_for_sender = dir.to_path_buf();
            router_with_store(SessionStateStore {
                sessions_dir: Some(dir.to_path_buf()),
                clock: SessionClock::Fixed(registered_at),
                tq_blockers: recording_tq_blockers.clone(),
                enrichment: Some(task_linked_enrichment.clone()),
                until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                    let event_data = record_sent_later_event(&session, &dir_for_sender, event_data);
                    stops.lock().unwrap().push((session.session_id, event_data));
                    Box::pin(async { Ok(()) })
                }),
                ..SessionStateStore::default()
            })
        };
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({"preset": "until_done", "targets": [FIXTURE_TASK_42_ID]})
                        .to_string(),
                ))
                .unwrap()
        };
        let first_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let second_at = first_at + chrono::Duration::hours(1);

        let first_response = app_at(first_at).oneshot(request()).await.unwrap();
        let second_response = app_at(second_at).oneshot(request()).await.unwrap();
        let mut registrations = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .map(|saved| (saved.session_id, saved.until_done_registered_at))
            .collect::<Vec<_>>();
        registrations.sort();

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                stops
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(session_id, _)| session_id.clone())
                    .collect::<Vec<_>>(),
                registrations,
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                stopped_ids
                    .iter()
                    .map(|id| (*id).to_owned())
                    .collect::<Vec<_>>(),
                waiting_ids
                    .iter()
                    .map(|id| ((*id).to_owned(), Some(second_at)))
                    .collect::<Vec<_>>(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_resends_stop_after_wait_state_is_cleared(
        saved_session_dir: TempDir,
        task_linked_enrichment: SessionEnrichmentCache,
        recording_tq_blockers: Arc<RecordingTqBlockers>,
    ) {
        let dir = saved_session_dir.path();
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: recording_tq_blockers,
            enrichment: Some(task_linked_enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        store::clear_watch_web_until_done_wait_from(dir, "test-session").unwrap();
        let mut resumed_session = store::load_session_from(dir, "test-session")
            .unwrap()
            .unwrap();
        resumed_session.status = SessionStatus::Running;
        resumed_session.updated_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &resumed_session).unwrap();
        let second_response = app.oneshot(request()).await.unwrap();

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                stops
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(session_id, _)| session_id.clone())
                    .collect::<Vec<_>>(),
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                vec!["test-session".to_owned(), "test-session".to_owned()],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_resends_stop_when_running_sessions_reselect_same_targets(
        saved_session_dir: TempDir,
        session: Session,
        task_linked_enrichment: SessionEnrichmentCache,
        recording_tq_blockers: Arc<RecordingTqBlockers>,
    ) {
        let dir = saved_session_dir.path();
        let mut primary = store::load_session_from(dir, &session.session_id)
            .unwrap()
            .unwrap();
        primary.status = SessionStatus::Stopped;
        store::save_session_to(dir, &primary).unwrap();

        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.status = SessionStatus::Stopped;
        sibling.created_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &sibling).unwrap();

        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let dir_for_sender = dir.to_path_buf();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: recording_tq_blockers,
            enrichment: Some(task_linked_enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                let event_data =
                    record_sent_later_event(&stopped_session, &dir_for_sender, event_data);
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        for session_id in ["test-session", "sibling-session"] {
            let mut running_session = store::load_session_from(dir, session_id).unwrap().unwrap();
            running_session.status = SessionStatus::Running;
            running_session.updated_at += chrono::Duration::seconds(1);
            store::save_session_to(dir, &running_session).unwrap();
        }
        let second_response = app.oneshot(request()).await.unwrap();
        let stopped = stops
            .lock()
            .unwrap()
            .iter()
            .map(|(session_id, event_data)| (session_id.clone(), event_data.targets.clone()))
            .collect::<Vec<_>>();
        let expected_targets = vec![test_wait_target("sample-task-prerequisite-id")];

        assert_eq!(
            (first_response.status(), second_response.status(), stopped),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                vec![
                    ("test-session".to_owned(), expected_targets.clone()),
                    ("sibling-session".to_owned(), expected_targets.clone()),
                    ("test-session".to_owned(), expected_targets.clone()),
                    ("sibling-session".to_owned(), expected_targets),
                ],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_retries_sibling_stop_and_resends_for_active_sessions(
        saved_session_dir: TempDir,
        session: Session,
        task_linked_enrichment: SessionEnrichmentCache,
        recording_tq_blockers: Arc<RecordingTqBlockers>,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.created_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &sibling).unwrap();
        let stop_calls = Arc::new(Mutex::new(Vec::new()));
        let stop_calls_for_sender = Arc::clone(&stop_calls);
        let sibling_attempts = Arc::new(Mutex::new(0));
        let sibling_attempts_for_sender = Arc::clone(&sibling_attempts);
        let dir_for_sender = dir.to_path_buf();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: recording_tq_blockers,
            enrichment: Some(task_linked_enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                let session_id = stopped_session.session_id.clone();
                stop_calls_for_sender
                    .lock()
                    .unwrap()
                    .push(session_id.clone());
                if session_id == "sibling-session" {
                    let mut attempts = sibling_attempts_for_sender.lock().unwrap();
                    *attempts += 1;
                    if *attempts == 1 {
                        return Box::pin(async {
                            Err(UntilDoneStopError::Delivery(anyhow::anyhow!(
                                "sibling stop delivery failed"
                            )))
                        });
                    }
                }
                record_sent_later_event(&stopped_session, &dir_for_sender, event_data);
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        let mut first_later_ids = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .filter(|saved| saved.until_done_task_id.is_some())
            .map(|saved| saved.session_id)
            .collect::<Vec<_>>();
        first_later_ids.sort();
        let second_response = app.oneshot(request()).await.unwrap();
        let mut later_ids = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .filter(|saved| saved.until_done_task_id.is_some())
            .map(|saved| saved.session_id)
            .collect::<Vec<_>>();
        later_ids.sort();
        let message_counts = ["test-session", "sibling-session"]
            .into_iter()
            .map(|session_id| {
                store::watch_web_queued_prompts_from(dir, session_id)
                    .unwrap()
                    .into_iter()
                    .filter(|prompt| {
                        prompt.action_event_kind
                            == Some(store::WatchWebActionEventKind::LaterUntilDone)
                    })
                    .count()
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (
                first_response.status(),
                first_later_ids,
                second_response.status(),
                later_ids,
                stop_calls.lock().unwrap().clone(),
                message_counts,
            ),
            (
                StatusCode::NO_CONTENT,
                vec!["test-session".to_owned()],
                StatusCode::NO_CONTENT,
                vec!["sibling-session".to_owned(), "test-session".to_owned()],
                vec![
                    "test-session".to_owned(),
                    "sibling-session".to_owned(),
                    "test-session".to_owned(),
                    "sibling-session".to_owned(),
                ],
                vec![2, 1],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_rejects_an_unstoppable_sibling_without_changing_state(
        saved_session_dir: TempDir,
        session: Session,
        task_linked_enrichment: SessionEnrichmentCache,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.created_at += chrono::Duration::seconds(1);
        save_pending_question(dir, &mut sibling, "sibling-question");
        store::resolve_permission_request_with_answers(
            dir,
            &sibling.session_id,
            "main",
            "sibling-question",
            &store::PermissionRequestDecision::Allow,
            None,
        )
        .unwrap();
        store::save_session_to(dir, &sibling).unwrap();
        let added: AddedBlockers = Arc::default();
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let previous_states = store::watch_web_session_states_from(dir).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            enrichment: Some(task_linked_enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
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
                added.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
                stops.lock().unwrap().clone(),
            ),
            (
                StatusCode::CONFLICT,
                Vec::new(),
                previous_states,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_ignores_failed_task_metadata_for_an_unrelated_session(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.created_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &sibling).unwrap();
        let mut other_task = session.clone();
        other_task.session_id = "other-task-session".to_owned();
        other_task.created_at += chrono::Duration::seconds(2);
        store::save_session_to(dir, &other_task).unwrap();
        let task_link = |task_id: &str| SessionTask {
            task_id: task_id.to_owned(),
            task_number: 41,
            task_title: "Fixture task".to_owned(),
            parent_task_id: None,
            is_closed: false,
        };
        let updates = EnrichmentUpdates::new();
        let enrichment = SessionEnrichmentCache::with_session_tasks(
            updates,
            [
                (
                    session.session_id.clone(),
                    vec![task_link(FIXTURE_PRIMARY_TASK_ID)],
                ),
                (
                    sibling.session_id.clone(),
                    vec![task_link(FIXTURE_PRIMARY_TASK_ID)],
                ),
                (
                    other_task.session_id.clone(),
                    vec![task_link("other-task-id")],
                ),
            ]
            .into_iter()
            .collect(),
            HashSet::from(["other-task-id".to_owned()]),
            Default::default(),
        );
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let added: AddedBlockers = Arc::default();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            enrichment: Some(enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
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
        let mut stopped_ids = stops
            .lock()
            .unwrap()
            .iter()
            .map(|(session_id, _)| session_id.clone())
            .collect::<Vec<_>>();
        stopped_ids.sort();
        let mut later_ids = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .filter(|saved| saved.until_done_task_id.is_some())
            .map(|saved| saved.session_id)
            .collect::<Vec<_>>();
        later_ids.sort();

        assert_eq!(
            (
                response.status(),
                stopped_ids,
                later_ids,
                added.lock().unwrap().clone(),
            ),
            (
                StatusCode::NO_CONTENT,
                vec!["sibling-session".to_owned(), "test-session".to_owned()],
                vec!["sibling-session".to_owned(), "test-session".to_owned()],
                vec![(
                    FIXTURE_PRIMARY_TASK_ID.to_owned(),
                    vec!["sample-task-prerequisite-id".to_owned()],
                )],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_rejects_failed_task_metadata_for_a_linked_sibling_without_changes(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.created_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &sibling).unwrap();
        let task_link = SessionTask {
            task_id: FIXTURE_PRIMARY_TASK_ID.to_owned(),
            task_number: 41,
            task_title: "Fixture task".to_owned(),
            parent_task_id: None,
            is_closed: false,
        };
        let enrichment = SessionEnrichmentCache::with_session_tasks(
            EnrichmentUpdates::new(),
            [
                (session.session_id.clone(), vec![task_link.clone()]),
                (sibling.session_id.clone(), vec![task_link]),
            ]
            .into_iter()
            .collect(),
            HashSet::from([FIXTURE_PRIMARY_TASK_ID.to_owned()]),
            Default::default(),
        );
        let added: AddedBlockers = Arc::default();
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let previous_states = store::watch_web_session_states_from(dir).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            enrichment: Some(enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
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
                added.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
                stops.lock().unwrap().clone(),
            ),
            (
                StatusCode::BAD_GATEWAY,
                Vec::new(),
                previous_states,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_rejects_failed_session_links_without_changing_state(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        sibling.created_at += chrono::Duration::seconds(1);
        store::save_session_to(dir, &sibling).unwrap();
        let task_link = SessionTask {
            task_id: FIXTURE_PRIMARY_TASK_ID.to_owned(),
            task_number: 41,
            task_title: "Fixture task".to_owned(),
            parent_task_id: None,
            is_closed: false,
        };
        let enrichment = SessionEnrichmentCache::with_session_tasks(
            EnrichmentUpdates::new(),
            [
                (session.session_id.clone(), vec![task_link.clone()]),
                (sibling.session_id.clone(), vec![task_link]),
            ]
            .into_iter()
            .collect(),
            Default::default(),
            HashSet::from(["sibling-session".to_owned()]),
        );
        let added: AddedBlockers = Arc::default();
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let previous_states = store::watch_web_session_states_from(dir).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            enrichment: Some(enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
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
                added.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
                stops.lock().unwrap().clone(),
            ),
            (
                StatusCode::BAD_GATEWAY,
                Vec::new(),
                previous_states,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_resends_stop_for_a_waiting_input_sibling_with_a_pending_question(
        saved_session_dir: TempDir,
        session: Session,
        task_linked_enrichment: SessionEnrichmentCache,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        save_pending_question(dir, &mut sibling, "sibling-question");
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        record_sent_later_event(
            &sibling,
            dir,
            store::WatchWebActionEventData {
                targets: vec![test_wait_target("sample-task-prerequisite-id")],
                set_at: configured_at,
                attempted_question_request_ids: Vec::new(),
                sent_question_request_ids: Vec::new(),
                recorded_without_delivery: false,
            },
        );
        let added = Arc::new(Mutex::new(Vec::new()));
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let dir_for_sender = dir.to_path_buf();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            enrichment: Some(task_linked_enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                let event_data =
                    record_sent_later_event(&stopped_session, &dir_for_sender, event_data);
                if stopped_session.session_id == "sibling-session" {
                    store::resolve_permission_request_with_answers(
                        &dir_for_sender,
                        &stopped_session.session_id,
                        "main",
                        "sibling-question",
                        &store::PermissionRequestDecision::Deny {
                            message: "The user asked the session to wait in Later.".to_owned(),
                            interrupt: false,
                        },
                        None,
                    )
                    .unwrap();
                }
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });

        let response = app
            .oneshot(
                Request::post("/sessions/test-session/later")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"preset": "until_done", "targets": ["42"]}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let stopped_ids = stops
            .lock()
            .unwrap()
            .iter()
            .map(|(session_id, _)| session_id.clone())
            .collect::<Vec<_>>();
        let mut later_ids = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .filter(|saved| saved.until_done_task_id.is_some())
            .map(|saved| saved.session_id)
            .collect::<Vec<_>>();
        later_ids.sort();

        assert_eq!(
            (
                response.status(),
                stopped_ids,
                normalize_permission_request_timestamp(
                    store::permission_request_data(dir, "sibling-session", "sibling-question",)
                        .unwrap()
                ),
                store::watch_web_later_until_done_events_from(dir, "sibling-session")
                    .unwrap()
                    .len(),
                later_ids,
            ),
            (
                StatusCode::NO_CONTENT,
                vec!["test-session".to_owned(), "sibling-session".to_owned()],
                Some(store::PermissionRequestData {
                    tool_name: Some("AskUserQuestion".to_owned()),
                    tool_input: serde_json::json!({
                        "questions": [{"question": "Choose a fixture option."}],
                    }),
                    pending: false,
                    requested_at: Some(DateTime::UNIX_EPOCH),
                }),
                2,
                vec!["sibling-session".to_owned(), "test-session".to_owned()],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_retry_resends_running_sibling_after_committed_stop(
        saved_session_dir: TempDir,
        session: Session,
        task_linked_enrichment: SessionEnrichmentCache,
        recording_tq_blockers: Arc<RecordingTqBlockers>,
    ) {
        let dir = saved_session_dir.path();
        let mut sibling = session.clone();
        sibling.session_id = "sibling-session".to_owned();
        save_pending_question(dir, &mut sibling, "sibling-question");
        let stop_calls = Arc::new(Mutex::new(Vec::new()));
        let stop_calls_for_sender = Arc::clone(&stop_calls);
        let sibling_attempts = Arc::new(Mutex::new(0));
        let sibling_attempts_for_sender = Arc::clone(&sibling_attempts);
        let dir_for_sender = dir.to_path_buf();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: recording_tq_blockers,
            enrichment: Some(task_linked_enrichment),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                let session_id = stopped_session.session_id.clone();
                stop_calls_for_sender
                    .lock()
                    .unwrap()
                    .push(session_id.clone());
                let attempt = if session_id == "sibling-session" {
                    let mut attempts = sibling_attempts_for_sender.lock().unwrap();
                    *attempts += 1;
                    *attempts
                } else {
                    0
                };
                record_sent_later_event(&stopped_session, &dir_for_sender, event_data);
                if session_id == "sibling-session" {
                    if attempt == 1 {
                        return Box::pin(async {
                            Err(UntilDoneStopError::Committed(anyhow::anyhow!(
                                "question resolution failed after stop delivery"
                            )))
                        });
                    }
                    store::resolve_permission_request_with_answers(
                        &dir_for_sender,
                        &stopped_session.session_id,
                        "main",
                        "sibling-question",
                        &store::PermissionRequestDecision::Deny {
                            message: "The user asked the session to wait in Later.".to_owned(),
                            interrupt: false,
                        },
                        None,
                    )
                    .unwrap();
                }
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        let second_response = app.oneshot(request()).await.unwrap();
        let mut later_ids = store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .filter(|saved| saved.until_done_task_id.is_some())
            .map(|saved| saved.session_id)
            .collect::<Vec<_>>();
        later_ids.sort();

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                stop_calls.lock().unwrap().clone(),
                normalize_permission_request_timestamp(
                    store::permission_request_data(dir, "sibling-session", "sibling-question",)
                        .unwrap()
                ),
                store::watch_web_later_until_done_events_from(dir, "sibling-session")
                    .unwrap()
                    .len(),
                later_ids,
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                vec![
                    "test-session".to_owned(),
                    "sibling-session".to_owned(),
                    "test-session".to_owned(),
                    "sibling-session".to_owned(),
                ],
                Some(store::PermissionRequestData {
                    tool_name: Some("AskUserQuestion".to_owned()),
                    tool_input: serde_json::json!({
                        "questions": [{"question": "Choose a fixture option."}],
                    }),
                    pending: false,
                    requested_at: Some(DateTime::UNIX_EPOCH),
                }),
                2,
                vec!["sibling-session".to_owned(), "test-session".to_owned()],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn the_same_question_request_is_not_stopped_twice_for_a_stopped_session(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let dir = saved_session_dir.path();
        save_pending_question(dir, &mut session, "question-request-first");
        let added: AddedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let resolved_questions = Arc::new(Mutex::new(Vec::new()));
        let resolved_questions_for_sender = Arc::clone(&resolved_questions);
        let dir_for_sender = dir.to_path_buf();
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                let event_data = record_sent_later_event(&session, &dir_for_sender, event_data);
                store::resolve_permission_request_with_answers(
                    &dir_for_sender,
                    &session.session_id,
                    "main",
                    "question-request-first",
                    &store::PermissionRequestDecision::Deny {
                        message: "The user asked the session to wait in Later.".to_owned(),
                        interrupt: false,
                    },
                    None,
                )
                .unwrap();
                let mut waiter = store::PermissionRequestWaiter::open(&dir_for_sender).unwrap();
                resolved_questions_for_sender.lock().unwrap().push(
                    waiter
                        .poll(&session.session_id, "main", "question-request-first")
                        .unwrap(),
                );
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = |target: &str| {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({ "preset": "until_done", "targets": [target] }).to_string(),
                ))
                .unwrap()
        };

        let first_response = app
            .clone()
            .oneshot(request(FIXTURE_TASK_42_ID))
            .await
            .unwrap();
        let mut stopped_session = store::load_session_from(dir, "test-session")
            .unwrap()
            .unwrap();
        stopped_session.status = SessionStatus::Stopped;
        // Registering again saves this time, which the first stop moved to now.
        stopped_session.updated_at = session.updated_at;
        store::save_session_to(dir, &stopped_session).unwrap();
        let second_response = app.oneshot(request(FIXTURE_TASK_42_ID)).await.unwrap();

        let mut prompts = store::watch_web_queued_prompts_from(dir, "test-session").unwrap();
        for prompt in &mut prompts {
            prompt.message_id = Some("<message-id>".to_owned());
        }

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                added.lock().unwrap().clone(),
                recorded_stops.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
                prompts,
                store::permission_request_data(dir, "test-session", "question-request-first")
                    .unwrap(),
                resolved_questions.lock().unwrap().clone(),
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                vec![
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec![FIXTURE_TASK_42_ID.to_owned()],
                    );
                    2
                ],
                vec![(
                    "test-session".to_owned(),
                    store::WatchWebActionEventData {
                        targets: vec![test_wait_target(FIXTURE_TASK_42_ID)],
                        set_at: configured_at,
                        attempted_question_request_ids: vec!["question-request-first".to_owned()],
                        sent_question_request_ids: vec!["question-request-first".to_owned()],
                        recorded_without_delivery: false,
                    },
                )],
                vec![store::WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: None,
                    activity_snapshot: Some(session.updated_at),
                    until_activity: false,
                    blocker_later_disabled: false,
                    until_done_task_id: Some("a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned()),
                    until_done_targets: Some(vec![FIXTURE_TASK_42_ID.to_owned()]),
                    until_done_registered_at: Some(configured_at),
                    is_today: false,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
                vec![store::WatchWebQueuedPrompt {
                    id: 1,
                    message_id: Some("<message-id>".to_owned()),
                    content: "Later until Fixture task".to_owned(),
                    action_event_kind: Some(store::WatchWebActionEventKind::LaterUntilDone),
                    action_event_data: Some(store::WatchWebPromptEventData::LaterUntilDone(
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target(FIXTURE_TASK_42_ID)],
                            set_at: configured_at,
                            attempted_question_request_ids: vec![
                                "question-request-first".to_owned()
                            ],
                            sent_question_request_ids: vec!["question-request-first".to_owned()],
                            recorded_without_delivery: false,
                        }
                    )),
                    attachments: Vec::new(),
                    resolved: false,
                    receiver_pid: None,
                    sent_at: configured_at,
                    hold: None,
                }],
                None,
                vec![store::PermissionRequestWait::Decision {
                    tool_name: Some("AskUserQuestion".to_string()),
                    decision: store::PermissionRequestDecision::Deny {
                        message: "The user asked the session to wait in Later.".to_owned(),
                        interrupt: false,
                    },
                    tool_input: serde_json::json!({
                        "questions": [{"question": "Choose a fixture option."}]
                    }),
                    answers: None,
                }],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn an_already_sent_question_does_not_hide_a_new_pending_question(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let dir = saved_session_dir.path();
        save_pending_question(dir, &mut session, "question-request-first");
        let added: AddedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let dir_for_sender = dir.to_path_buf();
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                let event_data = record_sent_later_event(&session, &dir_for_sender, event_data);
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        store::resolve_permission_request_with_answers(
            dir,
            "test-session",
            "main",
            "question-request-first",
            &store::PermissionRequestDecision::Deny {
                message: "The user asked the session to wait in Later.".to_owned(),
                interrupt: false,
            },
            None,
        )
        .unwrap();
        let mut resumed_session = store::load_session_from(dir, "test-session")
            .unwrap()
            .unwrap();
        save_pending_question_for_agent(
            dir,
            &mut resumed_session,
            "agent:1",
            "question-request-next",
        );
        let second_response = app.oneshot(request()).await.unwrap();
        let mut stops = recorded_stops.lock().unwrap().clone();
        for (_, event_data) in &mut stops {
            event_data.set_at = configured_at;
        }

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                added.lock().unwrap().clone(),
                stops,
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                vec![
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec!["sample-task-prerequisite-id".to_owned()],
                    ),
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec!["sample-task-prerequisite-id".to_owned()],
                    ),
                ],
                vec![
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target("42")],
                            set_at: configured_at,
                            attempted_question_request_ids: vec![
                                "question-request-first".to_owned()
                            ],
                            sent_question_request_ids: vec!["question-request-first".to_owned()],
                            recorded_without_delivery: false,
                        },
                    ),
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target("42")],
                            set_at: configured_at,
                            attempted_question_request_ids: vec![
                                "question-request-next".to_owned()
                            ],
                            sent_question_request_ids: vec!["question-request-next".to_owned()],
                            recorded_without_delivery: false,
                        },
                    ),
                ],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn a_resolved_question_without_a_delivery_marker_returns_conflict(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let dir = saved_session_dir.path();
        save_pending_question(dir, &mut session, "question-request-first");
        let added: AddedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let dir_for_sender = dir.to_path_buf();
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, mut event_data| {
                event_data.attempted_question_request_ids =
                    vec!["question-request-first".to_owned()];
                let message_id = format!("armyknife-action:{}", uuid::Uuid::new_v4());
                store::insert_watch_web_later_until_done_event_from(
                    &dir_for_sender,
                    &session.session_id,
                    &message_id,
                    "Later until Fixture task",
                    &event_data,
                )
                .unwrap();
                store::resolve_permission_request_with_answers(
                    &dir_for_sender,
                    &session.session_id,
                    "main",
                    "question-request-first",
                    &store::PermissionRequestDecision::Deny {
                        message: "The user asked the session to wait in Later.".to_owned(),
                        interrupt: false,
                    },
                    None,
                )
                .unwrap();
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        let second_response = app.oneshot(request()).await.unwrap();
        let mut stops = recorded_stops.lock().unwrap().clone();
        for (_, event_data) in &mut stops {
            event_data.set_at = configured_at;
        }

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                added.lock().unwrap().clone(),
                stops,
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::CONFLICT,
                vec![(
                    "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                    vec!["sample-task-prerequisite-id".to_owned()],
                )],
                vec![(
                    "test-session".to_owned(),
                    store::WatchWebActionEventData {
                        targets: vec![test_wait_target("42")],
                        set_at: configured_at,
                        attempted_question_request_ids: vec!["question-request-first".to_owned()],
                        sent_question_request_ids: Vec::new(),
                        recorded_without_delivery: false,
                    },
                )],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn a_new_question_request_stops_again_for_the_same_target(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let dir = saved_session_dir.path();
        save_pending_question(dir, &mut session, "question-request-first");
        let added: AddedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let dir_for_sender = dir.to_path_buf();
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                let event_data = record_sent_later_event(&session, &dir_for_sender, event_data);
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        let mut resumed_session = store::load_session_from(dir, "test-session")
            .unwrap()
            .unwrap();
        save_pending_question(dir, &mut resumed_session, "question-request-next");
        let second_response = app.oneshot(request()).await.unwrap();

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                added.lock().unwrap().clone(),
                recorded_stops.lock().unwrap().clone(),
            ),
            (
                StatusCode::NO_CONTENT,
                StatusCode::NO_CONTENT,
                vec![
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec!["sample-task-prerequisite-id".to_owned()],
                    ),
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec!["sample-task-prerequisite-id".to_owned()],
                    ),
                ],
                vec![
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target("42")],
                            set_at: configured_at,
                            attempted_question_request_ids: vec![
                                "question-request-first".to_owned()
                            ],
                            sent_question_request_ids: vec!["question-request-first".to_owned()],
                            recorded_without_delivery: false,
                        },
                    ),
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target("42")],
                            set_at: configured_at,
                            attempted_question_request_ids: vec![
                                "question-request-next".to_owned()
                            ],
                            sent_question_request_ids: vec!["question-request-next".to_owned()],
                            recorded_without_delivery: false,
                        },
                    ),
                ],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_uses_the_session_status_loaded_after_tq_blockers_are_saved(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let dir = saved_session_dir.path();
        let fresh_updated_at = Utc.timestamp_opt(2_000, 0).unwrap();
        let received_snapshots = Arc::new(Mutex::new(Vec::new()));
        let snapshots_for_sender = Arc::clone(&received_snapshots);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(SessionStoppedDuringTq {
                sessions_dir: dir.to_path_buf(),
                updated_at: fresh_updated_at,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, _event_data| {
                snapshots_for_sender
                    .lock()
                    .unwrap()
                    .push((session.status, session.updated_at));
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
        let saved_session = store::load_session_from(dir, "test-session")
            .unwrap()
            .unwrap();

        assert_eq!(
            (
                response.status(),
                received_snapshots.lock().unwrap().clone(),
                saved_session.status,
                saved_session.updated_at,
                session.updated_at,
                store::watch_web_session_states_from(dir).unwrap()[0].activity_snapshot,
            ),
            (
                StatusCode::NO_CONTENT,
                vec![(SessionStatus::Stopped, fresh_updated_at)],
                SessionStatus::Stopped,
                fresh_updated_at,
                session.updated_at,
                Some(fresh_updated_at),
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
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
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
    async fn until_done_keeps_a_primary_question_pending_when_blocker_add_fails(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let dir = saved_session_dir.path();
        save_pending_question(dir, &mut session, "question-request-first");
        record_sent_later_event(
            &session,
            dir,
            store::WatchWebActionEventData {
                targets: vec![test_wait_target("42")],
                set_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
                attempted_question_request_ids: Vec::new(),
                sent_question_request_ids: Vec::new(),
                recorded_without_delivery: false,
            },
        );
        let stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(FailingTqBlockers),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((stopped_session.session_id, event_data));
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
        let question = store::PermissionRequestWaiter::open(dir)
            .unwrap()
            .poll("test-session", "main", "question-request-first")
            .unwrap();

        assert_eq!(
            (response.status(), question, stops.lock().unwrap().clone()),
            (
                StatusCode::BAD_GATEWAY,
                store::PermissionRequestWait::Pending,
                Vec::new()
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_removes_new_blockers_when_target_metadata_resolution_fails(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let _ = session;
        let dir = saved_session_dir.path();
        let added: AddedBlockers = Arc::default();
        let removed: RemovedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(FailingTargetResolution {
                added: Arc::clone(&added),
                removed: Arc::clone(&removed),
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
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
                added.lock().unwrap().clone(),
                removed.lock().unwrap().clone(),
                recorded_stops.lock().unwrap().clone(),
                store::watch_web_session_states_from(dir).unwrap(),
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
                Vec::new(),
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_resends_for_active_primary_after_committed_question_stop(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let dir = saved_session_dir.path();
        save_pending_question(dir, &mut session, "question-request-first");
        let added: AddedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let attempts = Arc::new(Mutex::new(0));
        let attempts_for_sender = Arc::clone(&attempts);
        let dir_for_sender = dir.to_path_buf();
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                let attempt = {
                    let mut attempts = attempts_for_sender.lock().unwrap();
                    *attempts += 1;
                    *attempts
                };
                let event_data = record_sent_later_event(&session, &dir_for_sender, event_data);
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                let result = if attempt == 1 {
                    Err(UntilDoneStopError::Committed(anyhow::anyhow!(
                        "fixture question resolution failed"
                    )))
                } else {
                    Ok(())
                };
                Box::pin(async move { result })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "preset": "until_done",
                        "targets": [FIXTURE_TASK_42_ID],
                    })
                    .to_string(),
                ))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        let second_response = app.oneshot(request()).await.unwrap();
        let question = normalize_permission_request_timestamp(
            store::permission_request_data(dir, "test-session", "question-request-first").unwrap(),
        );
        let mut stopped_events = recorded_stops.lock().unwrap().clone();
        for (_, event_data) in &mut stopped_events {
            event_data.set_at = configured_at;
        }

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                *attempts.lock().unwrap(),
                question,
                added.lock().unwrap().clone(),
                stopped_events,
                store::watch_web_session_states_from(dir).unwrap(),
            ),
            (
                StatusCode::BAD_GATEWAY,
                StatusCode::NO_CONTENT,
                2,
                Some(store::PermissionRequestData {
                    tool_name: Some("AskUserQuestion".to_owned()),
                    tool_input: serde_json::json!({
                        "questions": [{"question": "Choose a fixture option."}]
                    }),
                    pending: false,
                    requested_at: Some(DateTime::UNIX_EPOCH),
                }),
                vec![
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec![FIXTURE_TASK_42_ID.to_owned()],
                    ),
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec![FIXTURE_TASK_42_ID.to_owned()],
                    )
                ],
                vec![
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target(FIXTURE_TASK_42_ID)],
                            set_at: configured_at,
                            attempted_question_request_ids: vec![
                                "question-request-first".to_owned()
                            ],
                            sent_question_request_ids: vec!["question-request-first".to_owned()],
                            recorded_without_delivery: false,
                        },
                    ),
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target(FIXTURE_TASK_42_ID)],
                            set_at: configured_at,
                            attempted_question_request_ids: Vec::new(),
                            sent_question_request_ids: Vec::new(),
                            recorded_without_delivery: false,
                        },
                    )
                ],
                vec![store::WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: None,
                    activity_snapshot: Some(session.updated_at),
                    until_activity: false,
                    blocker_later_disabled: false,
                    until_done_task_id: Some("a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned()),
                    until_done_targets: Some(vec![FIXTURE_TASK_42_ID.to_owned()]),
                    until_done_registered_at: Some(configured_at),
                    is_today: false,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
            ),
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
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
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
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: Some(Arc::clone(&removed)),
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                Box::pin(async {
                    Err(UntilDoneStopError::Delivery(anyhow::anyhow!(
                        "stop delivery failed"
                    )))
                })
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
                    vec!["sample-task-prerequisite-id".to_owned()],
                )],
                vec![(
                    "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                    vec!["sample-task-prerequisite-id".to_owned()],
                )],
                previous_state,
                vec![(
                    "test-session".to_owned(),
                    store::WatchWebActionEventData {
                        targets: vec![test_wait_target("42")],
                        set_at: configured_at,
                        attempted_question_request_ids: Vec::new(),
                        sent_question_request_ids: Vec::new(),
                        recorded_without_delivery: false,
                    },
                )],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn failed_stop_delivery_can_retry_when_saved_targets_match(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let dir = saved_session_dir.path();
        save_pending_question(dir, &mut session, "question-request-first");
        store::set_watch_web_later_after_until_done_in(
            dir,
            &session.session_id,
            "a625b3dc-0daa-4846-931a-3b531caa6c91",
            &["42".to_owned()],
            session.updated_at,
            session.updated_at,
        )
        .unwrap();
        let added: AddedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let dir_for_sender = dir.to_path_buf();
        let attempts = Arc::new(Mutex::new(0));
        let attempts_for_sender = Arc::clone(&attempts);
        let configured_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::Fixed(configured_at),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                let attempt = {
                    let mut attempts = attempts_for_sender.lock().unwrap();
                    *attempts += 1;
                    *attempts
                };
                let event_data = if attempt == 1 {
                    let message_id = format!("armyknife-action:{}", uuid::Uuid::new_v4());
                    store::insert_watch_web_later_until_done_event_from(
                        &dir_for_sender,
                        &session.session_id,
                        &message_id,
                        "Later until Fixture task",
                        &event_data,
                    )
                    .unwrap();
                    event_data
                } else {
                    record_sent_later_event(&session, &dir_for_sender, event_data)
                };
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
                let result = if attempt == 1 {
                    Err(UntilDoneStopError::Delivery(anyhow::anyhow!(
                        "fixture delivery failed"
                    )))
                } else {
                    Ok(())
                };
                Box::pin(async move { result })
            }),
            ..SessionStateStore::default()
        });
        let request = || {
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                .unwrap()
        };

        let first_response = app.clone().oneshot(request()).await.unwrap();
        let second_response = app.oneshot(request()).await.unwrap();

        assert_eq!(
            (
                first_response.status(),
                second_response.status(),
                *attempts.lock().unwrap(),
                added.lock().unwrap().clone(),
                recorded_stops.lock().unwrap().clone(),
            ),
            (
                StatusCode::BAD_GATEWAY,
                StatusCode::NO_CONTENT,
                2,
                vec![
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec!["sample-task-prerequisite-id".to_owned()],
                    ),
                    (
                        "a625b3dc-0daa-4846-931a-3b531caa6c91".to_owned(),
                        vec!["sample-task-prerequisite-id".to_owned()],
                    ),
                ],
                vec![
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target("42")],
                            set_at: configured_at,
                            attempted_question_request_ids: Vec::new(),
                            sent_question_request_ids: Vec::new(),
                            recorded_without_delivery: false,
                        },
                    ),
                    (
                        "test-session".to_owned(),
                        store::WatchWebActionEventData {
                            targets: vec![test_wait_target("42")],
                            set_at: configured_at,
                            attempted_question_request_ids: vec![
                                "question-request-first".to_owned()
                            ],
                            sent_question_request_ids: vec!["question-request-first".to_owned()],
                            recorded_without_delivery: false,
                        },
                    ),
                ],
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
    async fn until_done_rejects_a_closed_session_without_saving_wait_or_sending_stop(
        saved_session_dir: TempDir,
    ) {
        let dir = saved_session_dir.path();
        store::mark_session_closed_from(dir, "test-session").unwrap();
        let added: AddedBlockers = Arc::default();
        let recorded_stops: RecordedStops = Arc::default();
        let stops_for_sender = Arc::clone(&recorded_stops);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: Arc::clone(&added),
                removed: None,
            }),
            until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
                stops_for_sender
                    .lock()
                    .unwrap()
                    .push((session.session_id, event_data));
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
        let waits = store::WatchWebReadStore::open(dir)
            .watch_web_until_done_waits()
            .unwrap();

        assert_eq!(
            (
                response.status(),
                added.lock().unwrap().clone(),
                recorded_stops.lock().unwrap().clone(),
                waits,
            ),
            (StatusCode::CONFLICT, Vec::new(), Vec::new(), Vec::new(),),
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
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
    )]
    #[case::zero_task_number(
        "0",
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
    )]
    #[case::task_number_exceeds_supported_range(
        "4294967296",
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
    )]
    #[case::comma_delimited_targets(
        "42,43",
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
    )]
    #[case::non_uuid_task_id(
        "task-sample",
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
    )]
    #[case::github_url_with_query(
        "https://github.com/example-team/sample-repo/issues/18?tab=comments",
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
    )]
    #[case::github_url_with_noncanonical_host(
        "https://www.github.com/example-team/sample-repo/issues/18",
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
    )]
    #[case::github_url_with_leading_zero_number(
        "https://github.com/example-team/sample-repo/issues/018",
        "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL."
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
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[fixture]
    fn saved_session_dir(temp_dir: TempDir, session: Session) -> TempDir {
        store::save_session_to(temp_dir.path(), &session).expect("session should save");
        temp_dir
    }

    #[fixture]
    fn task_linked_enrichment(session: Session) -> SessionEnrichmentCache {
        let task_link = SessionTask {
            task_id: FIXTURE_PRIMARY_TASK_ID.to_owned(),
            task_number: 41,
            task_title: "Fixture task".to_owned(),
            parent_task_id: None,
            is_closed: false,
        };
        SessionEnrichmentCache::with_session_tasks(
            EnrichmentUpdates::new(),
            [
                (session.session_id.clone(), vec![task_link.clone()]),
                ("sibling-session".to_owned(), vec![task_link]),
            ]
            .into_iter()
            .collect(),
            Default::default(),
            Default::default(),
        )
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
                    until_done_registered_at: None,
                    is_today: true,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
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
                    until_done_registered_at: None,
                    is_today: true,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
                before_revision + 1,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn back_now_on_replaced_session_uses_the_current_session_id(
        temp_dir: TempDir,
        session: Session,
    ) {
        let dir = temp_dir.path();
        let mut replaced = session.clone();
        replaced.session_id = "replaced-session".to_owned();
        replaced.status = crate::commands::agent::types::SessionStatus::Ended;
        let mut current = session;
        current.session_id = "current-session".to_owned();
        store::save_rewind_sessions(dir, &replaced, &current).unwrap();
        store::set_watch_web_later_after_until_done_in(
            dir,
            &current.session_id,
            "task-primary",
            &["https://github.com/example-team/sample-repo/issues/18".to_owned()],
            current.updated_at,
            current.updated_at,
        )
        .unwrap();
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::System,
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/replaced-session/later")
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
            ),
            (
                StatusCode::NO_CONTENT,
                vec![store::WatchWebSessionState {
                    session_id: "current-session".to_owned(),
                    later_until: None,
                    activity_snapshot: None,
                    until_activity: false,
                    blocker_later_disabled: true,
                    until_done_task_id: None,
                    until_done_targets: None,
                    until_done_registered_at: None,
                    is_today: false,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn back_now_waits_for_the_session_action_lock_in_the_merged_router(
        saved_session_dir: TempDir,
        mut session: Session,
    ) {
        let session_id = uuid::Uuid::new_v4().to_string();
        session.session_id = session_id.clone();
        store::save_session_to(saved_session_dir.path(), &session).unwrap();
        let locks = super::super::actions::SessionActionLocks::default();
        let action_lock = locks.get_or_create(session_id.clone()).await;
        let action_guard = super::super::actions::lock_session_action(&locks, &session_id).await;
        let action_router = super::super::actions::router_with_restart_dependencies(
            store::WatchWebReadStore::open(saved_session_dir.path()),
            super::super::messages::RouteLoaders::new(
                |_| Ok(Vec::new()),
                |_| Ok(Vec::new()),
                |_, _| Ok(()),
                |_| Ok(Vec::new()),
            ),
            super::super::actions::PendingSessionResumes::new(EnrichmentUpdates::new()),
            SessionEnrichmentCache::new(EnrichmentUpdates::new()),
            locks.clone(),
            super::super::actions::CommandRuns::default(),
            super::super::actions::RestartWhenIdleRetryScheduler::default(),
            None,
        );
        let app = action_router.merge(router_with_store(SessionStateStore {
            sessions_dir: Some(saved_session_dir.path().to_path_buf()),
            session_action_locks: locks,
            ..SessionStateStore::default()
        }));
        let later_request = tokio::spawn(async move {
            app.oneshot(
                Request::post(format!("/sessions/{session_id}/later"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"back_now"}"#))
                    .unwrap(),
            )
            .await
            .unwrap()
        });
        let result = tokio::time::timeout(std::time::Duration::from_secs(60), async move {
            while Arc::strong_count(&action_lock) < 3 {
                tokio::task::yield_now().await;
            }
            drop(action_guard);

            let later_response = later_request.await.unwrap();
            (
                later_response.status(),
                to_bytes(later_response.into_body(), usize::MAX)
                    .await
                    .unwrap()
                    .to_vec(),
            )
        })
        .await
        .expect("the later route should complete within the test timeout");

        assert_eq!(result, (StatusCode::NO_CONTENT, Vec::new()),);
    }

    #[rstest]
    #[tokio::test]
    async fn until_done_waits_for_the_session_action_lock(temp_dir: TempDir, mut session: Session) {
        let dir = temp_dir.path();
        let session_id = uuid::Uuid::new_v4().to_string();
        session.session_id = session_id.clone();
        store::save_session_to(dir, &session).unwrap();

        let locks = super::super::actions::SessionActionLocks::default();
        let action_lock = locks.get_or_create(session_id.clone()).await;
        let action_guard = super::super::actions::lock_session_action(&locks, &session_id).await;
        let added: AddedBlockers = Arc::default();
        let added_for_tq = Arc::clone(&added);
        let stopped_session_ids = Arc::new(Mutex::new(Vec::new()));
        let stopped_session_ids_for_sender = Arc::clone(&stopped_session_ids);
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(dir.to_path_buf()),
            clock: SessionClock::Fixed(session.updated_at),
            session_action_locks: locks,
            tq_blockers: Arc::new(RecordingTqBlockers {
                added: added_for_tq,
                removed: None,
            }),
            until_done_stopper: Arc::new(move |stopped_session, _sessions_dir, _event_data| {
                stopped_session_ids_for_sender
                    .lock()
                    .unwrap()
                    .push(stopped_session.session_id);
                Box::pin(async { Ok(()) })
            }),
            ..SessionStateStore::default()
        });
        let later_request = tokio::spawn(async move {
            app.oneshot(
                Request::post(format!("/sessions/{session_id}/later"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"preset":"until_done","targets":["42"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap()
        });

        let dir = dir.to_path_buf();
        let result = tokio::time::timeout(std::time::Duration::from_secs(60), async move {
            while Arc::strong_count(&action_lock) < 3 {
                tokio::task::yield_now().await;
            }
            let before_unlock = (
                added.lock().unwrap().clone(),
                stopped_session_ids.lock().unwrap().clone(),
                store::watch_web_session_states_from(&dir).unwrap(),
            );
            drop(action_guard);

            let later_response = later_request.await.unwrap();
            let after_unlock = (
                added.lock().unwrap().clone(),
                stopped_session_ids.lock().unwrap().clone(),
                store::watch_web_session_states_from(&dir).unwrap(),
            );
            (before_unlock, later_response.status(), after_unlock)
        })
        .await
        .expect("the until-done route should complete after the action lock is released");

        assert_eq!(
            result,
            (
                (Vec::new(), Vec::new(), Vec::new()),
                StatusCode::NO_CONTENT,
                (
                    vec![(
                        FIXTURE_PRIMARY_TASK_ID.to_owned(),
                        vec!["sample-task-prerequisite-id".to_owned()],
                    )],
                    vec![session.session_id.clone()],
                    vec![store::WatchWebSessionState {
                        session_id: session.session_id,
                        later_until: None,
                        activity_snapshot: Some(session.updated_at),
                        until_activity: false,
                        blocker_later_disabled: false,
                        until_done_task_id: Some(FIXTURE_PRIMARY_TASK_ID.to_owned()),
                        until_done_targets: Some(vec!["sample-task-prerequisite-id".to_owned()]),
                        until_done_registered_at: Some(session.updated_at),
                        is_today: false,
                        compacting_started_at: None,
                        compaction_estimate_seconds: None,
                        restart_when_idle: false,
                        primary_task_id: None,
                    }],
                ),
            ),
        );
    }

    #[rstest]
    #[case::back_now(r#"{"preset":"back_now"}"#)]
    #[case::until_done(r#"{"preset":"until_done","targets":[]}"#)]
    #[tokio::test]
    async fn until_done_later_routes_return_not_found_for_invalid_session_ids(
        temp_dir: TempDir,
        #[case] request_body: &str,
    ) {
        let app = router_with_store(SessionStateStore {
            sessions_dir: Some(temp_dir.path().to_path_buf()),
            ..SessionStateStore::default()
        });
        let response = app
            .oneshot(
                Request::post("/sessions/bad..id/later")
                    .header("content-type", "application/json")
                    .body(Body::from(request_body.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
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
                    until_done_registered_at: None,
                    is_today: false,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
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
            until_done_registered_at: None,
            is_today: false,
            compacting_started_at: None,
            compaction_estimate_seconds: None,
            restart_when_idle: false,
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
                until_done_registered_at: None,
                is_today: true,
                compacting_started_at: None,
                compaction_estimate_seconds: None,
                restart_when_idle: false,
                primary_task_id: None,
            }]
        );
    }
}
