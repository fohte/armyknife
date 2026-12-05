use std::collections::{BTreeMap, BTreeSet};

use crate::shared::run_journal::{JournalEvent, JournalResult, RunJournalEntry};

pub const FAILURE_LIMIT: u32 = 3;
pub type PreviousVersionErrors = BTreeSet<(String, String)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservedFailureKind {
    AbnormalExit,
    Hung,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedFailure {
    pub pid: u32,
    pub command: String,
    pub started_at_ms: u128,
    pub timestamp_ms: u128,
    pub kind: ObservedFailureKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureReason {
    Panic,
    NewError,
    AbnormalExit,
    Hung,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RollbackTrigger {
    pub command: String,
    pub consecutive_failures: u32,
    pub reason: FailureReason,
    pub error_fingerprint: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RollbackJudgment {
    pub consecutive_failures: BTreeMap<String, u32>,
    pub trigger: Option<RollbackTrigger>,
}

enum TimelineItem<'a> {
    Record(&'a RunJournalEntry, usize),
    Observation(&'a ObservedFailure, usize),
}

impl TimelineItem<'_> {
    fn sort_key(&self) -> (u128, u8, usize) {
        match self {
            Self::Record(entry, index) => (entry.timestamp_ms, 0, *index),
            Self::Observation(observation, index) => (observation.timestamp_ms, 1, *index),
        }
    }
}

struct ActiveRun {
    pid: u32,
    version: String,
    command: String,
    started_at_ms: u128,
    terminal: bool,
}

/// Evaluates release journal records without reading process, clock, or filesystem state.
pub fn judge_rollback(
    new_version: &str,
    previous_errors: &PreviousVersionErrors,
    entries: &[RunJournalEntry],
    observed_failures: &[ObservedFailure],
) -> RollbackJudgment {
    let mut timeline = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.version == new_version)
        .map(|(index, entry)| TimelineItem::Record(entry, index))
        .chain(
            observed_failures
                .iter()
                .enumerate()
                .map(|(index, observation)| TimelineItem::Observation(observation, index)),
        )
        .collect::<Vec<_>>();
    timeline.sort_by_key(|item| item.sort_key());

    let mut judgment = RollbackJudgment::default();
    let mut triggers = BTreeMap::<String, (usize, RollbackTrigger)>::new();
    let mut active_runs = Vec::<ActiveRun>::new();
    for (order, item) in timeline.into_iter().enumerate() {
        match item {
            TimelineItem::Record(entry, _) => match entry.event {
                JournalEvent::Start => active_runs.push(ActiveRun {
                    pid: entry.pid,
                    version: entry.version.clone(),
                    command: entry.command.clone(),
                    started_at_ms: entry.timestamp_ms,
                    terminal: false,
                }),
                JournalEvent::Handoff => {
                    mark_terminal(&mut active_runs, entry);
                }
                JournalEvent::Finish => {
                    mark_terminal(&mut active_runs, entry);
                    let Some(result) = entry.result else {
                        continue;
                    };
                    match result {
                        JournalResult::Ok => {
                            judgment.consecutive_failures.remove(&entry.command);
                            triggers.remove(&entry.command);
                        }
                        JournalResult::Panic => record_failure(
                            &mut judgment,
                            &mut triggers,
                            order,
                            &entry.command,
                            FailureReason::Panic,
                            entry.error_fingerprint.clone(),
                        ),
                        JournalResult::Error
                            if entry.is_network_error.unwrap_or(false)
                                || entry.error_fingerprint.as_ref().is_some_and(
                                    |fingerprint| {
                                        previous_errors
                                            .contains(&(entry.command.clone(), fingerprint.clone()))
                                    },
                                ) => {}
                        JournalResult::Error => record_failure(
                            &mut judgment,
                            &mut triggers,
                            order,
                            &entry.command,
                            FailureReason::NewError,
                            entry.error_fingerprint.clone(),
                        ),
                        JournalResult::CallerError
                        | JournalResult::Usage
                        | JournalResult::Exit
                        | JournalResult::Signal => {}
                    }
                }
            },
            TimelineItem::Observation(observation, _) => {
                let Some(active) = active_runs.iter_mut().rev().find(|run| {
                    run.pid == observation.pid
                        && run.version == new_version
                        && run.command == observation.command
                        && run.started_at_ms == observation.started_at_ms
                        && !run.terminal
                }) else {
                    continue;
                };
                active.terminal = true;
                let reason = match observation.kind {
                    ObservedFailureKind::AbnormalExit => FailureReason::AbnormalExit,
                    ObservedFailureKind::Hung => FailureReason::Hung,
                };
                record_failure(
                    &mut judgment,
                    &mut triggers,
                    order,
                    &active.command,
                    reason,
                    None,
                );
            }
        }
    }
    judgment.trigger = triggers
        .into_values()
        .min_by_key(|(order, _)| *order)
        .map(|(_, trigger)| trigger);
    judgment
}

fn mark_terminal(active_runs: &mut [ActiveRun], entry: &RunJournalEntry) {
    if let Some(active) = active_runs.iter_mut().rev().find(|run| {
        run.pid == entry.pid
            && run.version == entry.version
            && run.command == entry.command
            && !run.terminal
    }) {
        active.terminal = true;
    }
}

fn record_failure(
    judgment: &mut RollbackJudgment,
    triggers: &mut BTreeMap<String, (usize, RollbackTrigger)>,
    order: usize,
    command: &str,
    reason: FailureReason,
    error_fingerprint: Option<String>,
) {
    let count = judgment
        .consecutive_failures
        .entry(command.to_owned())
        .or_default();
    *count = count.saturating_add(1);
    if *count == FAILURE_LIMIT {
        triggers.insert(
            command.to_owned(),
            (
                order,
                RollbackTrigger {
                    command: command.to_owned(),
                    consecutive_failures: *count,
                    reason,
                    error_fingerprint,
                },
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use rstest::{fixture, rstest};

    use super::{
        FailureReason, ObservedFailure, ObservedFailureKind, PreviousVersionErrors,
        RollbackJudgment, RollbackTrigger, judge_rollback,
    };
    use crate::shared::run_journal::{JournalEvent, JournalResult, RunJournalEntry};

    #[fixture]
    fn journal() -> Vec<RunJournalEntry> {
        Vec::new()
    }

    fn judge(
        entries: &[RunJournalEntry],
        observed_failures: &[ObservedFailure],
    ) -> RollbackJudgment {
        judge_rollback(
            "9.8.7",
            &PreviousVersionErrors::new(),
            entries,
            observed_failures,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each test journal row states the persisted fields under test"
    )]
    fn entry(
        event: JournalEvent,
        version: &str,
        command: &str,
        timestamp_ms: u128,
        result: Option<JournalResult>,
        fingerprint: Option<&str>,
        is_network_error: Option<bool>,
        pid: u32,
    ) -> RunJournalEntry {
        RunJournalEntry {
            schema_version: 1,
            event,
            pid,
            version: version.to_owned(),
            command: command.to_owned(),
            timestamp_ms,
            result,
            exit_code: None,
            error_fingerprint: fingerprint.map(str::to_owned),
            is_network_error,
            signal: None,
            process_start_time: None,
        }
    }

    #[rstest]
    fn only_same_command_success_resets_its_failure_streak(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                1,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                1,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture other",
                2,
                Some(JournalResult::Ok),
                None,
                None,
                2,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                3,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                3,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                4,
                Some(JournalResult::Ok),
                None,
                None,
                4,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                5,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                5,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                6,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                6,
            ),
        ]);

        assert_eq!(
            judge(&entries, &[]),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([("fixture inspect".to_owned(), 2)]),
                trigger: None,
            },
        );
    }

    #[rstest]
    #[case::new_errors(JournalResult::Error, FailureReason::NewError, "synthetic failure")]
    #[case::panics(JournalResult::Panic, FailureReason::Panic, "panic fingerprint")]
    fn triggers_after_three_failures_for_one_command(
        journal: Vec<RunJournalEntry>,
        #[case] result: JournalResult,
        #[case] reason: FailureReason,
        #[case] fingerprint: &str,
    ) {
        let mut entries = journal;
        entries.extend((1..=3).map(|timestamp| {
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                timestamp,
                Some(result),
                Some(fingerprint),
                Some(false),
                1,
            )
        }));

        assert_eq!(
            judge(&entries, &[]),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([("fixture inspect".to_owned(), 3)]),
                trigger: Some(RollbackTrigger {
                    command: "fixture inspect".to_owned(),
                    consecutive_failures: 3,
                    reason,
                    error_fingerprint: Some(fingerprint.to_owned()),
                }),
            },
        );
    }

    #[rstest]
    fn same_command_success_clears_a_pending_trigger(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend((1..=3).map(|timestamp| {
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                timestamp,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                1,
            )
        }));
        entries.push(entry(
            JournalEvent::Finish,
            "9.8.7",
            "fixture inspect",
            4,
            Some(JournalResult::Ok),
            None,
            None,
            4,
        ));

        assert_eq!(judge(&entries, &[]), RollbackJudgment::default(),);
    }

    #[rstest]
    fn processes_entries_in_timestamp_order(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                4,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                4,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                3,
                Some(JournalResult::Ok),
                None,
                None,
                3,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                2,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                2,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                1,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                1,
            ),
        ]);

        assert_eq!(
            judge(&entries, &[]),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([("fixture inspect".to_owned(), 1)]),
                trigger: None,
            },
        );
    }

    #[rstest]
    fn preserves_journal_order_for_records_with_the_same_timestamp(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                1,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                40,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                2,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                40,
            ),
            entry(
                JournalEvent::Start,
                "9.8.7",
                "fixture inspect",
                3,
                None,
                None,
                None,
                41,
            ),
            entry(
                JournalEvent::Handoff,
                "9.8.7",
                "fixture inspect",
                4,
                None,
                None,
                None,
                41,
            ),
            entry(
                JournalEvent::Start,
                "9.8.7",
                "fixture inspect",
                4,
                None,
                None,
                None,
                41,
            ),
        ]);
        let observations = [ObservedFailure {
            pid: 41,
            command: "fixture inspect".to_owned(),
            started_at_ms: 4,
            timestamp_ms: 5,
            kind: ObservedFailureKind::Hung,
        }];

        assert_eq!(
            judge(&entries, &observations),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([("fixture inspect".to_owned(), 3)]),
                trigger: Some(RollbackTrigger {
                    command: "fixture inspect".to_owned(),
                    consecutive_failures: 3,
                    reason: FailureReason::Hung,
                    error_fingerprint: None,
                }),
            },
        );
    }

    #[rstest]
    fn reports_the_command_that_first_reaches_the_rollback_limit(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend(
            [
                (1, "zeta"),
                (2, "zeta"),
                (3, "zeta"),
                (4, "alpha"),
                (5, "alpha"),
                (6, "alpha"),
            ]
            .map(|(timestamp, command)| {
                entry(
                    JournalEvent::Finish,
                    "9.8.7",
                    command,
                    timestamp,
                    Some(JournalResult::Error),
                    Some("synthetic failure"),
                    Some(false),
                    40,
                )
            }),
        );

        assert_eq!(
            judge(&entries, &[]),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([
                    ("alpha".to_owned(), 3),
                    ("zeta".to_owned(), 3),
                ]),
                trigger: Some(RollbackTrigger {
                    command: "zeta".to_owned(),
                    consecutive_failures: 3,
                    reason: FailureReason::NewError,
                    error_fingerprint: Some("synthetic failure".to_owned()),
                }),
            },
        );
    }

    #[rstest]
    fn baseline_and_network_errors_do_not_count_or_reset(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                2,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                2,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                3,
                Some(JournalResult::Error),
                Some("baseline failure"),
                Some(false),
                3,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                4,
                Some(JournalResult::Error),
                Some("temporary failure"),
                Some(true),
                4,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                5,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                5,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture other",
                6,
                Some(JournalResult::Error),
                Some("baseline failure"),
                Some(false),
                6,
            ),
        ]);
        let previous_errors = PreviousVersionErrors::from([(
            "fixture inspect".to_owned(),
            "baseline failure".to_owned(),
        )]);

        assert_eq!(
            judge_rollback("9.8.7", &previous_errors, &entries, &[]),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([
                    ("fixture inspect".to_owned(), 2),
                    ("fixture other".to_owned(), 1),
                ]),
                trigger: None,
            },
        );
    }

    #[rstest]
    #[case::abnormal_exit(ObservedFailureKind::AbnormalExit, FailureReason::AbnormalExit)]
    #[case::hung(ObservedFailureKind::Hung, FailureReason::Hung)]
    fn accepts_observed_process_failures(
        journal: Vec<RunJournalEntry>,
        #[case] kind: ObservedFailureKind,
        #[case] reason: FailureReason,
    ) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Start,
                "9.8.7",
                "fixture inspect",
                1,
                None,
                None,
                None,
                41,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                4,
                Some(JournalResult::Panic),
                None,
                None,
                42,
            ),
            entry(
                JournalEvent::Start,
                "9.8.7",
                "fixture inspect",
                5,
                None,
                None,
                None,
                43,
            ),
        ]);
        let observations = [
            ObservedFailure {
                pid: 41,
                command: "fixture inspect".to_owned(),
                started_at_ms: 1,
                timestamp_ms: 2,
                kind,
            },
            ObservedFailure {
                pid: 43,
                command: "fixture inspect".to_owned(),
                started_at_ms: 5,
                timestamp_ms: 6,
                kind,
            },
        ];
        assert_eq!(
            judge(&entries, &observations),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([("fixture inspect".to_owned(), 3)]),
                trigger: Some(RollbackTrigger {
                    command: "fixture inspect".to_owned(),
                    consecutive_failures: 3,
                    reason,
                    error_fingerprint: None,
                }),
            },
        );
    }

    #[rstest]
    fn refreshed_successful_finish_supersedes_a_stale_abnormal_exit_observation(
        journal: Vec<RunJournalEntry>,
    ) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Start,
                "9.8.7",
                "fixture inspect",
                1,
                None,
                None,
                None,
                41,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                4,
                Some(JournalResult::Ok),
                None,
                None,
                41,
            ),
        ]);
        let observations = [ObservedFailure {
            pid: 41,
            command: "fixture inspect".to_owned(),
            started_at_ms: 1,
            timestamp_ms: 2,
            kind: ObservedFailureKind::AbnormalExit,
        }];

        assert_eq!(judge(&entries, &observations), RollbackJudgment::default());
    }

    #[rstest]
    fn intentional_results_do_not_count_or_reset(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                1,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                1,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                2,
                Some(JournalResult::Usage),
                None,
                None,
                2,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                3,
                Some(JournalResult::Exit),
                None,
                None,
                3,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                4,
                Some(JournalResult::Signal),
                None,
                None,
                4,
            ),
        ]);

        assert_eq!(
            judge(&entries, &[]),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([("fixture inspect".to_owned(), 1)]),
                trigger: None,
            },
        );
    }

    #[rstest]
    fn caller_errors_do_not_count_or_reset(journal: Vec<RunJournalEntry>) {
        let mut entries = journal;
        entries.extend([
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                1,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                1,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                2,
                Some(JournalResult::CallerError),
                Some("caller target missing"),
                Some(false),
                2,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                3,
                Some(JournalResult::CallerError),
                Some("caller target ended"),
                Some(false),
                3,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                4,
                Some(JournalResult::CallerError),
                Some("caller target missing"),
                Some(false),
                4,
            ),
            entry(
                JournalEvent::Finish,
                "9.8.7",
                "fixture inspect",
                5,
                Some(JournalResult::Error),
                Some("synthetic failure"),
                Some(false),
                5,
            ),
        ]);

        assert_eq!(
            judge(&entries, &[]),
            RollbackJudgment {
                consecutive_failures: BTreeMap::from([("fixture inspect".to_owned(), 2)]),
                trigger: None,
            },
        );
    }
}
