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

impl CommandRuns {
    /// Remembers that the running `run_id` succeeded. Returns it once every command its to-do
    /// requires has succeeded.
    pub(in super::super) fn record_success(&self, run_id: &str) -> Option<RunningCommand> {
        // Held from the record to the check, so that of the last two runs to end, at least one
        // sees both.
        let mut tracked = self.tracked();
        let run = self
            .running
            .borrow()
            .iter()
            .find(|run| run.run_id == run_id)
            .cloned()?;
        let todo = run.todo.as_ref()?;
        if !todo.required_commands.contains(&run.commands) {
            return None;
        }
        let success = |commands: &[String]| {
            Some(TodoSuccess {
                seq: todo.seq,
                message_text: run.message_text.clone(),
                commands: commands.to_vec(),
            })
        };
        tracked.records.get_mut(run_id)?.todo_success = success(&run.commands);
        let all_succeeded = todo.required_commands.iter().all(|commands| {
            let wanted = success(commands);
            tracked
                .records
                .values()
                .any(|record| record.session_id == run.session_id && record.todo_success == wanted)
        });
        all_succeeded.then_some(run)
    }
}
