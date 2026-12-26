use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::symlink;

use chrono::TimeZone;
use rstest::{fixture, rstest};
use tempfile::TempDir;

use super::*;
use crate::commands::agent::store::{save_rewind_sessions, save_session_to};
use crate::commands::agent::test_support::deferred_stop_delegate;

const SERVER: &str = "/tmp/fixture-tmux";
const SHELL: u32 = 7101;
const TTY: &str = "/dev/ttys001";
const CLAUDE_ID: &str = "00000000-0000-4000-8000-000000000001";
const OTHER_CLAUDE_ID: &str = "00000000-0000-4000-8000-000000000002";
const CODEX_ID: &str = "00000000-0000-7000-8000-000000000001";

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 10, 12, 0, 0).unwrap()
}

/// What the host shows at one look.
#[derive(Clone)]
struct World {
    panes: Panes,
    processes: Option<Vec<(u32, Option<ProcessInfo>)>>,
    started_at: Option<DateTime<Utc>>,
    last_input: Option<DateTime<Utc>>,
}

struct FakeHost {
    first: World,
    /// Shown from the second listing of the panes on.
    later: World,
    listings: Cell<usize>,
    unlistable: bool,
    unkillable: Option<&'static str>,
    claude_config_dir: Option<PathBuf>,
    killed: RefCell<Vec<String>>,
}

impl FakeHost {
    fn new(world: World) -> Self {
        Self {
            first: world.clone(),
            later: world,
            listings: Cell::new(0),
            unlistable: false,
            unkillable: None,
            claude_config_dir: None,
            killed: RefCell::default(),
        }
    }

    fn world(&self) -> &World {
        if self.listings.get() > 1 {
            &self.later
        } else {
            &self.first
        }
    }
}

impl PaneHost for FakeHost {
    fn panes(&self) -> Result<Panes> {
        ensure!(!self.unlistable, "fixture listing failure");
        self.listings.set(self.listings.get() + 1);
        Ok(self.world().panes.clone())
    }

    fn terminal_processes(&self, _tty: &str) -> Option<Vec<(u32, Option<ProcessInfo>)>> {
        self.world().processes.clone()
    }

    fn process_started_at(&self, _pid: u32) -> Option<DateTime<Utc>> {
        self.world().started_at
    }

    fn last_input(&self, _tty: &str) -> Option<DateTime<Utc>> {
        self.world().last_input
    }

    fn claude_config_dir(&self) -> Option<PathBuf> {
        self.claude_config_dir.clone()
    }

    fn kill_pane(&self, pane_id: &str, _pid: u32) -> Result<bool> {
        ensure!(self.unkillable != Some(pane_id), "fixture kill failure");
        self.killed.borrow_mut().push(pane_id.to_owned());
        Ok(true)
    }
}

fn pane(index: u32, session_id: Option<&str>) -> PaneState {
    PaneState {
        dead: false,
        pid: Some(SHELL),
        tty: TTY.to_owned(),
        viewed: false,
        socket_path: SERVER.to_owned(),
        session_name: "cedar".to_owned(),
        window_index: 1,
        pane_index: index,
        session_id: session_id.map(str::to_owned),
    }
}

fn process(parent_pid: u32, argv: &[&str]) -> Option<ProcessInfo> {
    Some(ProcessInfo {
        parent_pid,
        argv: argv.iter().map(|arg| (*arg).to_owned()).collect(),
    })
}

/// A world whose only pane, `%1`, has been idle for exactly a day.
fn idle(session_id: Option<&str>) -> World {
    World {
        panes: HashMap::from([("%1".to_owned(), pane(0, session_id))]),
        processes: Some(vec![(SHELL, process(1, &["-zsh"]))]),
        started_at: Some(now() - MIN_IDLE),
        last_input: Some(now() - MIN_IDLE),
    }
}

fn record(
    session_id: &str,
    status: SessionStatus,
    pane_id: &str,
    socket_path: Option<&str>,
) -> Session {
    Session {
        session_id: session_id.to_owned(),
        status,
        tmux_info: Some(TmuxInfo {
            session_name: "cedar".to_owned(),
            window_name: "fixture".to_owned(),
            window_index: 1,
            pane_id: pane_id.to_owned(),
            socket_path: socket_path.map(str::to_owned),
        }),
        ..deferred_stop_delegate()
    }
}

fn closed(index: u32, kind: Kind, session: Option<&str>) -> Closed {
    Closed {
        tmux_session: "cedar".to_owned(),
        window: 1,
        pane: index,
        kind,
        session: session.map(str::to_owned),
    }
}

#[fixture]
fn store_dir() -> TempDir {
    TempDir::new().expect("temp dir")
}

/// Runs a check and returns what it reported and what it killed.
fn check(
    directory: &TempDir,
    records: &[Session],
    host: &FakeHost,
    dry_run: bool,
) -> (Vec<Closed>, Vec<String>) {
    for session in records {
        save_session_to(directory.path(), session).expect("save session");
    }
    let closed = close(directory.path(), host, now(), dry_run).expect("check panes");
    (closed, host.killed.borrow().clone())
}

#[rstest]
#[case::no_session(None, vec![], Kind::NoSession)]
#[case::ended_session(
    Some("session-cedar"),
    vec![record("session-cedar", SessionStatus::Ended, "%1", None)],
    Kind::EndedSession
)]
#[case::resumed_in_another_pane(
    Some("session-cedar"),
    vec![record("session-cedar", SessionStatus::Paused, "%2", Some(SERVER))],
    Kind::ResumedElsewhere
)]
fn closes_a_pane_that_nothing_needs(
    store_dir: TempDir,
    #[case] session_id: Option<&str>,
    #[case] records: Vec<Session>,
    #[case] kind: Kind,
) {
    let mut world = idle(session_id);
    // `%2` is where `resumed_in_another_pane` resumed the session. It is viewed,
    // so it is never closed.
    let resumed = PaneState {
        viewed: true,
        ..pane(1, session_id)
    };
    world.panes.insert("%2".to_owned(), resumed);

    let result = check(&store_dir, &records, &FakeHost::new(world), false);

    assert_eq!(
        result,
        (vec![closed(0, kind, session_id)], vec!["%1".to_owned()]),
    );
}

#[rstest]
#[case::session_with_no_record(Some("session-cedar"), vec![])]
#[case::paused_session_of_this_pane(
    Some("session-cedar"),
    vec![record("session-cedar", SessionStatus::Paused, "%1", None)]
)]
#[case::running_session_of_this_pane(
    None,
    vec![record("session-cedar", SessionStatus::Running, "%1", None)]
)]
#[case::stopped_session_of_this_pane(
    None,
    vec![record("session-cedar", SessionStatus::Stopped, "%1", None)]
)]
#[case::paused_session_recorded_with_another_socket_path(
    None,
    vec![record("session-cedar", SessionStatus::Paused, "%1", Some("/tmp/other"))]
)]
#[case::paused_session_of_a_pane_without_the_option(
    None,
    vec![record("session-cedar", SessionStatus::Paused, "%1", Some(SERVER))]
)]
#[case::archived_paused_session_of_this_pane(
    None,
    vec![Session {
        archived_at: Some(now()),
        ..record("session-cedar", SessionStatus::Paused, "%1", None)
    }]
)]
#[case::paused_session_whose_pane_is_gone(
    Some("session-cedar"),
    vec![record("session-cedar", SessionStatus::Paused, "%9", None)]
)]
#[case::paused_session_whose_pane_holds_another(
    Some("session-cedar"),
    vec![record("session-cedar", SessionStatus::Paused, "%3", None)]
)]
#[case::paused_session_on_another_server(
    Some("session-cedar"),
    vec![record("session-cedar", SessionStatus::Paused, "%2", Some("/tmp/other"))]
)]
#[case::paused_session_without_a_pane(
    Some("session-cedar"),
    vec![Session {
        tmux_info: None,
        ..record("session-cedar", SessionStatus::Paused, "%2", None)
    }]
)]
fn keeps_a_pane_a_session_may_need(
    store_dir: TempDir,
    #[case] session_id: Option<&str>,
    #[case] records: Vec<Session>,
) {
    let mut world = idle(session_id);
    // `%2` holds the session of `%1`, so that only the server check keeps
    // `paused_session_on_another_server`.
    for (pane_id, index, held) in [("%2", 1, session_id), ("%3", 2, None)] {
        let other = PaneState {
            viewed: true,
            ..pane(index, held)
        };
        world.panes.insert(pane_id.to_owned(), other);
    }

    let result = check(&store_dir, &records, &FakeHost::new(world), false);

    assert_eq!(result, (vec![], vec![]));
}

#[rstest]
fn keeps_a_pane_a_rewound_record_points_at(store_dir: TempDir) {
    let replaced = record("session-cedar", SessionStatus::Ended, "%1", None);
    let replacement = Session {
        session_id: "session-birch".to_owned(),
        ..record("session-cedar", SessionStatus::Paused, "%9", None)
    };
    save_rewind_sessions(store_dir.path(), &replaced, &replacement).expect("rewind session");
    // The replaced session was resumed afterwards.
    let resumed = record("session-cedar", SessionStatus::Paused, "%1", None);

    let result = check(&store_dir, &[resumed], &FakeHost::new(idle(None)), false);

    assert_eq!(result, (vec![], vec![]));
}

fn claude_record(session_id: &str, status: SessionStatus) -> Session {
    Session {
        engine: Engine::Claude,
        ..record(session_id, status, "%1", None)
    }
}

/// A Claude configuration directory that holds no conversation.
fn claude_config_dir(directory: &TempDir) -> PathBuf {
    let config_dir = directory.path().join("claude");
    fs::create_dir_all(config_dir.join("projects/-fixture-other")).expect("project directory");
    fs::write(config_dir.join("projects/.DS_Store"), "").expect("plain file");
    config_dir
}

fn host_with_config_dir(session_id: Option<&str>, config_dir: PathBuf) -> FakeHost {
    FakeHost {
        claude_config_dir: Some(config_dir),
        ..FakeHost::new(idle(session_id))
    }
}

#[rstest]
#[case::paused_session_of_this_pane(
    Some(CLAUDE_ID),
    vec![claude_record(CLAUDE_ID, SessionStatus::Paused)]
)]
#[case::paused_session_of_a_pane_without_the_option(
    None,
    vec![claude_record(CLAUDE_ID, SessionStatus::Paused)]
)]
#[case::session_with_no_record(Some(CLAUDE_ID), vec![])]
#[case::paused_session_whose_recorded_transcript_is_gone(
    Some(CLAUDE_ID),
    vec![Session {
        transcript_path: Some(PathBuf::from("/fixture/gone.jsonl")),
        ..claude_record(CLAUDE_ID, SessionStatus::Paused)
    }]
)]
fn closes_a_pane_whose_conversation_is_gone(
    store_dir: TempDir,
    #[case] session_id: Option<&str>,
    #[case] records: Vec<Session>,
) {
    let host = host_with_config_dir(session_id, claude_config_dir(&store_dir));

    let result = check(&store_dir, &records, &host, false);

    assert_eq!(
        result,
        (
            vec![closed(0, Kind::ConversationGone, session_id)],
            vec!["%1".to_owned()]
        ),
    );
}

#[rstest]
#[case::running_session(
    Some(CLAUDE_ID),
    vec![claude_record(CLAUDE_ID, SessionStatus::Running)]
)]
#[case::paused_codex_session(
    Some(CLAUDE_ID),
    vec![record(CLAUDE_ID, SessionStatus::Paused, "%1", None)]
)]
#[case::codex_id_recorded_as_claude(
    Some(CODEX_ID),
    vec![claude_record(CODEX_ID, SessionStatus::Paused)]
)]
#[case::codex_session_with_no_record(Some(CODEX_ID), vec![])]
#[case::another_live_session_of_the_pane(
    Some(CLAUDE_ID),
    vec![
        claude_record(CLAUDE_ID, SessionStatus::Paused),
        claude_record(OTHER_CLAUDE_ID, SessionStatus::Running),
    ]
)]
fn keeps_a_pane_of_another_session_without_a_conversation(
    store_dir: TempDir,
    #[case] session_id: Option<&str>,
    #[case] records: Vec<Session>,
) {
    let host = host_with_config_dir(session_id, claude_config_dir(&store_dir));

    let result = check(&store_dir, &records, &host, false);

    assert_eq!(result, (vec![], vec![]));
}

fn write_conversation(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("conversation directory");
    fs::write(path, "").expect("conversation");
}

fn in_another_project(config_dir: &Path, _record: &mut Session) {
    write_conversation(&config_dir.join(format!("projects/-fixture-moved/{CLAUDE_ID}.jsonl")));
}

fn at_the_recorded_path(config_dir: &Path, record: &mut Session) {
    let path = config_dir.join("elsewhere.jsonl");
    write_conversation(&path);
    record.transcript_path = Some(path);
}

fn without_projects(config_dir: &Path, _record: &mut Session) {
    fs::remove_dir_all(config_dir.join("projects")).expect("remove projects");
}

fn with_an_unreadable_project(config_dir: &Path, _record: &mut Session) {
    // A symlink loop fails with an error other than "not found", even for root.
    symlink("loop", config_dir.join("projects/loop")).expect("symlink loop");
}

#[rstest]
#[case::in_another_project(in_another_project)]
#[case::at_the_recorded_path(at_the_recorded_path)]
#[case::without_projects(without_projects)]
#[case::with_an_unreadable_project(with_an_unreadable_project)]
fn keeps_a_pane_whose_conversation_may_exist(
    store_dir: TempDir,
    #[case] arrange: fn(&Path, &mut Session),
) {
    let config_dir = claude_config_dir(&store_dir);
    let mut session = claude_record(CLAUDE_ID, SessionStatus::Paused);
    arrange(&config_dir, &mut session);
    let host = host_with_config_dir(Some(CLAUDE_ID), config_dir);

    let result = check(&store_dir, &[session], &host, false);

    assert_eq!(result, (vec![], vec![]));
}

#[rstest]
fn keeps_a_pane_another_paused_session_can_be_resumed_in(store_dir: TempDir) {
    let config_dir = claude_config_dir(&store_dir);
    write_conversation(
        &config_dir.join(format!("projects/-fixture-other/{OTHER_CLAUDE_ID}.jsonl")),
    );
    let records = [
        claude_record(CLAUDE_ID, SessionStatus::Paused),
        claude_record(OTHER_CLAUDE_ID, SessionStatus::Paused),
    ];
    let host = host_with_config_dir(Some(CLAUDE_ID), config_dir);

    let result = check(&store_dir, &records, &host, false);

    assert_eq!(result, (vec![], vec![]));
}

#[rstest]
fn keeps_a_pane_of_a_session_with_no_record_whose_conversation_exists(store_dir: TempDir) {
    let config_dir = claude_config_dir(&store_dir);
    write_conversation(&config_dir.join(format!("projects/-fixture-other/{CLAUDE_ID}.jsonl")));
    let host = host_with_config_dir(Some(CLAUDE_ID), config_dir);

    let result = check(&store_dir, &[], &host, false);

    assert_eq!(result, (vec![], vec![]));
}

fn edit_pane(world: &mut World, edit: impl FnOnce(&mut PaneState)) {
    world.panes.entry("%1".to_owned()).and_modify(edit);
}

fn view(world: &mut World) {
    edit_pane(world, |pane| pane.viewed = true);
}

fn die(world: &mut World) {
    edit_pane(world, |pane| pane.dead = true);
}

fn type_recently(world: &mut World) {
    world.last_input = Some(now() - MIN_IDLE + TimeDelta::seconds(1));
}

fn start_recently(world: &mut World) {
    world.started_at = Some(now() - MIN_IDLE + TimeDelta::seconds(1));
}

fn run_a_command(world: &mut World) {
    if let Some(processes) = &mut world.processes {
        processes.push((7102, process(SHELL, &["sleep", "60"])));
    }
}

fn hide_processes(world: &mut World) {
    world.processes = None;
}

fn hide_a_process(world: &mut World) {
    if let Some(processes) = &mut world.processes {
        processes.push((7102, None));
    }
}

fn run_something_else_than_a_shell(world: &mut World) {
    world.processes = Some(vec![(SHELL, process(1, &["nvim"]))]);
}

fn use_sqlite(world: &mut World) {
    if let Some(processes) = &mut world.processes {
        processes.push((7102, process(SHELL, &["sqlite3", "fixture.db"])));
    }
}

fn query_history_outside_the_shell(world: &mut World) {
    if let Some(processes) = &mut world.processes {
        processes.push((7102, process(7999, &["sqlite3", "-batch", "-noheader"])));
    }
}

fn list_no_process(world: &mut World) {
    world.processes = Some(vec![]);
}

fn hide_start_time(world: &mut World) {
    world.started_at = None;
}

fn hide_last_input(world: &mut World) {
    world.last_input = None;
}

fn respawn(world: &mut World) {
    edit_pane(world, |pane| pane.pid = Some(7200));
    world.processes = Some(vec![(7200, process(1, &["-zsh"]))]);
}

#[rstest]
#[case::viewed(view)]
#[case::dead(die)]
#[case::recent_input(type_recently)]
#[case::recent_shell(start_recently)]
#[case::running_a_command(run_a_command)]
#[case::unlistable_processes(hide_processes)]
#[case::unreadable_process(hide_a_process)]
#[case::not_a_shell(run_something_else_than_a_shell)]
#[case::interactive_sqlite(use_sqlite)]
#[case::history_query_of_another_process(query_history_outside_the_shell)]
#[case::shell_not_listed(list_no_process)]
#[case::unknown_shell_start(hide_start_time)]
#[case::unknown_last_input(hide_last_input)]
fn keeps_a_pane_in_use(store_dir: TempDir, #[case] change: fn(&mut World)) {
    let mut world = idle(None);
    change(&mut world);

    let result = check(&store_dir, &[], &FakeHost::new(world), false);

    assert_eq!(result, (vec![], vec![]));
}

#[rstest]
#[case::viewed(view)]
#[case::recent_input(type_recently)]
#[case::running_a_command(run_a_command)]
#[case::respawned(respawn)]
fn keeps_a_pane_taken_into_use_before_closing(store_dir: TempDir, #[case] change: fn(&mut World)) {
    let mut host = FakeHost::new(idle(None));
    change(&mut host.later);

    let result = check(&store_dir, &[], &host, false);

    assert_eq!(result, (vec![], vec![]));
}

#[rstest]
fn closes_a_shell_with_only_its_history_query(store_dir: TempDir) {
    let mut world = idle(None);
    if let Some(processes) = &mut world.processes {
        processes.push((7102, process(SHELL, &["sqlite3", "-batch", "-noheader"])));
    }

    let result = check(&store_dir, &[], &FakeHost::new(world), false);

    assert_eq!(
        result,
        (
            vec![closed(0, Kind::NoSession, None)],
            vec!["%1".to_owned()]
        ),
    );
}

#[rstest]
fn a_dry_run_reports_without_closing(store_dir: TempDir) {
    let result = check(&store_dir, &[], &FakeHost::new(idle(None)), true);

    assert_eq!(result, (vec![closed(0, Kind::NoSession, None)], vec![]));
}

#[rstest]
fn closes_the_other_panes_when_one_cannot_be_closed(store_dir: TempDir) {
    let mut world = idle(None);
    world.panes.insert("%2".to_owned(), pane(1, None));
    let host = FakeHost {
        unkillable: Some("%1"),
        ..FakeHost::new(world)
    };

    let result = check(&store_dir, &[], &host, false);

    assert_eq!(
        result,
        (
            vec![closed(1, Kind::NoSession, None)],
            vec!["%2".to_owned()]
        ),
    );
}

#[rstest]
fn closes_nothing_when_a_session_record_cannot_be_read(store_dir: TempDir) {
    save_session_to(store_dir.path(), &deferred_stop_delegate()).expect("save session");
    rusqlite::Connection::open(store_dir.path().join("sessions.db"))
        .expect("open database")
        .execute("UPDATE sessions SET data = '{}'", [])
        .expect("break record");
    let host = FakeHost::new(idle(None));

    let result = close(store_dir.path(), &host, now(), false).map_err(|error| error.to_string());

    assert_eq!(
        (result, host.killed.into_inner()),
        (Err("a session record cannot be read".to_owned()), vec![]),
    );
}

#[rstest]
fn closes_nothing_when_the_panes_cannot_be_listed(store_dir: TempDir) {
    let host = FakeHost {
        unlistable: true,
        ..FakeHost::new(idle(None))
    };

    let result = close(store_dir.path(), &host, now(), false).map_err(|error| error.to_string());

    assert_eq!(
        (result, host.killed.into_inner()),
        (Err("fixture listing failure".to_owned()), vec![]),
    );
}

#[rstest]
#[case::not_yet(-1, 0, 0)]
#[case::due(0, 1, 3600)]
#[case::overdue(5, 1, 3605)]
fn looks_again_an_hour_after_a_due_check(
    #[case] secs_past_due: i64,
    #[case] expected_checks: u32,
    #[case] expected_delay_secs: i64,
) {
    let due = now();
    let mut next = due;
    let mut checks = 0;

    run_if_due(&mut next, due + TimeDelta::seconds(secs_past_due), || {
        checks += 1
    });

    assert_eq!(
        (checks, next),
        (
            expected_checks,
            due + TimeDelta::seconds(expected_delay_secs)
        ),
    );
}
