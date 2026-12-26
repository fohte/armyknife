use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::Path;

use chrono::DateTime;

use memchr::memmem;
use serde_json::Value;

use super::background_tasks::{finished_task_notification_id, task_notification_text};
use super::incremental::visit_prefix_lines_reverse;
use super::state::tool_result_text;

/// Returns the `ids` whose newest transcript event is a finished notification
/// rather than a `SendMessage` resume.
pub(in crate::commands::agent) fn finished_task_ids(
    transcript_path: &Path,
    mut ids: BTreeSet<String>,
) -> io::Result<BTreeSet<String>> {
    let mut file = File::open(transcript_path)?;
    let length = file.metadata()?.len();
    // The newest timestamp among each ID's finished notifications.
    let mut finished = BTreeMap::new();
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
        // A notification never settles an ID: one queued before a resume can be
        // written after it.
        if has_notification
            && let Some(text) = task_notification_text(&record)
            && let Some(id) = finished_task_notification_id(&text)
            && ids.contains(id)
        {
            let newest = finished.entry(id.to_owned()).or_insert(timestamp);
            *newest = (*newest).max(timestamp);
        }
        if has_resume {
            for id in resumed_agent_ids(&record) {
                // The first resume from the end settles the ID. Without both
                // timestamps, the file order decides.
                if ids.remove(&id)
                    && let Some(Some(notified)) = finished.get(&id)
                    && timestamp.is_some_and(|resumed| resumed >= *notified)
                {
                    finished.remove(&id);
                }
            }
        }
        !ids.is_empty()
    })?;
    Ok(finished.into_keys().collect())
}

// Read from the result body: transcript slimming drops `toolUseResult.resumedAgentId`.
fn resumed_agent_ids(record: &Value) -> impl Iterator<Item = String> + '_ {
    record
        .pointer("/message/content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
        .filter_map(|block| tool_result_text(block.get("content")?))
        .filter_map(|text| {
            serde_json::from_str::<Value>(&text)
                .ok()?
                .get("resumedAgentId")?
                .as_str()
                .map(str::to_owned)
        })
}
