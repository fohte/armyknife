use rstest::{fixture, rstest};
use tempfile::TempDir;

use super::testing::{Behavior, FakeHost, now, paused, process, save};
use super::*;

const SESSION_ID: &str = "fixture-paused";
const PANE_ID: &str = "%7";
const SHELL: u32 = 4200;
const TTY: &str = "/dev/fixture4200";

struct Case {
    dir: TempDir,
    host: FakeHost,
}

impl Case {
    fn release(&self, dry_run: bool) -> Vec<(String, Outcome)> {
        release(self.dir.path(), &self.host, None, now(), dry_run).expect("release")
    }

    fn set_session(&self, change: impl FnOnce(&mut Session)) {
        let mut session = paused(SESSION_ID, PANE_ID);
        change(&mut session);
        save(self.dir.path(), &session);
    }

    fn set_pane(&self, change: impl FnOnce(&mut PaneState)) {
        if let Some(pane) = self.host.panes.borrow_mut().get_mut(PANE_ID) {
            change(pane);
        }
    }

    fn add_process(&self, pid: u32, info: Option<ProcessInfo>) {
        if let Some(processes) = self.host.terminals.borrow_mut().get_mut(TTY) {
            processes.push((pid, info));
        }
    }

    fn changes(&self) -> (Vec<String>, Vec<String>) {
        (
            self.host.actions.borrow().clone(),
            self.host.settings.borrow().keys().cloned().collect(),
        )
    }
}

/// A session that meets every condition.
#[fixture]
fn case() -> Case {
    let case = Case {
        dir: TempDir::new().expect("temp dir"),
        host: FakeHost::default(),
    };
    case.set_session(|_| {});
    case.host.add_shell(PANE_ID, SESSION_ID, SHELL);
    case
}

fn outcome(outcome: Outcome) -> Vec<(String, Outcome)> {
    vec![(SESSION_ID.to_string(), outcome)]
}

fn released() -> (Vec<String>, Vec<String>) {
    (
        vec![format!("keep {PANE_ID}"), format!("hang up {SHELL}")],
        vec![PANE_ID.to_string()],
    )
}

fn histdb(case: &Case, parent: u32, args: &[&str]) {
    let argv: Vec<&str> = ["sqlite3"].iter().chain(args).copied().collect();
    case.add_process(4300, process(parent, &argv));
}

#[rstest]
#[case::idle_shell(|_: &Case| {})]
#[case::history_plugin(|case: &Case| histdb(case, SHELL, &["-batch", "-noheader"]))]
fn releases_the_pane_of_an_idle_shell(case: Case, #[case] arrange: fn(&Case)) {
    arrange(&case);

    let outcomes = case.release(false);

    assert_eq!(
        (outcomes, case.changes(), case.host.used_ptys()),
        (outcome(Outcome::Released), released(), 0),
    );
}

#[rstest]
#[case::record_too_new(
    |case: &Case| case.set_session(|session| session.updated_at = now() - TimeDelta::seconds(59)),
    Outcome::TooNew(now() + TimeDelta::seconds(1))
)]
#[case::shell_too_new(
    |case: &Case| case.host.shell_started_at.set(Some(now() - TimeDelta::seconds(59))),
    Outcome::TooNew(now() + TimeDelta::seconds(1))
)]
#[case::no_pane_recorded(
    |case: &Case| case.set_session(|session| session.tmux_info = None),
    Outcome::Settled
)]
#[case::pane_gone(|case: &Case| case.host.panes.borrow_mut().clear(), Outcome::Settled)]
#[case::pane_dead(|case: &Case| case.set_pane(|pane| pane.dead = true), Outcome::Settled)]
#[case::pane_of_another_session(
    |case: &Case| case.set_pane(|pane| pane.session_id = Some("fixture-other".to_string())),
    Outcome::Settled
)]
#[case::pane_viewed(|case: &Case| case.host.set_viewed(PANE_ID), Outcome::Kept)]
#[case::viewed_after_the_first_look(
    |case: &Case| case.host.viewed_from_listing.set(Some(2)),
    Outcome::Kept
)]
#[case::pane_runs_no_shell(
    |case: &Case| {
        case.host
            .terminals
            .borrow_mut()
            .insert(TTY.to_string(), vec![(SHELL, process(1, &["claude"]))]);
    },
    Outcome::Kept
)]
#[case::other_process(
    |case: &Case| case.add_process(4300, process(SHELL, &["vim"])),
    Outcome::Kept
)]
#[case::nested_shell(
    |case: &Case| case.add_process(4300, process(SHELL, &["zsh"])),
    Outcome::Kept
)]
#[case::other_sqlite3(|case: &Case| histdb(case, SHELL, &["history.db"]), Outcome::Kept)]
#[case::sqlite3_of_another_shell(
    |case: &Case| histdb(case, 1, &["-batch", "-noheader"]),
    Outcome::Kept
)]
#[case::unreadable_process(|case: &Case| case.add_process(4300, None), Outcome::Kept)]
#[case::processes_cannot_be_listed(
    |case: &Case| case.host.terminals.borrow_mut().clear(),
    Outcome::Settled
)]
#[case::shell_not_listed(
    |case: &Case| {
        case.host
            .terminals
            .borrow_mut()
            .insert(TTY.to_string(), vec![]);
    },
    Outcome::Kept
)]
#[case::paused_before_the_update(
    |case: &Case| {
        rusqlite::Connection::open(case.dir.path().join("sessions.db"))
            .and_then(|connection| {
                connection.execute(
                    "INSERT INTO agent_pane_release_exemption (session_id) VALUES (?1)",
                    [SESSION_ID],
                )
            })
            .expect("exempt the session");
    },
    Outcome::Settled
)]
fn changes_nothing_unless_every_condition_holds(
    case: Case,
    #[case] arrange: fn(&Case),
    #[case] expected: Outcome,
) {
    arrange(&case);

    let outcomes = case.release(false);

    assert_eq!(
        (outcomes, case.changes()),
        (outcome(expected), (vec![], vec![])),
    );
}

#[rstest]
fn leaves_a_session_that_is_not_paused(case: Case) {
    case.set_session(|session| session.status = SessionStatus::Stopped);

    let outcomes = release(
        case.dir.path(),
        &case.host,
        Some(&[SESSION_ID.to_string()]),
        now(),
        false,
    )
    .expect("release");

    assert_eq!(
        (outcomes, case.changes()),
        (outcome(Outcome::Settled), (vec![], vec![])),
    );
}

#[rstest]
#[case::shell_ignores_hangup(Behavior::ShellIgnoresHangup, &["keep", "hang up"], &[PANE_ID])]
#[case::signal_fails(Behavior::SignalFails, &["keep"], &[PANE_ID])]
#[case::wait_fails(Behavior::WaitFails, &["keep", "hang up"], &[PANE_ID])]
#[case::setting_fails(Behavior::SettingFails, &["unset"], &[])]
#[case::respawned_before_hangup(
    Behavior::PaneRespawnedBeforeHangup,
    &["keep", "hang up", "unset"],
    &[]
)]
#[case::respawned_before_setting(Behavior::PaneRespawnedBeforeSetting, &[], &[])]
fn leaves_settings_only_on_a_shell_that_can_still_exit(
    mut case: Case,
    #[case] behavior: Behavior,
    #[case] actions: &[&str],
    #[case] settings: &[&str],
) {
    case.host.behavior = behavior;

    let outcomes = case.release(false);

    let actions = actions
        .iter()
        .map(|action| match *action {
            "hang up" => format!("{action} {SHELL}"),
            _ => format!("{action} {PANE_ID}"),
        })
        .collect();
    let settings = settings.iter().map(|pane| pane.to_string()).collect();
    assert_eq!(
        (outcomes, case.changes()),
        (outcome(Outcome::Kept), (actions, settings)),
    );
}

#[rstest]
fn holds_the_wake_lock_while_ending_the_shell(mut case: Case) {
    case.host.database = Some(case.dir.path().join("sessions.db"));

    case.release(false);

    assert_eq!(
        case.host.locks_at_hang_up.take(),
        vec![format!("wake-lock:{SESSION_ID}")],
    );
}

#[rstest]
fn keeps_the_settings_while_tmux_has_yet_to_mark_the_pane_dead(mut case: Case) {
    case.host.behavior = Behavior::ShellExitsBeforeTmuxMarksPane;

    let outcomes = case.release(false);

    assert_eq!(
        (outcomes, case.changes()),
        (outcome(Outcome::Released), released()),
    );
}

#[rstest]
fn dry_run_changes_nothing(case: Case) {
    let outcomes = case.release(true);

    assert_eq!(
        (outcomes, case.changes()),
        (outcome(Outcome::Released), (vec![], vec![])),
    );
}

#[rstest]
fn ptys_in_use_do_not_grow_as_sessions_pause(case: Case) {
    let used: Vec<usize> = (0..3)
        .map(|index| {
            let session_id = format!("fixture-{index}");
            let pane_id = format!("%{index}");
            save(case.dir.path(), &paused(&session_id, &pane_id));
            case.host.add_shell(&pane_id, &session_id, 5000 + index);
            case.release(false);
            case.host.used_ptys()
        })
        .collect();

    assert_eq!(used, vec![0, 0, 0]);
}

#[rstest]
fn lists_each_server_once_for_the_first_look(case: Case) {
    case.host.set_viewed(PANE_ID);
    save(case.dir.path(), &paused("fixture-second", "%8"));
    case.host.add_shell("%8", "fixture-second", 4400);
    case.host.set_viewed("%8");

    case.release(false);

    assert_eq!(case.host.listings.get(), 1);
}
