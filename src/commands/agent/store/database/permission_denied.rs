use std::path::Path;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde_json::Value;

use super::{bump_session_revision, open_connection, validate_session_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PermissionDeniedOperation {
    pub(crate) session_id: String,
    pub(crate) seq: i64,
    pub(crate) tool_use_id: Option<String>,
    pub(crate) tool_name: String,
    pub(crate) tool_input: Value,
    pub(crate) reason: Option<String>,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) resolved_at: Option<DateTime<Utc>>,
    pub(crate) resolution: Option<PermissionDeniedResolution>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PermissionDeniedResolution {
    Approved,
    Dismissed,
}

impl PermissionDeniedResolution {
    fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Dismissed => "dismissed",
        }
    }

    fn parse(value: Option<String>, resolved_at: Option<&str>) -> Result<Option<Self>> {
        match value.as_deref() {
            Some("approved") => Ok(Some(Self::Approved)),
            Some("dismissed") => Ok(Some(Self::Dismissed)),
            Some(value) => anyhow::bail!("unknown permission-denied resolution: {value}"),
            None if resolved_at.is_some() => Ok(Some(Self::Approved)),
            None => Ok(None),
        }
    }
}

impl PermissionDeniedOperation {
    pub(crate) fn has_classifier_verdict(&self) -> bool {
        has_classifier_verdict(self.reason.as_deref())
    }
}

fn has_classifier_verdict(reason: Option<&str>) -> bool {
    reason.is_some_and(|reason| {
        !reason.trim().is_empty()
            && reason != "Classifier unavailable"
            && reason != "No reason provided"
            && !reason.starts_with("Auto mode could not evaluate this action")
    })
}

fn same_tool_input(tool_name: &str, denied_input: &Value, retry_input: &Value) -> bool {
    if tool_name != "Bash" {
        return denied_input == retry_input;
    }

    // A Bash retry may reword its UI description without changing the command.
    let (Some(denied_input), Some(retry_input)) =
        (denied_input.as_object(), retry_input.as_object())
    else {
        return denied_input == retry_input;
    };
    let mut denied_input = denied_input.clone();
    let mut retry_input = retry_input.clone();
    denied_input.remove("description");
    retry_input.remove("description");
    denied_input == retry_input
}

pub(crate) fn add_permission_denied(
    sessions_dir: &Path,
    session_id: &str,
    tool_use_id: Option<&str>,
    tool_name: &str,
    tool_input: &Value,
    reason: Option<&str>,
) -> Result<i64> {
    validate_session_id(session_id)?;
    let input = serde_json::to_string(tool_input).context("serializing denied tool input")?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(tool_use_id) = tool_use_id {
        let existing = transaction
            .query_row(
                "SELECT seq FROM agent_permission_denied
                 WHERE session_id = ?1 AND tool_use_id = ?2",
                params![session_id, tool_use_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(seq) = existing {
            transaction.commit()?;
            return Ok(seq);
        }
    }
    let seq: i64 = transaction.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM agent_permission_denied WHERE session_id = ?1",
        [session_id],
        |row| row.get(0),
    )?;
    transaction.execute(
        "INSERT INTO agent_permission_denied
            (session_id, seq, tool_use_id, tool_name, tool_input, reason, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            session_id,
            seq,
            tool_use_id,
            tool_name,
            input,
            reason,
            Utc::now().to_rfc3339()
        ],
    )?;
    bump_session_revision(&transaction, session_id)?;
    transaction.commit()?;
    Ok(seq)
}

pub(crate) fn permission_denied_operations(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Vec<PermissionDeniedOperation>> {
    validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    permission_denied_operations_from_connection(&connection, session_id)
}

pub(super) fn permission_denied_operations_from_connection(
    connection: &Connection,
    session_id: &str,
) -> Result<Vec<PermissionDeniedOperation>> {
    validate_session_id(session_id)?;
    let mut statement = connection.prepare(
        "SELECT session_id, seq, tool_use_id, tool_name, tool_input, reason, created_at, resolved_at, resolution
         FROM agent_permission_denied WHERE session_id = ?1 ORDER BY seq",
    )?;
    let rows = statement.query_map([session_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, Option<String>>(7)?,
            row.get::<_, Option<String>>(8)?,
        ))
    })?;
    rows.map(|row| {
        let (
            session_id,
            seq,
            tool_use_id,
            tool_name,
            tool_input,
            reason,
            created_at,
            resolved_at,
            resolution,
        ) = row?;
        let resolution = PermissionDeniedResolution::parse(resolution, resolved_at.as_deref())?;
        Ok(PermissionDeniedOperation {
            session_id,
            seq,
            tool_use_id,
            tool_name,
            tool_input: serde_json::from_str(&tool_input).context("parsing denied tool input")?,
            reason,
            created_at: DateTime::parse_from_rfc3339(&created_at)
                .context("parsing denied operation created_at")?
                .with_timezone(&Utc),
            resolved_at: resolved_at
                .map(|value| {
                    DateTime::parse_from_rfc3339(&value)
                        .context("parsing denied operation resolved_at")
                        .map(|parsed| parsed.with_timezone(&Utc))
                })
                .transpose()?,
            resolution,
        })
    })
    .collect()
}

pub(crate) fn resolve_permission_denied(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    resolution: PermissionDeniedResolution,
) -> Result<bool> {
    validate_session_id(session_id)?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = transaction.execute(
        "UPDATE agent_permission_denied SET resolved_at = ?1, resolution = ?2
         WHERE session_id = ?3 AND seq = ?4 AND resolved_at IS NULL",
        params![
            Utc::now().to_rfc3339(),
            resolution.as_str(),
            session_id,
            seq
        ],
    )?;
    if changed > 0 {
        bump_session_revision(&transaction, session_id)?;
    }
    transaction.commit()?;
    Ok(changed > 0)
}

pub(crate) fn resolve_matching_unclassified_permission_denials(
    sessions_dir: &Path,
    session_id: &str,
    tool_name: &str,
    tool_input: &Value,
    resolution: PermissionDeniedResolution,
) -> Result<usize> {
    validate_session_id(session_id)?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let matching_seqs = {
        let mut statement = transaction.prepare(
            "SELECT seq, tool_input, reason FROM agent_permission_denied
             WHERE session_id = ?1 AND tool_name = ?2 AND resolved_at IS NULL",
        )?;
        let rows = statement.query_map(params![session_id, tool_name], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut matching_seqs = Vec::new();
        for row in rows {
            let (seq, stored_input, reason) = row?;
            let stored_input: Value =
                serde_json::from_str(&stored_input).context("parsing denied tool input")?;
            if same_tool_input(tool_name, &stored_input, tool_input)
                && !has_classifier_verdict(reason.as_deref())
            {
                matching_seqs.push(seq);
            }
        }
        matching_seqs
    };

    let resolved_at = Utc::now().to_rfc3339();
    let mut changed = 0;
    for seq in &matching_seqs {
        changed += transaction.execute(
            "UPDATE agent_permission_denied SET resolved_at = ?1, resolution = ?2
                     WHERE session_id = ?3 AND seq = ?4 AND resolved_at IS NULL",
            params![resolved_at, resolution.as_str(), session_id, seq],
        )?;
    }
    if changed > 0 {
        bump_session_revision(&transaction, session_id)?;
    }
    transaction.commit()?;
    Ok(changed)
}
