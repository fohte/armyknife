use std::cell::RefCell;
use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

use indoc::indoc;
use rstest::rstest;
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::commands::agent::test_support::deferred_stop_delegate;

/// A server that detached from `paused`, its worker, and another session's process.
const PROCESSES: &str = indoc! {"
    20 1 20 node
    21 20 20 node
    30 1 30 node
"};

const CWDS: &str = indoc! {"
    p20
    n/sample/project
    p21
    n/sample/project
    p30
    n/sample/project
"};

struct FakeHost {
    processes: &'static str,
    environments: Vec<(u32, &'static str)>,
    tcp: &'static str,
    unix: &'static str,
    cwds: &'static str,
    failing: Option<&'static str>,
    /// Runs when the Unix sockets are listed, which is after the record is read.
    on_listing: Option<Box<dyn Fn()>>,
    listings: RefCell<Vec<&'static str>>,
    /// The processes whose start was read after a listing.
    late_starts: RefCell<Vec<u32>>,
    terminated: RefCell<Vec<u32>>,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self {
            processes: PROCESSES,
            environments: vec![(20, "paused"), (30, "running")],
            tcp: "",
            unix: "",
            cwds: CWDS,
            failing: None,
            on_listing: None,
            listings: RefCell::default(),
            late_starts: RefCell::default(),
            terminated: RefCell::default(),
        }
    }
}

impl Host for FakeHost {
    fn snapshot(&self) -> Option<ProcessSnapshot> {
        (self.failing != Some("processes"))
            .then(|| ProcessSnapshot::from_ps_outputs_with_groups(self.processes, ""))
    }

    fn owners(
        &self,
        _snapshot: &ProcessSnapshot,
        owner_of: &mut dyn FnMut(Vec<String>) -> Result<Option<String>>,
    ) -> Result<HashMap<u32, String>> {
        let mut owners = HashMap::new();
        for &(pid, sessions) in &self.environments {
            if let Some(owner) = owner_of(sessions.split(',').map(str::to_string).collect())? {
                owners.insert(pid, owner);
            }
        }
        Ok(owners)
    }

    fn lsof(&self, command: Command) -> io::Result<Output> {
        let has = |arg: &str| command.get_args().any(|found| found == arg);
        let (kind, stdout) = if has("-iTCP") {
            ("tcp", self.tcp)
        } else if has("-U") {
            if let Some(on_listing) = &self.on_listing {
                on_listing();
            }
            ("unix", self.unix)
        } else {
            ("cwd", self.cwds)
        };
        self.listings.borrow_mut().push(kind);
        Ok(Output {
            status: ExitStatus::from_raw(if self.failing == Some(kind) {
                2 << 8
            } else {
                0
            }),
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }

    fn home_dir(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/sample/home"))
    }

    fn start_info(&self, pid: u32) -> Option<ProcessStartInfo> {
        if !self.listings.borrow().is_empty() {
            self.late_starts.borrow_mut().push(pid);
        }
        Some(ProcessStartInfo {
            token: format!("start-{pid}"),
            started_at: DateTime::UNIX_EPOCH,
        })
    }

    fn terminate(&self, pid: u32, start_token: &str) -> io::Result<bool> {
        assert_eq!(start_token, format!("start-{pid}"));
        self.terminated.borrow_mut().push(pid);
        Ok(true)
    }
}

fn now() -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + TimeDelta::days(1)
}

fn save(sessions_dir: &Path, session_id: &str, status: SessionStatus, age: TimeDelta) {
    let session = Session {
        session_id: session_id.to_string(),
        status,
        updated_at: now() - age,
        ..deferred_stop_delegate()
    };
    store::save_session_to(sessions_dir, &session).expect("save session");
}

/// A store with a session paused long ago and a running one.
fn sessions() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    save(
        dir.path(),
        "paused",
        SessionStatus::Paused,
        TimeDelta::hours(1),
    );
    save(
        dir.path(),
        "running",
        SessionStatus::Running,
        TimeDelta::hours(1),
    );
    dir
}

fn run(host: &FakeHost, sessions_dir: &Path, dry_run: bool, asked: &mut Asked) -> Vec<Outcome> {
    Pass {
        host,
        sessions_dir,
        crit_sessions_dir: &sessions_dir.join("crit"),
        dry_run,
        now: now(),
    }
    .run(None, asked)
    .expect("run")
    .into_values()
    .collect()
}

#[rstest]
#[case::server_and_its_worker(FakeHost::default(), Outcome::Done, &[20, 21], &["tcp", "unix", "cwd"])]
#[case::nothing_to_end(
    FakeHost { environments: vec![(30, "running")], ..FakeHost::default() },
    Outcome::Done,
    &[],
    &[],
)]
#[case::server_of_a_running_session_within_the_paused_one(
    FakeHost { environments: vec![(20, "paused,running")], ..FakeHost::default() },
    Outcome::Done,
    &[],
    &[],
)]
#[case::server_in_use(
    FakeHost {
        tcp: indoc! {"
            p21
            n127.0.0.1:3000
            n127.0.0.1:3000->127.0.0.1:51000
        "},
        ..FakeHost::default()
    },
    Outcome::InUse,
    &[],
    &["tcp"],
)]
#[case::worker_connected_from_outside(
    FakeHost {
        processes: indoc! {"
            20 1 20 node
            21 20 20 node
            22 1 22 node
        "},
        environments: vec![(20, "paused"), (22, "paused")],
        unix: indoc! {"
            p21
            f3
            d0xa1
            n/sample/socket
            p30
            f4
            d0xb1
            n->0xa1
        "},
        cwds: indoc! {"
            p20
            n/sample/project
            p21
            n/sample/project
            p22
            n/sample/project
        "},
        ..FakeHost::default()
    },
    Outcome::InUse,
    &[22],
    &["tcp", "unix", "cwd"],
)]
#[case::worker_in_the_home_directory(
    FakeHost {
        cwds: indoc! {"
            p20
            n/sample/project
            p21
            n/sample/home
        "},
        ..FakeHost::default()
    },
    Outcome::Done,
    &[],
    &["tcp", "unix", "cwd"],
)]
#[case::server_in_the_root_directory(
    FakeHost {
        cwds: indoc! {"
            p20
            n/
            p21
            n/sample/project
        "},
        ..FakeHost::default()
    },
    Outcome::Done,
    &[],
    &["tcp", "unix", "cwd"],
)]
#[case::server_with_an_unknown_directory(
    FakeHost {
        cwds: indoc! {"
            p21
            n/sample/project
        "},
        ..FakeHost::default()
    },
    Outcome::Done,
    &[21],
    &["tcp", "unix", "cwd"],
)]
#[case::connections_not_listed(
    FakeHost { failing: Some("tcp"), ..FakeHost::default() },
    Outcome::Failed,
    &[],
    &["tcp"],
)]
#[case::sockets_not_listed(
    FakeHost { failing: Some("unix"), ..FakeHost::default() },
    Outcome::Failed,
    &[],
    &["tcp", "unix"],
)]
#[case::directories_not_listed(
    FakeHost { failing: Some("cwd"), ..FakeHost::default() },
    Outcome::Failed,
    &[],
    &["tcp", "unix", "cwd"],
)]
fn ends_what_a_paused_session_left(
    #[case] host: FakeHost,
    #[case] outcome: Outcome,
    #[case] terminated: &[u32],
    #[case] listings: &[&str],
) {
    let dir = sessions();

    let outcomes = run(&host, dir.path(), false, &mut Asked::default());

    assert_eq!(
        (
            outcomes,
            host.terminated.into_inner(),
            host.listings.into_inner()
        ),
        (vec![outcome], terminated.to_vec(), listings.to_vec()),
    );
}

#[rstest]
fn dry_run_ends_nothing() {
    let dir = sessions();
    let host = FakeHost::default();
    let mut asked = Asked::default();

    run(&host, dir.path(), true, &mut asked);

    assert_eq!(
        (host.terminated.into_inner(), asked),
        (vec![], Asked::default())
    );
}

#[rstest]
fn reads_every_start_before_the_first_listing() {
    let dir = sessions();
    save(
        dir.path(),
        "also-paused",
        SessionStatus::Paused,
        TimeDelta::hours(1),
    );
    let host = FakeHost {
        environments: vec![(20, "paused"), (30, "also-paused")],
        ..FakeHost::default()
    };

    run(&host, dir.path(), false, &mut Asked::default());

    assert_eq!(host.late_starts.into_inner(), Vec::<u32>::new());
}

#[rstest]
fn asks_each_process_once() {
    let dir = sessions();
    let host = FakeHost::default();
    let mut asked = Asked::default();

    run(&host, dir.path(), false, &mut asked);
    run(&host, dir.path(), false, &mut asked);

    assert_eq!(host.terminated.into_inner(), vec![20, 21]);
}

#[rstest]
fn waits_until_the_record_has_been_quiet() {
    let dir = sessions();
    save(
        dir.path(),
        "paused",
        SessionStatus::Paused,
        TimeDelta::seconds(10),
    );
    let host = FakeHost::default();

    let outcomes = run(&host, dir.path(), false, &mut Asked::default());

    assert_eq!(
        (outcomes, host.terminated.into_inner()),
        (
            vec![Outcome::TooNew(now() + TimeDelta::seconds(50))],
            vec![]
        ),
    );
}

#[rstest]
#[case::resumed(SessionStatus::Running, Outcome::Done)]
#[case::changed_while_paused(SessionStatus::Paused, Outcome::TooNew(now() + QUIET))]
fn ends_nothing_of_a_record_that_changed(#[case] status: SessionStatus, #[case] expected: Outcome) {
    let dir = sessions();
    let sessions_dir = dir.path().to_path_buf();
    let host = FakeHost {
        on_listing: Some(Box::new(move || {
            save(&sessions_dir, "paused", status, TimeDelta::zero());
        })),
        ..FakeHost::default()
    };

    let outcomes = run(&host, dir.path(), false, &mut Asked::default());

    assert_eq!(
        (outcomes, host.terminated.into_inner()),
        (vec![expected], vec![]),
    );
}

#[rstest]
fn finds_the_daemon_serving_the_session() {
    let dir = sessions();
    let crit_dir = dir.path().join("crit");
    fs::create_dir_all(&crit_dir).expect("create crit dir");
    // This process stands in for a live daemon.
    let pid = std::process::id();
    fs::write(
        crit_dir.join("fixture.json"),
        json!({ "pid": pid, "port": 41001 }).to_string(),
    )
    .expect("write daemon registration");
    let session = Session {
        session_id: "paused".to_string(),
        crit_urls: vec!["http://127.0.0.1:41001/review".to_string()],
        ..deferred_stop_delegate()
    };

    let serving = serving_crit_pids(&crit_dir, &session).expect("serving");

    assert_eq!(serving, HashSet::from([pid]));
}

#[rstest]
fn fails_when_the_processes_cannot_be_listed() {
    let dir = sessions();
    let host = FakeHost {
        failing: Some("processes"),
        ..FakeHost::default()
    };

    let result = Pass {
        host: &host,
        sessions_dir: dir.path(),
        crit_sessions_dir: &dir.path().join("crit"),
        dry_run: false,
        now: now(),
    }
    .run(None, &mut Asked::default());

    assert_eq!(result.ok(), None);
}

#[rstest]
#[case::client_outside(
    indoc! {"
        p20
        d0xa
        n/s
        p30
        d0xb
        n->0xa
    "},
    &[20],
)]
#[case::client_in_the_session(
    indoc! {"
        p20
        d0xa
        n/s
        p21
        d0xb
        n->0xa
    "},
    &[],
)]
#[case::session_is_the_client(
    indoc! {"
        p20
        d0xa
        n->0xb
        p30
        d0xb
        n/s
    "},
    &[],
)]
#[case::socket_pair_with_a_parent(
    indoc! {"
        p20
        d0xa
        n->0xb
        p30
        d0xb
        n->0xa
    "},
    &[],
)]
#[case::disconnected(
    indoc! {"
        p20
        d0xa
        n/s
        p30
        d0xb
        n/s
    "},
    &[],
)]
#[case::address_of_the_previous_file(
    indoc! {"
        p20
        f3
        d0xa
        f4
        n/s
        p30
        d0xb
        n->0xa
    "},
    &[],
)]
fn finds_members_connected_from_outside(#[case] output: &str, #[case] expected: &[u32]) {
    let members = HashSet::from([20, 21]);

    let found = connected_from_outside(output, &members);

    assert_eq!(found, expected.iter().copied().collect());
}

#[rstest]
#[case::most_specific_id_wins(&["paused", "running"], Some("paused"))]
#[case::running_session_keeps_its_process(&["running", "paused"], Some("running"))]
#[case::unknown_id_falls_through(&["unknown", "paused"], Some("paused"))]
#[case::invalid_id_falls_through(&["../invalid", "paused"], Some("paused"))]
#[case::rewound_id_names_the_session_that_replaced_it(&["rewound"], Some("paused"))]
fn names_the_session_that_started_a_process(#[case] ids: &[&str], #[case] owner: Option<&str>) {
    let dir = sessions();
    let session = |session_id: &str, status| Session {
        session_id: session_id.to_string(),
        status,
        ..deferred_stop_delegate()
    };
    store::save_rewind_sessions(
        dir.path(),
        &session("rewound", SessionStatus::Ended),
        &session("paused", SessionStatus::Paused),
    )
    .expect("rewind session");
    let statuses = store::all_session_statuses_from(dir.path()).expect("statuses");
    let ids = ids.iter().map(|id| id.to_string()).collect();

    let found =
        first_known_session(dir.path(), &statuses, &mut HashMap::new(), ids).expect("session");

    assert_eq!(found.as_deref(), owner);
}

#[rstest]
#[case::running_session_wins(&["paused", "running"], Some("running"))]
#[case::first_of_paused_and_ended(&["paused", "ended"], Some("paused"))]
#[case::first_of_ended_and_paused(&["ended", "paused"], Some("ended"))]
#[case::unknown_id_falls_through(&["unknown", "paused"], Some("paused"))]
fn names_the_session_a_process_is_ended_with(#[case] ids: &[&str], #[case] owner: Option<&str>) {
    let dir = sessions();
    save(
        dir.path(),
        "ended",
        SessionStatus::Ended,
        TimeDelta::hours(1),
    );
    let statuses = store::all_session_statuses_from(dir.path()).expect("statuses");
    let ids = ids.iter().map(|id| id.to_string()).collect();

    let found = live_or_first_known_session(dir.path(), &statuses, &mut HashMap::new(), ids)
        .expect("session");

    assert_eq!(found.as_deref(), owner);
}
