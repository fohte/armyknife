use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use notify::{RecursiveMode, Watcher};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tracing::Instrument;

mod scan;

use crate::commands::agent::bg_storage;
use crate::commands::agent::bg_tasks;
use crate::commands::agent::store;
use crate::infra::process::{ProcessExitEvent, ProcessExitWatcher};
use crate::shared::log::short_run_id;
use scan::{
    ExitedProcessHistory, PidWatchUpdater, SessionScanner, pending_ids,
    retain_exited_process_history, scan_pending_session_states_with, update_process_watch_set,
};

const PENDING_TASK_EVENT_DEBOUNCE: Duration = Duration::from_millis(50);

type SessionRefresher = dyn Fn(&str) -> anyhow::Result<()> + Send + Sync;

#[derive(Clone)]
pub(super) struct PendingBgTaskSessions {
    pending_session_ids: watch::Sender<Option<HashSet<String>>>,
}

impl PendingBgTaskSessions {
    #[cfg(test)]
    pub(super) fn empty() -> Self {
        Self {
            pending_session_ids: watch::channel(Some(HashSet::new())).0,
        }
    }

    pub(super) fn snapshot(&self) -> HashSet<String> {
        self.pending_session_ids
            .borrow()
            .as_ref()
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn watcher_available(&self) -> bool {
        self.pending_session_ids.borrow().is_some()
    }
}

pub(super) struct PendingBgTaskWatcher {
    sessions: PendingBgTaskSessions,
    _watcher: Option<notify::RecommendedWatcher>,
    _process_exit_watcher: Option<Arc<ProcessExitWatcher>>,
}

impl PendingBgTaskWatcher {
    pub(super) async fn start_or_warn() -> Self {
        let run_id = short_run_id();
        let span = tracing::info_span!(
            "agent.watch_web.pending_bg_task",
            run_id = %run_id,
        );
        match Self::start(run_id.clone()).instrument(span).await {
            Ok(watcher) => watcher,
            Err(error) => {
                tracing::warn!(
                    event = "agent.watch_web.pending_bg_task.watcher_start_failed",
                    run_id = %run_id,
                    %error,
                );
                Self::without_watcher()
            }
        }
    }

    pub(super) fn sessions(&self) -> PendingBgTaskSessions {
        self.sessions.clone()
    }

    async fn start(run_id: String) -> anyhow::Result<Self> {
        let tasks_root = bg_tasks::tasks_dir()?;
        bg_storage::create_dir_secure(&tasks_root)?;

        let (updates, receiver) = mpsc::unbounded_channel();
        let (process_events, mut process_event_receiver) = mpsc::unbounded_channel();
        let process_exit_watcher = Arc::new(ProcessExitWatcher::start(process_events)?);
        let process_exit_watcher_for_updates = Arc::clone(&process_exit_watcher);
        let update_watched_pids: Arc<PidWatchUpdater> = Arc::new(move |processes| {
            process_exit_watcher_for_updates
                .replace_watched_processes(processes)
                .map_err(Into::into)
        });
        let scanner: Arc<SessionScanner> = Arc::new(|tasks_root, session_id, exited_processes| {
            bg_tasks::pending_watch_state_in_with_exited_processes(
                &tasks_root,
                &session_id,
                &exited_processes,
            )
        });
        let filesystem_updates = updates.clone();
        let callback_root = tasks_root.clone();
        let callback_run_id = run_id.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
                Ok(event) if event.need_rescan() => {
                    let _ = filesystem_updates.send(PendingBgTaskChange::Rescan);
                }
                Ok(event) => {
                    for session_id in event
                        .paths
                        .iter()
                        .filter_map(|path| session_id_for_event_path(&callback_root, path))
                    {
                        let _ = filesystem_updates.send(PendingBgTaskChange::Session(session_id));
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        event = "agent.watch_web.pending_bg_task.filesystem_watch_failed",
                        run_id = %callback_run_id,
                        %error,
                    );
                    let _ = filesystem_updates.send(PendingBgTaskChange::Rescan);
                }
            })?;
        watcher.watch(&tasks_root, RecursiveMode::Recursive)?;

        let scan_root = tasks_root.clone();
        let scan = Arc::clone(&scanner);
        let initial_states = tokio::task::spawn_blocking(move || {
            scan_pending_session_states_with(&scan_root, scan.as_ref(), &HashMap::new())
        })
        .await??;
        let initial_pending_session_ids = pending_ids(&initial_states);
        update_process_watch_set(update_watched_pids.as_ref(), &initial_states)?;
        let pending_session_ids = watch::channel(Some(initial_pending_session_ids)).0;

        let watcher_span = tracing::Span::current();
        let process_updates = updates.clone();
        tokio::spawn(
            async move {
                while let Some(event) = process_event_receiver.recv().await {
                    let change = match event {
                        ProcessExitEvent::Exited { pid, start_time } => {
                            PendingBgTaskChange::ProcessExited { pid, start_time }
                        }
                        ProcessExitEvent::Failed(error) => {
                            PendingBgTaskChange::ProcessWatcherFailed(error)
                        }
                    };
                    if process_updates.send(change).is_err() {
                        break;
                    }
                }
            }
            .instrument(watcher_span.clone()),
        );

        let refresh_session: Arc<SessionRefresher> = Arc::new(store::touch_session);
        tokio::spawn(
            run_updates_with(
                tasks_root,
                receiver,
                pending_session_ids.clone(),
                initial_states,
                scanner,
                update_watched_pids,
                refresh_session,
            )
            .instrument(watcher_span),
        );

        Ok(Self {
            sessions: PendingBgTaskSessions {
                pending_session_ids,
            },
            _watcher: Some(watcher),
            _process_exit_watcher: Some(process_exit_watcher),
        })
    }

    fn without_watcher() -> Self {
        Self {
            sessions: PendingBgTaskSessions {
                pending_session_ids: watch::channel(None).0,
            },
            _watcher: None,
            _process_exit_watcher: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PendingBgTaskChange {
    Session(String),
    Rescan,
    ProcessExited { pid: u32, start_time: String },
    ProcessWatcherFailed(String),
}

fn session_id_for_event_path(tasks_root: &Path, path: &Path) -> Option<String> {
    let relative_path = path.strip_prefix(tasks_root).ok()?;
    let mut components = relative_path.components();
    let session_dir = match components.next()? {
        Component::Normal(session_dir) => session_dir.to_str()?,
        _ => return None,
    };
    let session_id = decode_hex(session_dir)?;

    match (components.next(), components.next()) {
        (None, None) => Some(session_id),
        (Some(Component::Normal(marker_name)), None)
            if Path::new(marker_name)
                .extension()
                .is_some_and(|extension| extension == "pending") =>
        {
            Some(session_id)
        }
        _ => None,
    }
}

fn decode_hex(encoded: &str) -> Option<String> {
    let (pairs, remainder) = encoded.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let bytes = pairs
        .iter()
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16)?;
            let low = (pair[1] as char).to_digit(16)?;
            Some(((high << 4) | low) as u8)
        })
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

async fn run_updates_with(
    tasks_root: PathBuf,
    mut receiver: mpsc::UnboundedReceiver<PendingBgTaskChange>,
    pending_session_ids: watch::Sender<Option<HashSet<String>>>,
    mut session_states: HashMap<String, bg_tasks::PendingWatchState>,
    scanner: Arc<SessionScanner>,
    update_watched_pids: Arc<PidWatchUpdater>,
    refresh_session: Arc<SessionRefresher>,
) {
    let mut exited_process_history = ExitedProcessHistory::new();
    loop {
        let grace_deadline = session_states
            .values()
            .filter_map(|state| state.grace_deadline)
            .min();
        let Some(first_signal) = next_update_signal(&mut receiver, grace_deadline, None).await
        else {
            return;
        };
        let debounce = matches!(
            first_signal,
            UpdateSignal::Change(
                PendingBgTaskChange::Session(_)
                    | PendingBgTaskChange::Rescan
                    | PendingBgTaskChange::ProcessExited { .. }
            )
        );
        let mut changes = Vec::new();
        let mut grace_elapsed = false;
        collect_update_signal(first_signal, &mut changes, &mut grace_elapsed);

        if debounce {
            let debounce_deadline = Instant::now() + PENDING_TASK_EVENT_DEBOUNCE;
            loop {
                let grace_deadline = (!grace_elapsed)
                    .then(|| {
                        session_states
                            .values()
                            .filter_map(|state| state.grace_deadline)
                            .min()
                    })
                    .flatten();
                match next_update_signal(&mut receiver, grace_deadline, Some(debounce_deadline))
                    .await
                {
                    Some(UpdateSignal::DebounceElapsed) | None => break,
                    Some(signal) => {
                        collect_update_signal(signal, &mut changes, &mut grace_elapsed);
                    }
                }
            }
        }

        if let Some(error) = changes.iter().find_map(|change| match change {
            PendingBgTaskChange::ProcessWatcherFailed(error) => Some(error.clone()),
            _ => None,
        }) {
            tracing::warn!(
                event = "agent.watch_web.pending_bg_task.process_watcher_failed",
                %error,
            );
            mark_watcher_unavailable(
                &pending_session_ids,
                &session_states,
                &update_watched_pids,
                &refresh_session,
            )
            .await;
            return;
        }

        let plan = plan_update(
            &changes,
            grace_elapsed,
            SystemTime::now(),
            &session_states,
            &mut exited_process_history,
        );
        if let Err(error) = scan_update_plan(
            &tasks_root,
            &scanner,
            &plan,
            &mut exited_process_history,
            &mut session_states,
        )
        .await
        {
            tracing::warn!(
                event = "agent.watch_web.pending_bg_task.marker_scan_failed",
                %error,
            );
            mark_watcher_unavailable(
                &pending_session_ids,
                &session_states,
                &update_watched_pids,
                &refresh_session,
            )
            .await;
            return;
        };

        let previous_pending_session_ids = pending_session_ids.borrow().clone();
        let Some(previous_pending_session_ids) = previous_pending_session_ids else {
            return;
        };
        let updated_pending_session_ids = pending_ids(&session_states);
        let changed_session_ids = previous_pending_session_ids
            .symmetric_difference(&updated_pending_session_ids)
            .cloned()
            .collect::<Vec<_>>();

        if let Err(error) = update_process_watch_set(update_watched_pids.as_ref(), &session_states)
        {
            tracing::warn!(
                event = "agent.watch_web.pending_bg_task.pid_watch_update_failed",
                %error,
            );
            mark_watcher_unavailable(
                &pending_session_ids,
                &session_states,
                &update_watched_pids,
                &refresh_session,
            )
            .await;
            return;
        }

        if !changed_session_ids.is_empty() {
            pending_session_ids.send_replace(Some(updated_pending_session_ids));
            refresh_sessions(changed_session_ids, Arc::clone(&refresh_session)).await;
        }
    }
}

struct UpdatePlan {
    affected_session_ids: HashSet<String>,
    rescan_all: bool,
}

fn plan_update(
    changes: &[PendingBgTaskChange],
    grace_elapsed: bool,
    now: SystemTime,
    session_states: &HashMap<String, bg_tasks::PendingWatchState>,
    exited_process_history: &mut ExitedProcessHistory,
) -> UpdatePlan {
    let rescan_all = changes.contains(&PendingBgTaskChange::Rescan);
    if rescan_all {
        exited_process_history.clear();
    } else {
        for session_id in changes.iter().filter_map(|change| match change {
            PendingBgTaskChange::Session(session_id) => Some(session_id),
            _ => None,
        }) {
            exited_process_history.remove(session_id);
        }
    }

    let mut affected_session_ids = changes
        .iter()
        .filter_map(|change| match change {
            PendingBgTaskChange::Session(session_id) => Some(session_id.clone()),
            _ => None,
        })
        .collect::<HashSet<_>>();
    for (pid, start_time) in changes.iter().filter_map(|change| match change {
        PendingBgTaskChange::ProcessExited { pid, start_time } => Some((*pid, start_time)),
        _ => None,
    }) {
        for (session_id, _) in session_states.iter().filter(|(_, state)| {
            state.process_ids.contains(&pid)
                && state.process_start_times.get(&pid) == Some(start_time)
        }) {
            affected_session_ids.insert(session_id.clone());
            Arc::make_mut(
                exited_process_history
                    .entry(session_id.clone())
                    .or_insert_with(|| Arc::new(HashMap::new())),
            )
            .insert(pid, start_time.clone());
        }
    }
    if grace_elapsed {
        affected_session_ids.extend(
            session_states
                .iter()
                .filter(|(_, state)| state.grace_deadline.is_some_and(|deadline| deadline <= now))
                .map(|(session_id, _)| session_id.clone()),
        );
    }

    UpdatePlan {
        affected_session_ids,
        rescan_all,
    }
}

async fn scan_update_plan(
    tasks_root: &Path,
    scanner: &Arc<SessionScanner>,
    plan: &UpdatePlan,
    exited_process_history: &mut ExitedProcessHistory,
    session_states: &mut HashMap<String, bg_tasks::PendingWatchState>,
) -> anyhow::Result<()> {
    if plan.rescan_all {
        let tasks_root = tasks_root.to_owned();
        let scanner = Arc::clone(scanner);
        let exited_process_history = exited_process_history.clone();
        *session_states = tokio::task::spawn_blocking(move || {
            scan_pending_session_states_with(&tasks_root, scanner.as_ref(), &exited_process_history)
        })
        .await??;
    } else if !plan.affected_session_ids.is_empty() {
        let tasks_root = tasks_root.to_owned();
        let scanner = Arc::clone(scanner);
        let no_exited_processes = Arc::new(HashMap::new());
        let sessions = plan
            .affected_session_ids
            .iter()
            .map(|session_id| {
                (
                    session_id.clone(),
                    exited_process_history
                        .get(session_id)
                        .cloned()
                        .unwrap_or_else(|| Arc::clone(&no_exited_processes)),
                )
            })
            .collect::<Vec<_>>();
        let updated_states = tokio::task::spawn_blocking(move || {
            sessions
                .into_iter()
                .map(|(session_id, exited_processes)| {
                    scanner(tasks_root.clone(), session_id.clone(), exited_processes)
                        .map(|state| (session_id, state))
                })
                .collect::<anyhow::Result<HashMap<_, _>>>()
        })
        .await??;
        for (session_id, state) in updated_states {
            if state.pending {
                session_states.insert(session_id, state);
            } else {
                session_states.remove(&session_id);
            }
        }
    }
    retain_exited_process_history(exited_process_history, session_states);
    Ok(())
}

enum UpdateSignal {
    Change(PendingBgTaskChange),
    GraceDeadline,
    DebounceElapsed,
}

async fn next_update_signal(
    receiver: &mut mpsc::UnboundedReceiver<PendingBgTaskChange>,
    grace_deadline: Option<SystemTime>,
    debounce_deadline: Option<Instant>,
) -> Option<UpdateSignal> {
    let grace_timer = async {
        match grace_deadline {
            Some(deadline) => {
                tokio::time::sleep_until(system_to_tokio_instant(deadline)).await;
            }
            None => std::future::pending::<()>().await,
        }
    };
    let debounce_timer = async {
        match debounce_deadline {
            Some(deadline) => tokio::time::sleep_until(deadline).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        change = receiver.recv() => change.map(UpdateSignal::Change),
        () = grace_timer => Some(UpdateSignal::GraceDeadline),
        () = debounce_timer => Some(UpdateSignal::DebounceElapsed),
    }
}

fn system_to_tokio_instant(deadline: SystemTime) -> Instant {
    Instant::now()
        + deadline
            .duration_since(SystemTime::now())
            .unwrap_or_default()
}

fn collect_update_signal(
    signal: UpdateSignal,
    changes: &mut Vec<PendingBgTaskChange>,
    grace_elapsed: &mut bool,
) {
    match signal {
        UpdateSignal::Change(change) => changes.push(change),
        UpdateSignal::GraceDeadline => *grace_elapsed = true,
        UpdateSignal::DebounceElapsed => {}
    }
}

async fn refresh_sessions(session_ids: Vec<String>, refresh_session: Arc<SessionRefresher>) {
    let span = tracing::Span::current();
    let result = tokio::task::spawn_blocking(move || {
        let _entered = span.enter();
        for session_id in session_ids {
            if let Err(error) = refresh_session(&session_id) {
                tracing::warn!(
                    event = "agent.watch_web.pending_bg_task.session_refresh_failed",
                    session = %session_id,
                    error = %error,
                );
            }
        }
    })
    .await;
    if let Err(error) = result {
        tracing::warn!(
            event = "agent.watch_web.pending_bg_task.session_refresh_task_failed",
            %error,
        );
    }
}

async fn mark_watcher_unavailable(
    pending_session_ids: &watch::Sender<Option<HashSet<String>>>,
    session_states: &HashMap<String, bg_tasks::PendingWatchState>,
    update_watched_pids: &Arc<PidWatchUpdater>,
    refresh_session: &Arc<SessionRefresher>,
) {
    pending_session_ids.send_replace(None);
    let _ = update_watched_pids(HashMap::new());
    refresh_sessions(
        session_states.keys().cloned().collect(),
        Arc::clone(refresh_session),
    )
    .await;
}

#[cfg(test)]
mod tests {
    const FIXTURE_TASK_ID: &str = "00000000-0000-4000-8000-000000000001";
    const FIXTURE_WORKER_PID: u32 = 314_159;

    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, SystemTime};

    use rstest::{fixture, rstest};
    use tempfile::TempDir;
    use tokio::sync::{mpsc, watch};

    use super::{
        PendingBgTaskChange, PidWatchUpdater, SessionRefresher, SessionScanner, pending_ids,
        run_updates_with, scan_pending_session_states_with, session_id_for_event_path,
    };
    use crate::commands::agent::bg_storage;
    use crate::commands::agent::bg_tasks;

    #[fixture]
    fn tasks_root() -> TempDir {
        TempDir::new().expect("task registry directory should be created")
    }

    #[rstest]
    #[case::session_directory("fixture-session", None)]
    #[case::pending_marker(
        "fixture-session",
        Some("00000000-0000-4000-8000-000000000001.pending")
    )]
    fn event_paths_resolve_the_session_directory(
        #[case] session_id: &str,
        #[case] marker_name: Option<&str>,
        tasks_root: TempDir,
    ) {
        let session_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        let event_path = marker_name.map_or_else(
            || session_dir.clone(),
            |marker_name| session_dir.join(marker_name),
        );

        assert_eq!(
            session_id_for_event_path(tasks_root.path(), &event_path),
            Some(session_id.to_owned()),
        );
    }

    #[rstest]
    #[case::temporary_marker("fixture-session", false, Some(".fixture.pending.temporary"), None)]
    #[case::registry_lock("", false, Some(".lock"), None)]
    #[case::invalid_session_directory("zz", true, Some("task.pending"), None)]
    fn ignores_temporary_marker_files_and_unrelated_paths(
        #[case] session_directory: &str,
        #[case] raw_directory_name: bool,
        #[case] file_name: Option<&str>,
        #[case] expected_session_id: Option<&str>,
        tasks_root: TempDir,
    ) {
        let session_dir = if session_directory.is_empty() {
            tasks_root.path().to_owned()
        } else if raw_directory_name {
            tasks_root.path().join(session_directory)
        } else {
            tasks_root
                .path()
                .join(armyknife_session_dir(session_directory))
        };
        let event_path =
            file_name.map_or_else(|| session_dir.clone(), |name| session_dir.join(name));
        assert_eq!(
            session_id_for_event_path(tasks_root.path(), &event_path),
            expected_session_id.map(str::to_owned),
        );
    }

    #[rstest]
    fn initial_scan_lists_sessions_with_pending_markers(tasks_root: TempDir) {
        let session_id = "fixture-session";
        let task_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        std::fs::create_dir_all(&task_dir).expect("session task directory should be created");
        std::fs::write(
            task_dir.join(format!("{FIXTURE_TASK_ID}.pending")),
            pending_task_record(),
        )
        .expect("pending marker should be written");

        let scanner: Arc<SessionScanner> = Arc::new(|tasks_root, session_id, exited_processes| {
            bg_tasks::pending_watch_state_in_with_exited_processes(
                &tasks_root,
                &session_id,
                &exited_processes,
            )
        });
        let states =
            scan_pending_session_states_with(tasks_root.path(), scanner.as_ref(), &HashMap::new())
                .expect("pending sessions should be scanned");

        assert_eq!(pending_ids(&states), HashSet::from([session_id.to_owned()]));
    }

    #[rstest]
    #[tokio::test]
    async fn session_events_update_the_watched_pending_set_and_refresh_the_session(
        tasks_root: TempDir,
    ) {
        let session_id = "fixture-session";
        let task_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        std::fs::create_dir_all(&task_dir).expect("session task directory should be created");
        let marker = task_dir.join(format!("{FIXTURE_TASK_ID}.pending"));
        let (event_sender, event_receiver) = mpsc::unbounded_channel();
        let (pending_session_ids, mut pending_updates) = watch::channel(Some(HashSet::new()));
        let (refreshed_sender, mut refreshed_sessions) = mpsc::unbounded_channel();
        let scanner: Arc<SessionScanner> = Arc::new(|tasks_root, session_id, exited_processes| {
            bg_tasks::pending_watch_state_in_with_exited_processes(
                &tasks_root,
                &session_id,
                &exited_processes,
            )
        });
        let update_watched_pids: Arc<PidWatchUpdater> = Arc::new(|_| Ok(()));
        let callback: Arc<SessionRefresher> = Arc::new(move |session_id: &str| {
            let _ = refreshed_sender.send(session_id.to_owned());
            Ok(())
        });
        let updates_task = tokio::spawn(run_updates_with(
            tasks_root.path().to_owned(),
            event_receiver,
            pending_session_ids.clone(),
            HashMap::new(),
            scanner,
            update_watched_pids,
            callback,
        ));

        std::fs::write(&marker, pending_task_record()).expect("pending marker should be written");
        event_sender
            .send(PendingBgTaskChange::Session(session_id.to_owned()))
            .expect("session change should be queued");
        tokio::time::timeout(Duration::from_secs(1), pending_updates.changed())
            .await
            .expect("pending marker addition should update the watched set")
            .expect("pending set should remain available");
        let after_add = pending_updates.borrow().clone().unwrap_or_default();
        let refreshed_after_add =
            tokio::time::timeout(Duration::from_secs(1), refreshed_sessions.recv())
                .await
                .expect("session refresh should follow marker addition")
                .expect("refresh should include the changed session");

        std::fs::remove_file(marker).expect("pending marker should be removed");
        event_sender
            .send(PendingBgTaskChange::Session(session_id.to_owned()))
            .expect("session change should be queued");
        tokio::time::timeout(Duration::from_secs(1), pending_updates.changed())
            .await
            .expect("pending marker removal should update the watched set")
            .expect("pending set should remain available");
        let after_remove = pending_updates.borrow().clone().unwrap_or_default();
        let refreshed_after_remove =
            tokio::time::timeout(Duration::from_secs(1), refreshed_sessions.recv())
                .await
                .expect("session refresh should follow marker removal")
                .expect("refresh should include the changed session");
        updates_task.abort();

        assert_eq!(
            (
                after_add,
                after_remove,
                refreshed_after_add,
                refreshed_after_remove,
            ),
            (
                HashSet::from([session_id.to_owned()]),
                HashSet::new(),
                session_id.to_owned(),
                session_id.to_owned(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn worker_exit_rechecks_marker_without_a_filesystem_event(tasks_root: TempDir) {
        let session_id = "fixture-session";
        let task_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        std::fs::create_dir_all(&task_dir).expect("session task directory should be created");
        let marker = task_dir.join(format!("{FIXTURE_TASK_ID}.pending"));
        std::fs::write(&marker, pending_task_record_for_worker(FIXTURE_WORKER_PID))
            .expect("pending marker should be written");

        let scanner: Arc<SessionScanner> = Arc::new(|tasks_root, session_id, exited_processes| {
            let marker = tasks_root
                .join(armyknife_session_dir(&session_id))
                .join(format!("{FIXTURE_TASK_ID}.pending"));
            if exited_processes
                .get(&FIXTURE_WORKER_PID)
                .is_some_and(|start_time| start_time == "fixture-process-start")
            {
                std::fs::remove_file(marker)?;
                return Ok(bg_tasks::PendingWatchState::default());
            }
            Ok(bg_tasks::PendingWatchState {
                pending: marker.exists(),
                process_ids: HashSet::from([FIXTURE_WORKER_PID]),
                process_start_times: HashMap::from([(
                    FIXTURE_WORKER_PID,
                    "fixture-process-start".to_owned(),
                )]),
                referenced_process_start_times: HashMap::from([(
                    FIXTURE_WORKER_PID,
                    Some("fixture-process-start".to_owned()),
                )]),
                grace_deadline: None,
            })
        });
        let initial_state = scanner(
            tasks_root.path().to_owned(),
            session_id.to_owned(),
            Arc::new(HashMap::new()),
        )
        .expect("live worker should keep the marker pending");
        let initial_states = HashMap::from([(session_id.to_owned(), initial_state)]);
        let (event_sender, event_receiver) = mpsc::unbounded_channel();
        let (pending_session_ids, mut pending_updates) =
            watch::channel(Some(HashSet::from([session_id.to_owned()])));
        let update_watched_pids: Arc<PidWatchUpdater> = Arc::new(|_| Ok(()));
        let (refreshed_sender, mut refreshed_sessions) = mpsc::unbounded_channel();
        let refresh_session: Arc<SessionRefresher> = Arc::new(move |session_id| {
            let _ = refreshed_sender.send(session_id.to_owned());
            Ok(())
        });
        let updates_task = tokio::spawn(run_updates_with(
            tasks_root.path().to_owned(),
            event_receiver,
            pending_session_ids.clone(),
            initial_states,
            scanner,
            update_watched_pids,
            refresh_session,
        ));

        event_sender
            .send(PendingBgTaskChange::ProcessExited {
                pid: FIXTURE_WORKER_PID,
                start_time: "fixture-process-start".to_owned(),
            })
            .expect("worker exit should be queued");
        tokio::time::timeout(Duration::from_secs(1), pending_updates.changed())
            .await
            .expect("worker exit should clear pending state")
            .expect("pending set should remain available");
        let refreshed_session =
            tokio::time::timeout(Duration::from_secs(1), refreshed_sessions.recv())
                .await
                .expect("session refresh should follow worker exit")
                .expect("refresh should include the changed session");
        let actual = (
            pending_updates.borrow().clone().unwrap_or_default(),
            marker.exists(),
            refreshed_session,
        );
        updates_task.abort();

        assert_eq!(actual, (HashSet::new(), false, session_id.to_owned()));
    }

    #[rstest]
    #[tokio::test]
    async fn grace_deadline_clears_a_marker_without_a_file_event(tasks_root: TempDir) {
        let session_id = "fixture-session";
        let task_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        std::fs::create_dir_all(&task_dir).expect("session task directory should be created");
        let marker = task_dir.join(format!("{FIXTURE_TASK_ID}.pending"));
        std::fs::write(&marker, pending_task_record_without_processes())
            .expect("pending marker should be written");

        let initial_scan_done = Arc::new(AtomicBool::new(false));
        let initial_scan_done_for_scanner = Arc::clone(&initial_scan_done);
        let scanner: Arc<SessionScanner> = Arc::new(move |tasks_root, session_id, _| {
            let marker = tasks_root
                .join(armyknife_session_dir(&session_id))
                .join(format!("{FIXTURE_TASK_ID}.pending"));
            if initial_scan_done_for_scanner.swap(true, Ordering::Relaxed) {
                std::fs::remove_file(marker)?;
                return Ok(bg_tasks::PendingWatchState::default());
            }
            Ok(bg_tasks::PendingWatchState {
                pending: true,
                grace_deadline: Some(SystemTime::now() + Duration::from_millis(500)),
                ..Default::default()
            })
        });
        let initial_state = scanner(
            tasks_root.path().to_owned(),
            session_id.to_owned(),
            Arc::new(HashMap::new()),
        )
        .expect("marker within its grace period should be pending");
        let initial_states = HashMap::from([(session_id.to_owned(), initial_state)]);
        let (event_sender, event_receiver) = mpsc::unbounded_channel();
        let (pending_session_ids, mut pending_updates) =
            watch::channel(Some(HashSet::from([session_id.to_owned()])));
        let update_watched_pids: Arc<PidWatchUpdater> = Arc::new(|_| Ok(()));
        let refresh_session: Arc<SessionRefresher> = Arc::new(|_| Ok(()));
        let updates_task = tokio::spawn(run_updates_with(
            tasks_root.path().to_owned(),
            event_receiver,
            pending_session_ids.clone(),
            initial_states,
            scanner,
            update_watched_pids,
            refresh_session,
        ));

        tokio::time::timeout(Duration::from_secs(2), pending_updates.changed())
            .await
            .expect("grace deadline should clear pending state")
            .expect("pending set should remain available");
        let actual = (
            pending_updates.borrow().clone().unwrap_or_default(),
            marker.exists(),
        );
        updates_task.abort();
        drop(event_sender);

        assert_eq!(actual, (HashSet::new(), false));
    }

    fn pending_task_record() -> String {
        serde_json::json!({
            "parent_pid": std::process::id(),
            "worker_pid": null,
            "command_pid": null,
        })
        .to_string()
    }

    fn pending_task_record_for_worker(worker_pid: u32) -> String {
        serde_json::json!({
            "parent_pid": null,
            "worker_pid": worker_pid,
            "command_pid": null,
        })
        .to_string()
    }

    fn pending_task_record_without_processes() -> String {
        serde_json::json!({
            "parent_pid": null,
            "worker_pid": null,
            "command_pid": null,
        })
        .to_string()
    }

    fn armyknife_session_dir(session_id: &str) -> String {
        bg_storage::session_dir(std::path::Path::new(""), session_id)
            .file_name()
            .expect("session directory should have a name")
            .to_string_lossy()
            .into_owned()
    }
}
