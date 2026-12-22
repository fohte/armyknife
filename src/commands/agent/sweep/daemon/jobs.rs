//! When each pass next looks at each session, and the processes whose exit
//! brings that forward.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

/// Declared in the order the passes run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pass {
    DeadSession,
    ReviewMarkers,
    CritLinks,
    Tmpdir,
    MergedClose,
    Redelivery,
}

#[derive(Debug, Default)]
struct Job {
    at: Option<DateTime<Utc>>,
    exits: BTreeSet<u32>,
}

impl Job {
    fn run_at(&mut self, at: DateTime<Utc>) {
        self.at = Some(self.at.map_or(at, |due| due.min(at)));
    }

    fn is_pending(&self) -> bool {
        self.at.is_some() || !self.exits.is_empty()
    }
}

#[derive(Debug, Default)]
pub(super) struct Jobs(BTreeMap<(Pass, String), Job>);

impl Jobs {
    /// Runs `pass` on the session at `at`, or earlier if it already would.
    pub(super) fn run_at(&mut self, pass: Pass, session_id: &str, at: Option<DateTime<Utc>>) {
        if let Some(at) = at {
            self.0
                .entry((pass, session_id.to_string()))
                .or_default()
                .run_at(at);
        }
    }

    /// Like `run_at`, but puts off a run that was due sooner.
    pub(super) fn reschedule(&mut self, pass: Pass, session_id: &str, at: Option<DateTime<Utc>>) {
        if let Some(at) = at {
            self.0.entry((pass, session_id.to_string())).or_default().at = Some(at);
        }
    }

    /// Runs `pass` when one of `pids` exits, in place of the ones it awaited.
    pub(super) fn watch(
        &mut self,
        pass: Pass,
        session_id: &str,
        pids: impl IntoIterator<Item = u32>,
    ) {
        let key = (pass, session_id.to_string());
        let mut job = self.0.remove(&key).unwrap_or_default();
        job.exits = pids.into_iter().collect();
        if job.is_pending() {
            self.0.insert(key, job);
        }
    }

    /// Runs the passes awaiting `pid` at the time `at` gives for each, instead
    /// of when it exits.
    pub(super) fn stop_awaiting(&mut self, pid: u32, at: impl Fn(Pass) -> Option<DateTime<Utc>>) {
        for ((pass, _), job) in &mut self.0 {
            if job.exits.remove(&pid)
                && let Some(at) = at(*pass)
            {
                job.run_at(at);
            }
        }
    }

    /// Takes the sessions `pass` is due on.
    pub(super) fn take_due(&mut self, pass: Pass, now: DateTime<Utc>) -> Vec<String> {
        let mut due = Vec::new();
        self.0.retain(|(job_pass, session_id), job| {
            if *job_pass == pass && job.at.is_some_and(|at| at <= now) {
                job.at = None;
                due.push(session_id.clone());
            }
            job.is_pending()
        });
        due
    }

    pub(super) fn contains(&self, pass: Pass, session_id: &str) -> bool {
        self.0.contains_key(&(pass, session_id.to_string()))
    }

    pub(super) fn forget(&mut self, pass: Pass, session_id: &str) {
        self.0.remove(&(pass, session_id.to_string()));
    }

    pub(super) fn forget_session(&mut self, session_id: &str) {
        self.0.retain(|(_, id), _| id != session_id);
    }

    pub(super) fn awaited_exits(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.values().flat_map(|job| job.exits.iter().copied())
    }

    pub(super) fn next_deadline(&self) -> Option<DateTime<Utc>> {
        self.0.values().filter_map(|job| job.at).min()
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use rstest::rstest;

    use super::*;

    fn at(hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2100, 1, 1, hour, 0, 0).unwrap()
    }

    #[rstest]
    fn reschedule_puts_off_a_run_that_run_at_keeps() {
        let mut jobs = Jobs::default();
        jobs.run_at(Pass::CritLinks, "fixture-put-off", Some(at(1)));
        jobs.reschedule(Pass::CritLinks, "fixture-put-off", Some(at(2)));
        jobs.run_at(Pass::CritLinks, "fixture-kept", Some(at(1)));
        jobs.run_at(Pass::CritLinks, "fixture-kept", Some(at(2)));

        assert_eq!(
            (jobs.take_due(Pass::CritLinks, at(1)), jobs.next_deadline()),
            (vec!["fixture-kept".to_string()], Some(at(2))),
        );
    }
}
