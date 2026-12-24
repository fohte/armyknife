//! Which commands of a to-do have succeeded, kept with the records of their runs.

use serde::{Deserialize, Serialize};

use super::{CommandRuns, RunningCommand};

/// The to-do a run was started from.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::commands::agent::watch_web) struct TodoTarget {
    pub(in super::super) seq: i64,
    /// The commands of each Run button of the body that all have to succeed. Only the page knows
    /// which code of the body gets a button.
    pub(in super::super) required_commands: Vec<Vec<String>>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TodoSuccess {
    seq: i64,
    // Successes of a body that has changed since do not count.
    message_text: String,
    commands: Vec<String>,
}

/// How a successful run leaves the commands its to-do requires.
pub(in super::super) enum RequiredProgress {
    /// The run is one of the required commands, and all of them have now succeeded.
    Complete,
    /// Some required command has not succeeded yet.
    Waiting,
}

impl CommandRuns {
    pub(in super::super) fn running_run(&self, run_id: &str) -> Option<RunningCommand> {
        self.running
            .borrow()
            .iter()
            .find(|run| run.run_id == run_id)
            .cloned()
    }

    /// Records the success of the running `run_id` if its to-do requires that command, and reports
    /// what is left. `None` without a to-do, or for a command not required when none is left.
    pub(in super::super) fn record_success(&self, run_id: &str) -> Option<RequiredProgress> {
        // Held from the record to the check, so that of the last two runs to end, at least one
        // sees both.
        let mut tracked = self.tracked();
        let run = self.running_run(run_id)?;
        let todo = run.todo.as_ref()?;
        let success = |commands: &[String]| {
            Some(TodoSuccess {
                seq: todo.seq,
                message_text: run.message_text.clone(),
                commands: commands.to_vec(),
            })
        };
        let required = todo.required_commands.contains(&run.commands);
        if required {
            tracked.records.get_mut(run_id)?.todo_success = success(&run.commands);
        }
        let all_succeeded = todo.required_commands.iter().all(|commands| {
            let wanted = success(commands);
            tracked
                .records
                .values()
                .any(|record| record.session_id == run.session_id && record.todo_success == wanted)
        });
        if !all_succeeded {
            return Some(RequiredProgress::Waiting);
        }
        required.then_some(RequiredProgress::Complete)
    }
}
