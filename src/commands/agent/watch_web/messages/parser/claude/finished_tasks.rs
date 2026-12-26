use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::Path;

use chrono::DateTime;
use memchr::memmem;
use serde_json::Value;

use super::background_tasks::{
    finished_task_notification_id, task_notification_text, task_notification_tool_use_id,
};
use super::incremental::visit_prefix_lines_reverse;
use super::state::tool_result_text;

/// Returns the `ids` with a completion notification that belongs to their
/// latest run, a `SendMessage` resume starting a new one.
pub(in crate::commands::agent) fn finished_task_ids(
    transcript_path: &Path,
    mut ids: BTreeSet<String>,
) -> io::Result<BTreeSet<String>> {
    let mut file = File::open(transcript_path)?;
    let length = file.metadata()?.len();
    let mut finished = BTreeMap::<String, Vec<_>>::new();
    visit_prefix_lines_reverse(&mut file, length, |line| {
        let has_notification = memmem::find(line, b"<task-notification>").is_some();
        let has_resume = memmem::find(line, b"resumedAgentId").is_some();
        if !(has_notification || has_resume)
            || !ids
                .iter()
                .any(|id| memmem::find(line, id.as_bytes()).is_some())
        {
            return true;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            return true;
        };
        let timestamp = record
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|timestamp| DateTime::parse_from_rfc3339(timestamp).ok());
        // A notification never settles an ID: one from before a resume can be
        // written after it.
        if has_notification
            && let Some(text) = task_notification_text(&record)
            && let Some(id) = finished_task_notification_id(&text)
            && ids.contains(id)
        {
            let call_id = task_notification_tool_use_id(&text).map(str::to_owned);
            finished
                .entry(id.to_owned())
                .or_default()
                .push((call_id, timestamp));
        }
        if has_resume {
            for (id, resume_call_id) in resumes(&record) {
                // The first resume from the end settles the ID.
                if ids.remove(&id)
                    && let Some(notifications) = finished.get(&id)
                    && !notifications.iter().any(|(call_id, notified)| {
                        match call_id {
                            // A run can finish right after its resume, with an
                            // older timestamp than the resume result.
                            Some(call_id) => Some(call_id.as_str()) == resume_call_id,
                            // Without both timestamps, the file order decides.
                            None => !matches!(
                                (timestamp, notified),
                                (Some(resumed), Some(notified)) if resumed >= *notified
                            ),
                        }
                    })
                {
                    finished.remove(&id);
                }
            }
        }
        !ids.is_empty()
    })?;
    Ok(finished.into_keys().collect())
}

// Returns each resumed agent ID with the ID of the `SendMessage` call. Read from
// the result body: transcript slimming drops `toolUseResult.resumedAgentId`.
fn resumes(record: &Value) -> impl Iterator<Item = (String, Option<&str>)> {
    record
        .pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
        .filter_map(|block| {
            let text = tool_result_text(block.get("content")?)?;
            let body = serde_json::from_str::<Value>(&text).ok()?;
            let agent_id = body.get("resumedAgentId")?.as_str()?.to_owned();
            Some((agent_id, block.get("tool_use_id").and_then(Value::as_str)))
        })
}
