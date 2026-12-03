use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior};

mod entries;

pub(super) use entries::{
    AGENT_REVIEW_STATE_MIGRATION_INDEX, LEGACY_RELEASED_MIGRATION_COUNT,
    LEGACY_RELEASED_MIGRATION_NAMES, MIGRATION_ENTRIES, MigrationEntry,
};

const MIGRATION_TRACKING_TABLE: &str = "agent_schema_migration";

pub(super) fn current_version() -> i64 {
    MIGRATION_ENTRIES.len() as i64
}

pub(super) fn migrate_if_needed(connection: &mut Connection) -> Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !initialize_tracking_table(&transaction)? {
        transaction.commit()?;
        return Ok(());
    }

    apply_migrations(&transaction, &MIGRATION_ENTRIES)?;

    let user_version: i64 =
        transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
    transaction.pragma_update(None, "user_version", user_version.max(current_version()))?;
    transaction.commit()?;

    Ok(())
}

fn apply_migrations(transaction: &Transaction<'_>, migrations: &[MigrationEntry]) -> Result<()> {
    for migration in migrations {
        if !migration_is_recorded(transaction, migration.name)? {
            transaction.execute_batch(migration.sql).with_context(|| {
                format!("applying session database migration {}", migration.name)
            })?;
            transaction.execute(
                "INSERT INTO agent_schema_migration (name) VALUES (?1)",
                [migration.name],
            )?;
        }
    }

    Ok(())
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

    let has_legacy_agent_review_state = user_version == LEGACY_RELEASED_MIGRATION_COUNT as i64
        && table_exists(transaction, "agent_review_state")?;
    transaction.execute_batch(
        "CREATE TABLE agent_schema_migration (
            name TEXT PRIMARY KEY NOT NULL
        );",
    )?;

    if has_legacy_agent_review_state {
        for name in &LEGACY_RELEASED_MIGRATION_NAMES[..LEGACY_RELEASED_MIGRATION_COUNT - 1] {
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

fn migration_is_recorded(connection: &Connection, name: &str) -> Result<bool> {
    connection
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM agent_schema_migration WHERE name = ?1
            )",
            [name],
            |row| row.get(0),
        )
        .context("checking recorded session database migration")
}

#[cfg(test)]
mod tests;
