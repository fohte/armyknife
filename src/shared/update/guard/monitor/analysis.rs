use super::super::{ObservedFailureRecord, ObservedFailureRecordKind};
use crate::shared::run_journal::{JournalEvent, RunJournalEntry};
use crate::shared::update::judgment::{ObservedFailure, ObservedFailureKind, RollbackTrigger};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ActiveRun {
    pub(super) pid: u32,
    pub(super) command: String,
    pub(super) started_at_ms: u128,
    pub(super) process_start_time: Option<String>,
}

pub(super) fn active_runs(entries: &[RunJournalEntry], bad_version: &str) -> Vec<ActiveRun> {
    let mut runs = Vec::<(ActiveRun, bool)>::new();
    for entry in entries.iter().filter(|entry| entry.version == bad_version) {
        match entry.event {
            JournalEvent::Start => runs.push((
                ActiveRun {
                    pid: entry.pid,
                    command: entry.command.clone(),
                    started_at_ms: entry.timestamp_ms,
                    process_start_time: entry.process_start_time.clone(),
                },
                false,
            )),
            JournalEvent::Finish | JournalEvent::Handoff => {
                if let Some((_, terminal)) = runs.iter_mut().rev().find(|(run, terminal)| {
                    !*terminal
                        && run.pid == entry.pid
                        && run.command == entry.command
                        && run.started_at_ms <= entry.timestamp_ms
                        && run.process_start_time == entry.process_start_time
                }) {
                    *terminal = true;
                }
            }
        }
    }
    runs.into_iter()
        .filter_map(|(run, terminal)| (!terminal).then_some(run))
        .collect()
}

pub(super) fn failure_for_alive_run(
    run: &ActiveRun,
    now_ms: u128,
    process_start: String,
) -> Option<ObservedFailureRecord> {
    if is_short_lived_command(&run.command)
        && now_ms.saturating_sub(run.started_at_ms) >= super::HUNG_COMMAND_TIMEOUT_MS
    {
        return Some(ObservedFailureRecord {
            pid: run.pid,
            command: run.command.clone(),
            started_at_ms: run.started_at_ms,
            timestamp_ms: now_ms,
            kind: ObservedFailureRecordKind::Hung,
            process_start_time: Some(process_start),
        });
    }
    None
}

pub(super) fn failure_for_dead_run(
    run: &ActiveRun,
    entries: &[RunJournalEntry],
    bad_version: &str,
    now_ms: u128,
) -> Option<ObservedFailureRecord> {
    let has_matching_start = entries.iter().any(|entry| {
        entry.version == bad_version
            && entry.event == JournalEvent::Start
            && entry.pid == run.pid
            && entry.command == run.command
            && entry.timestamp_ms == run.started_at_ms
            && entry.process_start_time == run.process_start_time
    });
    if has_matching_start && !active_runs(entries, bad_version).contains(run) {
        return None;
    }

    Some(ObservedFailureRecord {
        pid: run.pid,
        command: run.command.clone(),
        started_at_ms: run.started_at_ms,
        timestamp_ms: now_ms,
        kind: ObservedFailureRecordKind::AbnormalExit,
        process_start_time: None,
    })
}

pub(super) fn process_matches_run(run: &ActiveRun, current_start_time: Option<&str>) -> bool {
    run.process_start_time.as_deref() == current_start_time
}

pub(super) fn is_short_lived_command(command: &str) -> bool {
    matches!(
        command,
        "agent attribution commit-msg"
            | "agent attribution pre-tool-use"
            | "agent attribution prepare-commit-msg"
            | "agent attribution reference-transaction"
            | "agent hook attribution commit-msg"
            | "agent hook attribution pre-tool-use"
            | "agent hook attribution prepare-commit-msg"
            | "agent hook attribution reference-transaction"
            | "agent bg reminder-hook"
            | "agent current"
            | "agent hook"
            | "agent hook event"
            | "completions"
    )
}

pub(super) fn hung_runs_for_trigger(
    trigger: &RollbackTrigger,
    records: &[ObservedFailureRecord],
) -> Vec<ObservedFailureRecord> {
    records
        .iter()
        .filter(|record| {
            record.command == trigger.command && record.kind == ObservedFailureRecordKind::Hung
        })
        .cloned()
        .collect()
}

pub(super) fn observations(records: &[ObservedFailureRecord]) -> Vec<ObservedFailure> {
    records
        .iter()
        .map(|record| ObservedFailure {
            pid: record.pid,
            command: record.command.clone(),
            started_at_ms: record.started_at_ms,
            timestamp_ms: record.timestamp_ms,
            kind: match record.kind {
                ObservedFailureRecordKind::AbnormalExit => ObservedFailureKind::AbnormalExit,
                ObservedFailureRecordKind::Hung => ObservedFailureKind::Hung,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};

    use super::{
        ActiveRun, failure_for_alive_run, failure_for_dead_run, hung_runs_for_trigger,
        is_short_lived_command, process_matches_run,
    };
    use crate::shared::run_journal::{JournalEvent, JournalResult, RunJournalEntry};
    use crate::shared::update::FailureReason;
    use crate::shared::update::guard::{ObservedFailureRecord, ObservedFailureRecordKind};
    use crate::shared::update::judgment::RollbackTrigger;

    fn journal_entry(
        event: JournalEvent,
        pid: u32,
        version: &str,
        command: &str,
        timestamp_ms: u128,
        process_start_time: Option<String>,
    ) -> RunJournalEntry {
        RunJournalEntry {
            schema_version: 1,
            event,
            pid,
            version: version.to_owned(),
            command: command.to_owned(),
            timestamp_ms,
            result: (event == JournalEvent::Finish).then_some(JournalResult::Error),
            exit_code: (event == JournalEvent::Finish).then_some(1),
            error_fingerprint: None,
            is_network_error: None,
            signal: None,
            process_start_time,
        }
    }

    #[fixture]
    fn active_run() -> ActiveRun {
        ActiveRun {
            pid: 19,
            command: "fixture inspect".to_owned(),
            started_at_ms: 1_000,
            process_start_time: Some("fixture-process-start".to_owned()),
        }
    }

    fn run_start_entry(run: &ActiveRun) -> RunJournalEntry {
        journal_entry(
            JournalEvent::Start,
            run.pid,
            "9.8.7",
            &run.command,
            run.started_at_ms,
            run.process_start_time.clone(),
        )
    }

    #[rstest]
    #[case::same_process(Some("fixture-process-start"), true)]
    #[case::reused_pid(Some("replacement-process-start"), false)]
    #[case::process_gone(None, false)]
    fn matches_journal_runs_to_the_recorded_process(
        #[case] current_start_time: Option<&str>,
        #[case] expected: bool,
    ) {
        let run = ActiveRun {
            pid: 19,
            command: "fixture inspect".to_owned(),
            started_at_ms: 1_000,
            process_start_time: Some("fixture-process-start".to_owned()),
        };

        assert_eq!(process_matches_run(&run, current_start_time), expected);
    }

    #[rstest]
    #[case::hook("agent hook", true)]
    #[case::reminder_hook("agent bg reminder-hook", true)]
    #[case::current_session("agent current", true)]
    #[case::attribution_pre_tool_use("agent attribution pre-tool-use", true)]
    #[case::attribution_commit_msg("agent attribution commit-msg", true)]
    #[case::attribution_prepare_commit_msg("agent attribution prepare-commit-msg", true)]
    #[case::attribution_reference_transaction("agent attribution reference-transaction", true)]
    #[case::namespaced_hook_event("agent hook event", true)]
    #[case::namespaced_attribution_pre_tool_use("agent hook attribution pre-tool-use", true)]
    #[case::namespaced_attribution_commit_msg("agent hook attribution commit-msg", true)]
    #[case::namespaced_attribution_prepare_commit_msg(
        "agent hook attribution prepare-commit-msg",
        true
    )]
    #[case::namespaced_attribution_reference_transaction(
        "agent hook attribution reference-transaction",
        true
    )]
    #[case::attribution_group("agent attribution", false)]
    #[case::completions("completions", true)]
    #[case::codex_session("agent codex", false)]
    #[case::interactive_review("ai pr-draft review", false)]
    #[case::issue_review("gh issue-agent review", false)]
    #[case::pull_request_merge("gh pr-merge", false)]
    #[case::update("update", false)]
    #[case::resident_watch("agent watch", false)]
    #[case::unknown_command("unknown command", false)]
    fn only_known_short_commands_are_checked_for_hangs(
        #[case] command: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(is_short_lived_command(command), expected);
    }

    #[rstest]
    #[case::short_command_hung(
        "agent hook",
        Some(ObservedFailureRecord {
            pid: 19,
            command: "agent hook".to_owned(),
            started_at_ms: 1_000,
            timestamp_ms: 1_000 + 30 * 60 * 1_000,
            kind: ObservedFailureRecordKind::Hung,
            process_start_time: Some("fixture-process-start".to_owned()),
        })
    )]
    #[case::long_running_command_is_not_hung("agent codex", None)]
    fn classifies_hangs_only_for_allowlisted_commands(
        #[case] command: &str,
        #[case] expected: Option<ObservedFailureRecord>,
    ) {
        let run = ActiveRun {
            pid: 19,
            command: command.to_owned(),
            started_at_ms: 1_000,
            process_start_time: Some("fixture-process-start".to_owned()),
        };

        assert_eq!(
            failure_for_alive_run(
                &run,
                1_000 + 30 * 60 * 1_000,
                "fixture-process-start".to_owned(),
            ),
            expected,
        );
    }

    #[rstest]
    #[case::finish_written(JournalEvent::Finish)]
    #[case::handoff_written(JournalEvent::Handoff)]
    fn ignores_dead_runs_with_a_terminal_journal_event(
        active_run: ActiveRun,
        #[case] terminal_event: JournalEvent,
    ) {
        let run = active_run;
        let entries = vec![
            run_start_entry(&run),
            journal_entry(
                terminal_event,
                run.pid,
                "9.8.7",
                &run.command,
                1_001,
                run.process_start_time.clone(),
            ),
        ];

        assert_eq!(failure_for_dead_run(&run, &entries, "9.8.7", 2_000), None,);
    }

    #[rstest]
    #[case::older_timestamp(19, "9.8.7", "fixture inspect", 999, Some("fixture-process-start"))]
    #[case::different_process_start_time(
        19,
        "9.8.7",
        "fixture inspect",
        1_001,
        Some("other-process-start")
    )]
    #[case::different_pid(20, "9.8.7", "fixture inspect", 1_001, Some("fixture-process-start"))]
    #[case::different_version(19, "9.8.6", "fixture inspect", 1_001, Some("fixture-process-start"))]
    #[case::different_command(19, "9.8.7", "fixture other", 1_001, Some("fixture-process-start"))]
    fn does_not_ignore_dead_runs_for_unrelated_terminal_events(
        active_run: ActiveRun,
        #[case] terminal_pid: u32,
        #[case] terminal_version: &str,
        #[case] terminal_command: &str,
        #[case] terminal_timestamp_ms: u128,
        #[case] terminal_process_start_time: Option<&str>,
    ) {
        let run = active_run;
        let entries = vec![
            run_start_entry(&run),
            journal_entry(
                JournalEvent::Finish,
                terminal_pid,
                terminal_version,
                terminal_command,
                terminal_timestamp_ms,
                terminal_process_start_time.map(str::to_owned),
            ),
        ];

        assert_eq!(
            failure_for_dead_run(&run, &entries, "9.8.7", 2_000),
            Some(ObservedFailureRecord {
                pid: run.pid,
                command: run.command.clone(),
                started_at_ms: run.started_at_ms,
                timestamp_ms: 2_000,
                kind: ObservedFailureRecordKind::AbnormalExit,
                process_start_time: None,
            }),
        );
    }

    #[rstest]
    fn records_abnormal_exit_when_no_terminal_event_exists(active_run: ActiveRun) {
        let run = active_run;
        let entries = vec![run_start_entry(&run)];

        assert_eq!(
            failure_for_dead_run(&run, &entries, "9.8.7", 2_000),
            Some(ObservedFailureRecord {
                pid: run.pid,
                command: run.command.clone(),
                started_at_ms: run.started_at_ms,
                timestamp_ms: 2_000,
                kind: ObservedFailureRecordKind::AbnormalExit,
                process_start_time: None,
            }),
        );
    }

    #[rstest]
    #[case::triggered_hang(
        FailureReason::Hung,
        vec![ObservedFailureRecord {
            pid: 17,
            command: "agent hook".to_owned(),
            started_at_ms: 100,
            timestamp_ms: 31 * 60 * 1_000,
            kind: ObservedFailureRecordKind::Hung,
            process_start_time: Some("hook-process-start".to_owned()),
        }]
    )]
    #[case::later_panic_still_stops_earlier_hang(
        FailureReason::Panic,
        vec![ObservedFailureRecord {
            pid: 17,
            command: "agent hook".to_owned(),
            started_at_ms: 100,
            timestamp_ms: 31 * 60 * 1_000,
            kind: ObservedFailureRecordKind::Hung,
            process_start_time: Some("hook-process-start".to_owned()),
        }]
    )]
    fn selects_only_hung_runs_for_the_triggering_command(
        #[case] reason: FailureReason,
        #[case] expected: Vec<ObservedFailureRecord>,
    ) {
        let records = vec![
            ObservedFailureRecord {
                pid: 17,
                command: "agent hook".to_owned(),
                started_at_ms: 100,
                timestamp_ms: 31 * 60 * 1_000,
                kind: ObservedFailureRecordKind::Hung,
                process_start_time: Some("hook-process-start".to_owned()),
            },
            ObservedFailureRecord {
                pid: 18,
                command: "agent codex".to_owned(),
                started_at_ms: 100,
                timestamp_ms: 31 * 60 * 1_000,
                kind: ObservedFailureRecordKind::Hung,
                process_start_time: Some("codex-process-start".to_owned()),
            },
            ObservedFailureRecord {
                pid: 19,
                command: "agent hook".to_owned(),
                started_at_ms: 200,
                timestamp_ms: 31 * 60 * 1_000,
                kind: ObservedFailureRecordKind::AbnormalExit,
                process_start_time: None,
            },
        ];
        let trigger = RollbackTrigger {
            command: "agent hook".to_owned(),
            consecutive_failures: 3,
            reason,
            error_fingerprint: None,
        };

        assert_eq!(hung_runs_for_trigger(&trigger, &records), expected);
    }
}
