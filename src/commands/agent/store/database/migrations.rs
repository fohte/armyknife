use std::collections::HashSet;

use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior};

mod entries;

pub(super) use entries::{
    AGENT_REVIEW_STATE_MIGRATION_INDEX, LEGACY_AGENT_REVIEW_STATE_LAYOUTS,
    LEGACY_RELEASED_MIGRATION_COUNT, LEGACY_RELEASED_MIGRATION_NAMES, LegacyAgentReviewStateLayout,
    MIGRATION_ENTRIES, MigrationEntry,
};

const MIGRATION_TRACKING_TABLE: &str = "agent_schema_migration";

pub(super) fn current_version() -> i64 {
    MIGRATION_ENTRIES.len() as i64
}

pub(super) fn migrate_if_needed(connection: &mut Connection) -> Result<()> {
    if migration_state_is_current(connection, &MIGRATION_ENTRIES)? {
        return Ok(());
    }

    migrate_named_entries(connection, &MIGRATION_ENTRIES)
}

fn migrate_named_entries(connection: &mut Connection, migrations: &[MigrationEntry]) -> Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !initialize_tracking_table(&transaction)? {
        transaction.commit()?;
        return Ok(());
    }

    apply_migrations(&transaction, migrations)?;

    let user_version: i64 =
        transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    transaction.pragma_update(
        None,
        "user_version",
        user_version.max(migrations.len() as i64),
    )?;
    transaction.commit()?;

    Ok(())
}

fn apply_migrations(transaction: &Transaction<'_>, migrations: &[MigrationEntry]) -> Result<()> {
    let mut recorded_names = recorded_migration_names(transaction)?;
    for migration in migrations {
        if !recorded_names.contains(migration.name) {
            transaction.execute_batch(migration.sql).with_context(|| {
                format!("applying session database migration {}", migration.name)
            })?;
            transaction.execute(
                "INSERT INTO agent_schema_migration (name) VALUES (?1)",
                [migration.name],
            )?;
            recorded_names.insert(migration.name.to_owned());
        }
    }

    Ok(())
}

fn migration_state_is_current(
    connection: &Connection,
    migrations: &[MigrationEntry],
) -> Result<bool> {
    if !table_exists(connection, MIGRATION_TRACKING_TABLE)? {
        let user_version: i64 =
            connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        return Ok(user_version > migrations.len() as i64);
    }

    let user_version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if user_version < migrations.len() as i64 {
        return Ok(false);
    }

    let recorded_names = recorded_migration_names(connection)?;
    Ok(migrations
        .iter()
        .all(|migration| recorded_names.contains(migration.name)))
}

fn initialize_tracking_table(transaction: &Transaction<'_>) -> Result<bool> {
    let tracking_table_exists = table_exists(transaction, MIGRATION_TRACKING_TABLE)?;
    if tracking_table_exists {
        return Ok(true);
    }

    let user_version: i64 =
        transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if user_version > current_version() {
        return Ok(false);
    }

    let legacy_agent_review_state_prefix_count = LEGACY_AGENT_REVIEW_STATE_LAYOUTS.iter().find_map(
        |layout: &LegacyAgentReviewStateLayout| {
            (layout.user_version as i64 == user_version).then_some(layout.preceding_migration_count)
        },
    );
    let legacy_agent_review_state_prefix_count = match legacy_agent_review_state_prefix_count {
        Some(prefix_count) if table_exists(transaction, "agent_review_state")? => {
            Some(prefix_count)
        }
        _ => None,
    };
    transaction.execute_batch(
        "CREATE TABLE agent_schema_migration (
            name TEXT PRIMARY KEY NOT NULL
        );",
    )?;

    if let Some(prefix_count) = legacy_agent_review_state_prefix_count {
        for name in &LEGACY_RELEASED_MIGRATION_NAMES[..prefix_count] {
            transaction.execute(
                "INSERT INTO agent_schema_migration (name) VALUES (?1)",
                [name],
            )?;
        }
        transaction.execute(
            "INSERT INTO agent_schema_migration (name) VALUES (?1)",
            [LEGACY_RELEASED_MIGRATION_NAMES[AGENT_REVIEW_STATE_MIGRATION_INDEX]],
        )?;
    } else {
        let prefix_count = usize::try_from(user_version)
            .unwrap_or_default()
            .min(LEGACY_RELEASED_MIGRATION_NAMES.len());
        for name in &LEGACY_RELEASED_MIGRATION_NAMES[..prefix_count] {
            transaction.execute(
                "INSERT INTO agent_schema_migration (name) VALUES (?1)",
                [name],
            )?;
        }
    }

    Ok(true)
}

fn table_exists(connection: &Connection, name: &str) -> Result<bool> {
    connection
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1
            )",
            [name],
            |row| row.get(0),
        )
        .context("checking session database table")
}

fn recorded_migration_names(connection: &Connection) -> Result<HashSet<String>> {
    let mut statement = connection.prepare("SELECT name FROM agent_schema_migration")?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    Ok(names)
}

#[cfg(test)]
mod tests;
