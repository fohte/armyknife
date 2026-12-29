use std::collections::HashSet;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use anyhow::Context;
use indoc::indoc;
use rstest::{fixture, rstest};
use rusqlite::Connection;
use rusqlite_migration::{Error as MigrationError, M, MigrationDefinitionError, Migrations};

use super::*;

const RELEASED_MIGRATION_COUNT: usize = 47;
const PREVIOUS_RELEASED_MIGRATION_COUNT: usize = RELEASED_MIGRATION_COUNT - 1;
const RELEASED_AGENT_REVIEW_STATE_INDEX: usize = 45;

// SQLite records only a migration count, so the released SQL order is part of the schema contract.
const RELEASED_MIGRATION_PREFIX: [M<'static>; RELEASED_MIGRATION_COUNT] = [
    M::up(indoc! {r#"
        CREATE TABLE sessions (
                    session_id TEXT PRIMARY KEY,
                    data TEXT NOT NULL,
                    rev INTEGER NOT NULL
                );
                CREATE TABLE session_store_meta (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );
                INSERT INTO session_store_meta (key, value) VALUES ('revision', '0');"#}),
    M::up(indoc! {r#"
        CREATE TABLE watch_web_session_state (
                session_id TEXT PRIMARY KEY,
                later_until TEXT,
                activity_snapshot TEXT,
                until_activity INTEGER NOT NULL DEFAULT 0,
                is_today INTEGER NOT NULL DEFAULT 0
            );"#}),
    M::up(r#"ALTER TABLE watch_web_session_state ADD COLUMN watch_web_user_marker TEXT;"#),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_session_state
                 ADD COLUMN is_compacting INTEGER;"#}),
    M::up(indoc! {r#"
        CREATE TABLE watch_web_queued_prompt (
                    id INTEGER PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    content TEXT NOT NULL,
                    sent_at TEXT NOT NULL
                );
                CREATE INDEX watch_web_queued_prompt_session_id_id
                    ON watch_web_queued_prompt (session_id, id);"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_proposal (
                    session_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    body TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    answer TEXT,
                    resolved_at TEXT,
                    PRIMARY KEY (session_id, seq)
                );
                CREATE INDEX agent_proposal_unresolved_session_id
                    ON agent_proposal (session_id) WHERE resolved_at IS NULL;
                CREATE TRIGGER agent_proposal_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_proposal WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE IF NOT EXISTS agent_proposal (
                    session_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    body TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    answer TEXT,
                    resolved_at TEXT,
                    PRIMARY KEY (session_id, seq)
                );
                CREATE INDEX IF NOT EXISTS agent_proposal_unresolved_session_id
                    ON agent_proposal (session_id) WHERE resolved_at IS NULL;
                CREATE TRIGGER IF NOT EXISTS agent_proposal_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_proposal WHERE session_id = OLD.session_id;
                    END;
                CREATE TABLE IF NOT EXISTS agent_decision (
                    session_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    title TEXT NOT NULL,
                    why TEXT NOT NULL,
                    considered TEXT NOT NULL,
                    easy_to_change TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    review TEXT,
                    reviewed_at TEXT,
                    PRIMARY KEY (session_id, seq)
                );"#}),
    M::up(indoc! {r#"
        CREATE TABLE IF NOT EXISTS watch_web_peer_out_message (
                    id INTEGER PRIMARY KEY,
                    from_session_id TEXT NOT NULL,
                    to_session_id TEXT NOT NULL,
                    content TEXT NOT NULL,
                    sent_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS watch_web_peer_out_message_sender_target_time
                    ON watch_web_peer_out_message (from_session_id, to_session_id, sent_at, id);"#}),
    M::up(r#"ALTER TABLE watch_web_session_state ADD COLUMN primary_task_id TEXT;"#),
    M::up(indoc! {r#"
        CREATE TABLE permission_request_decision (
                    request_id TEXT PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    agent_key TEXT NOT NULL,
                    tool_name TEXT,
                    tool_input TEXT NOT NULL,
                    decision TEXT
                );
                CREATE INDEX permission_request_decision_session_agent
                    ON permission_request_decision (session_id, agent_key);
                CREATE TRIGGER permission_request_decision_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM permission_request_decision WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(r#"ALTER TABLE permission_request_decision ADD COLUMN answers TEXT;"#),
    M::up(indoc! {r#"
        CREATE TABLE agent_todo (
                    session_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    title TEXT NOT NULL,
                    detail TEXT,
                    created_at TEXT NOT NULL,
                    completed_at TEXT,
                    comment TEXT,
                    PRIMARY KEY (session_id, seq)
                );
                CREATE INDEX agent_todo_incomplete_session_id
                    ON agent_todo (session_id) WHERE completed_at IS NULL;
                CREATE TRIGGER agent_todo_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_todo WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_permission_denied (
                    session_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    tool_use_id TEXT,
                    tool_name TEXT NOT NULL,
                    tool_input TEXT NOT NULL,
                    reason TEXT,
                    created_at TEXT NOT NULL,
                    resolved_at TEXT,
                    PRIMARY KEY (session_id, seq),
                    UNIQUE (session_id, tool_use_id)
                );
                CREATE INDEX agent_permission_denied_session_seq
                    ON agent_permission_denied (session_id, seq);
                CREATE TRIGGER agent_permission_denied_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_permission_denied WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_peer_out_message
                 ADD COLUMN failed INTEGER NOT NULL DEFAULT 0;"#}),
    M::up(r#"ALTER TABLE agent_todo ADD COLUMN resolution TEXT;"#),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_queued_prompt
                 ADD COLUMN attachments TEXT NOT NULL DEFAULT '[]';
                 ALTER TABLE watch_web_queued_prompt
                 ADD COLUMN message_id TEXT;"#}),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_queued_prompt
                 ADD COLUMN resolved INTEGER NOT NULL DEFAULT 1;
                 UPDATE watch_web_queued_prompt
                 SET resolved = CASE WHEN message_id IS NULL THEN 1 ELSE 0 END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_file (
            session_id TEXT NOT NULL,
            id TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            name TEXT NOT NULL,
            caption TEXT,
            mime_type TEXT,
            size INTEGER NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY (session_id, id)
        );
        CREATE INDEX agent_file_session_id_created_at
            ON agent_file (session_id, created_at, position);
        CREATE TRIGGER agent_file_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_file WHERE session_id = OLD.session_id;
            END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE session_replacement (
                    session_id TEXT PRIMARY KEY,
                    replaced_by_session_id TEXT NOT NULL
                );"#}),
    M::up(indoc! {r#"
        ALTER TABLE agent_proposal ADD COLUMN resolution TEXT;
                 ALTER TABLE agent_proposal ADD COLUMN comment TEXT;"#}),
    M::up(indoc! {r#"
        CREATE TABLE pending_initial_prompt (
                    session_id TEXT PRIMARY KEY,
                    created_at INTEGER NOT NULL
                );"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_session_usage (
                    session_id TEXT PRIMARY KEY,
                    engine TEXT NOT NULL,
                    data TEXT NOT NULL,
                    observed_at INTEGER NOT NULL
                );
                CREATE TABLE agent_engine_quota (
                    engine TEXT PRIMARY KEY,
                    data TEXT NOT NULL,
                    observed_at INTEGER NOT NULL
                );"#}),
    M::up(indoc! {r#"
        CREATE TABLE session_vibe_setting_revision (
                    session_id TEXT PRIMARY KEY,
                    revision TEXT NOT NULL
                );
                CREATE TRIGGER session_vibe_setting_revision_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM session_vibe_setting_revision WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_title_generation_attempt (
                    session_id TEXT PRIMARY KEY
                );
                CREATE TRIGGER agent_title_generation_attempt_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_title_generation_attempt WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(r#"ALTER TABLE agent_permission_denied ADD COLUMN resolution TEXT;"#),
    M::up(indoc! {r#"
        CREATE TABLE agent_permission_retry_approval (
                    id INTEGER PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    tool_name TEXT NOT NULL,
                    tool_input TEXT NOT NULL,
                    expires_at INTEGER NOT NULL
                );
                CREATE INDEX agent_permission_retry_approval_match
                    ON agent_permission_retry_approval (session_id, tool_name, expires_at);
                CREATE TRIGGER agent_permission_retry_approval_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_permission_retry_approval WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE INDEX watch_web_queued_prompt_session_message_id
                    ON watch_web_queued_prompt (session_id, message_id)
                    WHERE message_id IS NOT NULL;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_unreported_stop_peer_cursor (
                    session_id TEXT PRIMARY KEY,
                    last_message_id INTEGER NOT NULL
                );
                CREATE TRIGGER agent_unreported_stop_peer_cursor_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_unreported_stop_peer_cursor WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        ALTER TABLE agent_todo ADD COLUMN folded INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE agent_todo ADD COLUMN added_folded INTEGER NOT NULL DEFAULT 0;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_session_close (
                    session_id TEXT PRIMARY KEY
                );
                CREATE TRIGGER agent_session_close_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_session_close WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(r#"ALTER TABLE watch_web_queued_prompt ADD COLUMN action_event_kind TEXT;"#),
    M::up(indoc! {r#"
        CREATE TABLE agent_session_activity (
                    session_id TEXT PRIMARY KEY,
                    last_responded_at INTEGER NOT NULL
                );
                CREATE TRIGGER agent_session_activity_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_session_activity WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_deferred_unreported_stop (
                    session_id TEXT PRIMARY KEY,
                    parent_session_id TEXT NOT NULL,
                    stopped_at TEXT NOT NULL
                );
                CREATE TRIGGER agent_deferred_unreported_stop_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_deferred_unreported_stop WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE watch_web_session_start (
                    session_id TEXT PRIMARY KEY,
                    generation INTEGER NOT NULL
                );
                CREATE TRIGGER watch_web_session_start_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM watch_web_session_start WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_session_pane_binding_state (
                    session_id TEXT PRIMARY KEY,
                    has_parent_agent INTEGER NOT NULL CHECK (has_parent_agent IN (0, 1)),
                    created_at INTEGER NOT NULL DEFAULT 0
                );
                CREATE TRIGGER agent_session_pane_binding_state_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_session_pane_binding_state WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        ALTER TABLE agent_todo ADD COLUMN withdrawal_reason TEXT;
                 ALTER TABLE agent_proposal ADD COLUMN withdrawal_reason TEXT;"#}),
    M::up(r#"ALTER TABLE watch_web_queued_prompt ADD COLUMN receiver_pid INTEGER;"#),
    M::up(r#"ALTER TABLE watch_web_queued_prompt ADD COLUMN resend_message_id TEXT;"#),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_session_state
                 ADD COLUMN blocker_later_disabled INTEGER NOT NULL DEFAULT 0;"#}),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_session_state
                 ADD COLUMN until_done_task_id TEXT;"#}),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_session_state
                 ADD COLUMN until_done_targets TEXT;"#}),
    M::up(r#"ALTER TABLE watch_web_queued_prompt ADD COLUMN action_event_data TEXT;"#),
    M::up(indoc! {r#"
        CREATE TABLE watch_web_until_done_result (
                    id INTEGER PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    task_id TEXT NOT NULL,
                    outcome TEXT NOT NULL,
                    targets TEXT NOT NULL,
                    occurred_at TEXT NOT NULL,
                    reason TEXT
                );
                CREATE INDEX watch_web_until_done_result_session_id_id
                    ON watch_web_until_done_result (session_id, id);
                CREATE TRIGGER watch_web_until_done_result_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM watch_web_until_done_result WHERE session_id = OLD.session_id;
                    END;
                CREATE TABLE watch_web_until_done_needs_action (
                    session_id TEXT PRIMARY KEY,
                    task_id TEXT NOT NULL
                );
                CREATE TRIGGER watch_web_until_done_needs_action_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM watch_web_until_done_needs_action WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_session_state
                 ADD COLUMN until_done_message_id TEXT;
                 CREATE INDEX watch_web_session_state_until_done_task_id
                    ON watch_web_session_state (until_done_task_id)
                    WHERE until_done_task_id IS NOT NULL;"#}),
    M::up(indoc! {r#"
        ALTER TABLE watch_web_session_state
                 ADD COLUMN until_done_message_sent_at TEXT;"#}),
    M::up(indoc! {r#"
        CREATE TABLE agent_review_state (
                    session_id TEXT PRIMARY KEY,
                    pane_id TEXT NOT NULL,
                    has_editors INTEGER NOT NULL CHECK (has_editors IN (0, 1)),
                    shown TEXT
                );
                CREATE TRIGGER agent_review_state_delete_session
                    AFTER DELETE ON sessions
                    BEGIN
                        DELETE FROM agent_review_state WHERE session_id = OLD.session_id;
                    END;"#}),
    M::up(indoc! {r#"
        CREATE TABLE IF NOT EXISTS watch_web_until_done_result (
            id INTEGER PRIMARY KEY,
            session_id TEXT NOT NULL,
            task_id TEXT NOT NULL,
            outcome TEXT NOT NULL,
            targets TEXT NOT NULL,
            occurred_at TEXT NOT NULL,
            reason TEXT
        );
        CREATE INDEX IF NOT EXISTS watch_web_until_done_result_session_id_id
            ON watch_web_until_done_result (session_id, id);
        CREATE TRIGGER IF NOT EXISTS watch_web_until_done_result_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM watch_web_until_done_result WHERE session_id = OLD.session_id;
            END;
        CREATE TABLE IF NOT EXISTS watch_web_until_done_needs_action (
            session_id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL
        );
        CREATE TRIGGER IF NOT EXISTS watch_web_until_done_needs_action_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM watch_web_until_done_needs_action WHERE session_id = OLD.session_id;
            END;"#}),
];

#[test]
fn maps_released_names_to_their_original_sql() {
    let mut seen_names = HashSet::new();
    let duplicate_names = MIGRATION_ENTRIES
        .iter()
        .filter_map(|migration| (!seen_names.insert(migration.name)).then_some(migration.name))
        .collect::<Vec<_>>();
    let missing_legacy_names = LEGACY_RELEASED_MIGRATION_NAMES
        .iter()
        .filter(|name| {
            !MIGRATION_ENTRIES
                .iter()
                .any(|migration| migration.name == **name)
        })
        .copied()
        .collect::<Vec<_>>();
    let actual_sql = LEGACY_RELEASED_MIGRATION_NAMES
        .iter()
        .map(|name| {
            MIGRATION_ENTRIES
                .iter()
                .find(|migration| migration.name == *name)
                .map(|migration| M::up(migration.sql))
        })
        .collect::<Option<Vec<_>>>();

    assert_eq!(
        (duplicate_names, missing_legacy_names, actual_sql),
        (
            Vec::<&str>::new(),
            Vec::<&str>::new(),
            Some(RELEASED_MIGRATION_PREFIX.to_vec())
        ),
    );
}

struct DatabaseFixture {
    temp_dir: tempfile::TempDir,
    connection: Connection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MigrationDatabaseState {
    user_version: i64,
    recorded_names: Vec<String>,
    schema_objects: Vec<(String, String, String, Option<String>)>,
}

#[fixture]
fn database_fixture() -> DatabaseFixture {
    let temp_dir = tempfile::tempdir().expect("temporary directory should be created");
    let connection = Connection::open(temp_dir.path().join("sessions.db"))
        .expect("temporary database should open");
    DatabaseFixture {
        temp_dir,
        connection,
    }
}

fn released_migration_entries(user_version: usize) -> Vec<M<'static>> {
    let released_prefix_count = match user_version {
        42 => Some(41),
        43 => Some(42),
        _ => None,
    };
    if let Some(prefix_count) = released_prefix_count {
        let mut entries = RELEASED_MIGRATION_PREFIX[..prefix_count].to_vec();
        entries.push(RELEASED_MIGRATION_PREFIX[RELEASED_AGENT_REVIEW_STATE_INDEX].clone());
        entries
    } else {
        RELEASED_MIGRATION_PREFIX[..user_version].to_vec()
    }
}

fn migration_database_state(connection: &Connection) -> anyhow::Result<MigrationDatabaseState> {
    let user_version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let recorded_names = {
        let mut statement =
            connection.prepare("SELECT name FROM agent_schema_migration ORDER BY name")?;
        statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let schema_objects = {
        let mut statement = connection.prepare(indoc! {"
            SELECT type, name, tbl_name, sql
            FROM sqlite_master
            WHERE name NOT LIKE 'sqlite_%'
            ORDER BY type, name
        "})?;
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };

    Ok(MigrationDatabaseState {
        user_version,
        recorded_names,
        schema_objects,
    })
}

fn current_migration_database_state() -> MigrationDatabaseState {
    let mut connection =
        Connection::open_in_memory().expect("reference database should open in memory");
    migrate_if_needed(&mut connection).expect("reference database should reach the latest schema");
    migration_database_state(&connection).expect("reference database state should be queryable")
}

fn accept_migration_error(
    connection: &Connection,
    error: MigrationError,
    released_current_version: usize,
) -> anyhow::Result<()> {
    let database_too_far_ahead = matches!(
        &error,
        MigrationError::MigrationDefinition(MigrationDefinitionError::DatabaseTooFarAhead)
    );
    if database_too_far_ahead {
        let user_version: i64 =
            connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if user_version > released_current_version as i64 {
            return Ok(());
        }
    }

    Err(error).context("migrating session database")
}

fn run_released_positional_migrations(
    connection: &mut Connection,
    migrations: &[M<'static>],
    current_version: usize,
) -> anyhow::Result<bool> {
    let user_version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if user_version >= current_version as i64 {
        return Ok(false);
    }

    if let Err(error) = Migrations::from_slice(migrations).to_latest(connection) {
        accept_migration_error(connection, error, current_version)?;
    }
    Ok(true)
}

#[rstest]
fn leaves_unknown_future_database_unchanged(database_fixture: DatabaseFixture) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    let future_version = current_version() + 1;
    connection
        .pragma_update(None, "user_version", future_version)
        .expect("future database version should be stored");

    migrate_if_needed(&mut connection).expect("unknown future database should be accepted");
    let actual = connection
        .query_row(
            indoc! {"
            SELECT
                (SELECT user_version FROM pragma_user_version),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_schema_migration'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sessions')
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .expect("future database state should be queryable");

    assert_eq!(actual, (future_version, false, false));
}

#[rstest]
fn tracks_new_database_migrations_by_name(database_fixture: DatabaseFixture) {
    let DatabaseFixture { mut connection, .. } = database_fixture;

    migrate_if_needed(&mut connection).expect("new database should apply all named migrations");
    let actual = connection
        .query_row(
            indoc! {"
            SELECT
                (SELECT user_version FROM pragma_user_version),
                (SELECT COUNT(*) FROM agent_schema_migration),
                EXISTS(SELECT 1 FROM agent_schema_migration WHERE name = 'create_agent_review_state'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sessions'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_review_state')
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            },
        )
        .expect("named migration state should be queryable");
    assert_eq!(
        actual,
        (current_version(), current_version(), true, true, true),
    );
}

#[rstest]
fn backfills_compaction_start_for_sessions_that_were_already_compacting(
    mut database_fixture: DatabaseFixture,
) {
    let connection = &mut database_fixture.connection;
    let applied = MIGRATION_ENTRIES
        .iter()
        .position(|migration| migration.name == "add_permission_request_requested_at")
        .expect("previous migration should exist");
    migrate_named_entries(connection, &MIGRATION_ENTRIES[..=applied])
        .expect("previous schema should migrate");
    connection
        .execute_batch(indoc! {r#"
            INSERT INTO sessions (session_id, data, rev) VALUES
                ('active-fixture', '{}', 0),
                ('inactive-fixture', '{}', 0);
            INSERT INTO watch_web_session_state (session_id, is_compacting) VALUES
                ('active-fixture', 1),
                ('inactive-fixture', 0);
        "#})
        .expect("sessions should save");

    migrate_if_needed(connection).expect("compaction progress migration should apply");

    let state = connection
        .prepare(
            "SELECT session_id, is_compacting, compacting_started_at
             FROM watch_web_session_state ORDER BY session_id",
        )
        .and_then(|mut statement| {
            statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<bool>>(1)?.unwrap_or(false),
                        row.get::<_, Option<String>>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .expect("compaction state should load")
        .into_iter()
        .map(|(session_id, is_compacting, started_at)| {
            (session_id, is_compacting, started_at.is_some())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        state,
        vec![
            ("active-fixture".to_owned(), true, true),
            ("inactive-fixture".to_owned(), false, false),
        ],
    );
}

#[rstest]
fn legacy_flag_updates_keep_compaction_start_synchronized(mut database_fixture: DatabaseFixture) {
    let connection = &mut database_fixture.connection;
    migrate_if_needed(connection).expect("current schema should migrate");
    let mut states = Vec::new();
    connection
        .execute_batch(indoc! {r#"
            INSERT INTO sessions (session_id, data, rev) VALUES ('rollback-fixture', '{}', 0);
            INSERT INTO watch_web_session_state
                (session_id, is_compacting, compacting_started_at)
            VALUES ('rollback-fixture', 1, NULL);
        "#})
        .expect("legacy compacting state should save");
    states.push(legacy_compaction_state(connection));
    connection
        .execute(
            "UPDATE watch_web_session_state SET is_compacting = 0
             WHERE session_id = 'rollback-fixture'",
            [],
        )
        .expect("legacy compacting state should clear");
    states.push(legacy_compaction_state(connection));
    connection
        .execute(
            "UPDATE watch_web_session_state SET is_compacting = 1
             WHERE session_id = 'rollback-fixture'",
            [],
        )
        .expect("legacy compacting state should restart");
    states.push(legacy_compaction_state(connection));

    assert_eq!(states, vec![(true, true), (false, false), (true, true)]);
}

fn legacy_compaction_state(connection: &Connection) -> (bool, bool) {
    connection
        .query_row(
            "SELECT is_compacting, compacting_started_at IS NOT NULL
             FROM watch_web_session_state WHERE session_id = 'rollback-fixture'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("compaction state should load")
}

#[rstest]
fn opens_each_user_version_from_zero_through_forty_seven(
    database_fixture: DatabaseFixture,
    #[values(
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47
    )]
    user_version: usize,
) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    let released_migrations = released_migration_entries(user_version);
    if !released_migrations.is_empty() {
        Migrations::from_slice(&released_migrations)
            .to_latest(&mut connection)
            .expect("released migration layout should create its database");
    }
    migrate_if_needed(&mut connection)
        .expect("every released database should migrate to the current schema");
    let actual =
        migration_database_state(&connection).expect("migrated database state should be queryable");

    assert_eq!(actual, current_migration_database_state());
}

#[rstest]
fn serializes_simultaneous_migrations_from_two_connections(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        connection,
    } = database_fixture;
    drop(connection);

    let database_path = temp_dir.path().join("sessions.db");
    let start_barrier = Arc::new(Barrier::new(2));
    let migration_handles = (0..2)
        .map(|_| {
            let database_path = database_path.clone();
            let start_barrier = Arc::clone(&start_barrier);
            thread::spawn(move || {
                let mut connection = Connection::open(database_path)?;
                connection.busy_timeout(Duration::from_secs(5))?;
                start_barrier.wait();
                migrate_if_needed(&mut connection)
            })
        })
        .collect::<Vec<_>>();
    for migration_handle in migration_handles {
        migration_handle
            .join()
            .expect("migration thread should finish")
            .expect("concurrent migration should succeed");
    }

    let connection = Connection::open(database_path).expect("migrated database should open");
    let actual = migration_database_state(&connection)
        .expect("concurrently migrated database state should be queryable");

    assert_eq!(actual, current_migration_database_state());
}

#[rstest]
fn released_positional_migration_runner_accepts_database_too_far_ahead(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    migrate_if_needed(&mut connection).expect("new database should apply named migrations");
    let before =
        migration_database_state(&connection).expect("new database state should be queryable");
    let migration_error =
        Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..PREVIOUS_RELEASED_MIGRATION_COUNT])
            .to_latest(&mut connection)
            .expect_err("released positional runner should see a newer database");
    let old_runner_reports_database_ahead = matches!(
        &migration_error,
        MigrationError::MigrationDefinition(MigrationDefinitionError::DatabaseTooFarAhead)
    );
    let old_runner_accepts_database = accept_migration_error(
        &connection,
        migration_error,
        PREVIOUS_RELEASED_MIGRATION_COUNT,
    )
    .is_ok();
    let after = migration_database_state(&connection)
        .expect("database state after the released runner should be queryable");

    assert_eq!(
        (
            old_runner_reports_database_ahead,
            old_runner_accepts_database,
            before.clone(),
            after,
        ),
        (true, true, current_migration_database_state(), before,),
    );
}

#[rstest]
#[case::current_release_guard_skips_current_database(RELEASED_MIGRATION_COUNT, None)]
#[case::previous_release_guard_skips_version_forty_two_database(
    PREVIOUS_RELEASED_MIGRATION_COUNT,
    Some(42)
)]
fn released_positional_runner_guard_preserves_named_database(
    database_fixture: DatabaseFixture,
    #[case] released_current_version: usize,
    #[case] starting_version: Option<usize>,
) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    if let Some(starting_version) = starting_version {
        let released_migrations = released_migration_entries(starting_version);
        Migrations::from_slice(&released_migrations)
            .to_latest(&mut connection)
            .expect("historical released layout should create its database");
    }
    migrate_if_needed(&mut connection).expect("named migration runner should upgrade the database");
    let before =
        migration_database_state(&connection).expect("named database state should be queryable");
    let released_migrations = &RELEASED_MIGRATION_PREFIX[..released_current_version];
    let migrations_ran = run_released_positional_migrations(
        &mut connection,
        released_migrations,
        released_current_version,
    )
    .expect("released positional runner should accept the named database");
    let after = migration_database_state(&connection)
        .expect("database state after the released runner should be queryable");

    assert_eq!(
        (migrations_ran, before.clone(), after),
        (false, current_migration_database_state(), before),
    );
}

#[rstest]
fn skips_write_lock_when_current_migrations_are_recorded(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    migrate_if_needed(&mut connection).expect("database should have current named migrations");
    connection
        .busy_timeout(Duration::ZERO)
        .expect("reader should fail immediately if it requests a busy write lock");

    let mut writer = Connection::open(temp_dir.path().join("sessions.db"))
        .expect("a concurrent database connection should open");
    let _transaction = writer
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .expect("concurrent writer should hold an immediate transaction");

    migrate_if_needed(&mut connection)
        .expect("current migration state should be readable during a concurrent write");
}

#[rstest]
fn applies_only_new_names_after_migrations_are_reordered(database_fixture: DatabaseFixture) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    let migration_alpha = MigrationEntry::new(
        "migration_alpha",
        indoc! {"
            CREATE TABLE migration_order_fixture (first_value INTEGER NOT NULL);
            INSERT INTO migration_order_fixture VALUES (5);
        "},
    );
    let migration_beta = MigrationEntry::new(
        "migration_beta",
        indoc! {"
            ALTER TABLE migration_order_fixture ADD COLUMN second_value INTEGER NOT NULL DEFAULT 0;
            UPDATE migration_order_fixture SET second_value = 7;
        "},
    );
    let migration_gamma = MigrationEntry::new(
        "migration_gamma",
        indoc! {"
            UPDATE migration_order_fixture SET second_value = second_value + 1;
            ALTER TABLE migration_order_fixture ADD COLUMN third_value INTEGER NOT NULL DEFAULT 11;
        "},
    );
    let first_order = [migration_alpha, migration_beta];
    let changed_order = [migration_beta, migration_gamma, migration_alpha];

    connection
        .execute_batch(indoc! {"
            CREATE TABLE agent_schema_migration (
                name TEXT PRIMARY KEY NOT NULL
            );
        "})
        .expect("tracking table should be created");
    migrate_named_entries(&mut connection, &first_order)
        .expect("initial migration entries should be applied");
    migrate_named_entries(&mut connection, &changed_order)
        .expect("only newly named migration should be applied after reordering");
    let actual = connection
        .query_row(
            indoc! {"
            SELECT
                first_value,
                second_value,
                third_value,
                (SELECT COUNT(*) FROM agent_schema_migration),
                EXISTS(SELECT 1 FROM agent_schema_migration WHERE name = 'migration_alpha'),
                EXISTS(SELECT 1 FROM agent_schema_migration WHERE name = 'migration_beta'),
                EXISTS(SELECT 1 FROM agent_schema_migration WHERE name = 'migration_gamma')
            FROM migration_order_fixture
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, bool>(6)?,
                ))
            },
        )
        .expect("reordered migration state should be queryable");

    assert_eq!(actual, (5, 8, 11, 3, true, true, true));
}

#[rstest]
fn applies_unrecorded_migration_even_when_user_version_is_ahead(database_fixture: DatabaseFixture) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    migrate_if_needed(&mut connection).expect("new database should migrate");
    connection
        .execute(
            "DELETE FROM agent_schema_migration WHERE name = ?1",
            [LEGACY_RELEASED_MIGRATION_NAMES[LEGACY_RELEASED_MIGRATION_NAMES.len() - 1]],
        )
        .expect("repair migration record should be removed");
    let future_version = current_version() + 1;
    connection
        .pragma_update(None, "user_version", future_version)
        .expect("future user_version should be stored");

    migrate_if_needed(&mut connection).expect("missing named migration should be applied");
    let actual = connection
        .query_row(
            indoc! {"
            SELECT
                (SELECT user_version FROM pragma_user_version),
                (SELECT COUNT(*) FROM agent_schema_migration),
                EXISTS(SELECT 1 FROM agent_schema_migration WHERE name = 'repair_watch_web_until_done_schema'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'watch_web_until_done_result')
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            },
        )
        .expect("updated named migration state should be queryable");

    assert_eq!(actual, (future_version, current_version(), true, true),);
}

#[rstest]
fn preserves_released_session_data_when_tracking_is_initialized(database_fixture: DatabaseFixture) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX)
        .to_latest(&mut connection)
        .expect("released schema should be created");
    connection
        .execute(
            "INSERT INTO sessions (session_id, data, rev) VALUES ('fixture-session-migration', '{\"value\":1}', 3)",
            [],
        )
        .expect("released session row should be inserted");

    migrate_if_needed(&mut connection).expect("released database should initialize name tracking");
    let actual = connection
        .query_row(
            indoc! {"
            SELECT
                (SELECT data FROM sessions WHERE session_id = 'fixture-session-migration'),
                (SELECT rev FROM sessions WHERE session_id = 'fixture-session-migration'),
                (SELECT COUNT(*) FROM agent_schema_migration),
                (SELECT user_version FROM pragma_user_version)
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .expect("released data and migration state should be queryable");

    assert_eq!(
        actual,
        (
            "{\"value\":1}".to_owned(),
            3,
            current_version(),
            current_version(),
        ),
    );
}

#[rstest]
fn rolls_back_tracking_and_migrations_when_a_later_migration_fails(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..42])
        .to_latest(&mut connection)
        .expect("released schema should be created");
    connection
        .execute(
            "CREATE INDEX watch_web_session_state_until_done_task_id
             ON watch_web_session_state (until_done_targets)",
            [],
        )
        .expect("conflicting index should be created");

    let migration_failed = migrate_if_needed(&mut connection).is_err();
    let after_failure = connection
        .query_row(
            indoc! {"
            SELECT
                (SELECT user_version FROM pragma_user_version),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_schema_migration'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'watch_web_until_done_result'),
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_session_state') WHERE name = 'until_done_message_id'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'watch_web_session_state_until_done_task_id')
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            },
        )
        .expect("failed migration should leave the released schema queryable");
    connection
        .execute("DROP INDEX watch_web_session_state_until_done_task_id", [])
        .expect("conflicting index should be removed");

    migrate_if_needed(&mut connection).expect("migrations should be retryable after rollback");
    let after_retry = connection
        .query_row(
            indoc! {"
            SELECT
                (SELECT user_version FROM pragma_user_version),
                (SELECT COUNT(*) FROM agent_schema_migration),
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_session_state') WHERE name = 'until_done_message_id'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'watch_web_until_done_result'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'watch_web_session_state_until_done_task_id')
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            },
        )
        .expect("retried migration state should be queryable");

    assert_eq!(
        (migration_failed, after_failure, after_retry,),
        (
            true,
            (42_i64, false, false, false, true),
            (current_version(), current_version(), true, true, true),
        ),
    );
}

#[rstest]
fn adds_one_time_permission_approvals_to_version_twenty_five_database(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..25])
        .to_latest(&mut connection)
        .expect("version twenty five schema should be created");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version twenty five database should migrate to one-time permission approvals");
    connection
        .execute(
            "INSERT INTO sessions (session_id, data, rev)
             VALUES ('fixture-session-spruce', '{}', 1)",
            [],
        )
        .expect("fixture session should be inserted");
    connection
        .execute(
            "INSERT INTO agent_permission_retry_approval (
                session_id, tool_name, tool_input, expires_at
             ) VALUES ('fixture-session-spruce', 'Bash', '{}', 1800000000)",
            [],
        )
        .expect("fixture approval should be inserted");
    connection
        .execute(
            "DELETE FROM sessions WHERE session_id = 'fixture-session-spruce'",
            [],
        )
        .expect("fixture session should be deleted");
    let actual = connection
        .query_row(
            indoc! {"
                SELECT
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_permission_retry_approval'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'agent_permission_retry_approval_match'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'agent_permission_retry_approval_delete_session'),
                (SELECT COUNT(*) FROM agent_permission_retry_approval WHERE session_id = 'fixture-session-spruce')
            "},
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("one-time permission schema should be queryable");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!(
        (actual, actual_user_version),
        ((true, true, true, 0), current_version()),
    );
}

#[rstest]
fn adds_queued_prompt_message_id_index_to_version_twenty_six_database(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..26])
        .to_latest(&mut connection)
        .expect("version twenty six schema should be created");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version twenty six database should migrate to the queued prompt index");
    let actual = connection
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master
                WHERE type = 'index'
                    AND name = 'watch_web_queued_prompt_session_message_id'
            )",
            [],
            |row| row.get::<_, bool>(0),
        )
        .expect("queued prompt message ID index should be queryable");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!((actual, actual_user_version), (true, current_version()));
}

#[rstest]
fn adds_unreported_stop_peer_cursor_to_version_twenty_seven_database(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..27])
        .to_latest(&mut connection)
        .expect("version twenty seven schema should be created");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version twenty seven database should migrate to the unreported stop schema");
    let actual_schema = connection
        .query_row(
            indoc! {"
                SELECT
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'watch_web_queued_prompt_session_message_id'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_unreported_stop_check'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_unreported_stop_peer_cursor'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'agent_unreported_stop_peer_cursor_delete_session')
            "},
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("cursor migration schema should be queryable");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!(
        (actual_schema, actual_user_version),
        ((true, false, true, true), current_version()),
    );
}

#[rstest]
fn adds_deferred_unreported_stop_records_to_version_thirty_two_database(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..32])
        .to_latest(&mut connection)
        .expect("version thirty two schema should be created");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version thirty two database should add deferred stop records");
    let actual_schema = connection
        .query_row(
            indoc! {"
                SELECT
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_deferred_unreported_stop'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'agent_deferred_unreported_stop_delete_session')
            "},
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("deferred stop schema should be queryable");

    assert_eq!(actual_schema, (true, true));
}

#[rstest]
fn adds_folded_todo_columns_to_version_twenty_eight_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..28])
        .to_latest(&mut connection)
        .expect("version twenty eight schema should be created");
    connection
        .execute(
            "INSERT INTO agent_todo (session_id, seq, title, created_at)
             VALUES ('fixture-session-maple', 1, 'Review a sample update', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("existing todo should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version twenty eight database should migrate to folded todo columns");
    let actual = connection
        .query_row(
            "SELECT title, folded, added_folded FROM agent_todo WHERE session_id = 'fixture-session-maple'",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, bool>(2)?)),
        )
        .expect("existing todo and folded defaults should be queryable");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!(
        (actual, actual_user_version),
        (
            ("Review a sample update".to_owned(), false, false),
            current_version()
        )
    );
}

#[rstest]
fn adds_action_event_kind_to_version_thirty_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..30])
        .to_latest(&mut connection)
        .expect("version thirty schema should be created");
    connection
        .execute(
            "INSERT INTO watch_web_queued_prompt (
                session_id, message_id, content, attachments, sent_at, resolved
             ) VALUES (
                'fixture-session', 'fixture-message-cyan', 'Existing prompt.', '[]',
                '2026-01-01T00:00:00Z', 0
             )",
            [],
        )
        .expect("existing queued prompt should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version thirty database should migrate to action event kinds");
    connection
        .execute(
            "INSERT INTO watch_web_queued_prompt (session_id, content, sent_at)
             VALUES ('fixture-session', 'Prompt from an older writer.', '2026-01-01T00:00:01Z')",
            [],
        )
        .expect("older writer should omit the nullable action event kind");
    let actual = connection
        .prepare(
            "SELECT message_id, content, action_event_kind
             FROM watch_web_queued_prompt ORDER BY id",
        )
        .expect("migrated queued prompt query should prepare")
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .expect("queued prompts should be queryable")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("queued prompts should deserialize");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!(
        (actual, actual_user_version),
        (
            vec![
                (
                    Some("fixture-message-cyan".to_owned()),
                    "Existing prompt.".to_owned(),
                    None,
                ),
                (None, "Prompt from an older writer.".to_owned(), None),
            ],
            current_version(),
        ),
    );
}

#[rstest]
fn adds_permission_request_time_to_version_nine_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..9])
        .to_latest(&mut connection)
        .expect("master migrations should create the version nine schema");
    let initial_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");
    connection
        .execute(
            "INSERT INTO agent_decision (
                session_id, seq, title, why, considered, easy_to_change, created_at
            ) VALUES (
                'sample-session', 1, 'sample choice', 'sample reason',
                'sample alternative', 'sample change', '2026-01-01T00:00:00Z'
            )",
            [],
        )
        .expect("version nine decision row should be inserted");
    connection
        .execute(
            "INSERT INTO watch_web_peer_out_message (
                from_session_id, to_session_id, content, sent_at
            ) VALUES (
                'fixture-sender', 'fixture-target', 'A fictional peer message.', '2026-01-01T00:00:00Z'
            )",
            [],
        )
        .expect("version nine peer message should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version nine database should migrate to the permission mailbox schema");
    let actual = connection
        .query_row(
            indoc! {
                "
                SELECT
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'watch_web_peer_out_message'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'watch_web_peer_out_message_sender_target_time'),
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_session_state') WHERE name = 'primary_task_id'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'permission_request_decision'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'permission_request_decision_session_agent'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'permission_request_decision_delete_session'),
                EXISTS(SELECT 1 FROM pragma_table_info('permission_request_decision') WHERE name = 'answers' AND [notnull] = 0),
                EXISTS(SELECT 1 FROM pragma_table_info('permission_request_decision') WHERE name = 'requested_at' AND [notnull] = 0),
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_peer_out_message') WHERE name = 'failed' AND [notnull] = 1),
                (SELECT failed FROM watch_web_peer_out_message WHERE from_session_id = 'fixture-sender'),
                (SELECT title || ':' || why FROM agent_decision LIMIT 1)
                "
            },
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                ))
            },
        )
        .expect("peer schema and retained decision row should be queryable");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!(
        (initial_user_version, actual, actual_user_version),
        (
            9,
            (
                true,
                true,
                true,
                true,
                true,
                true,
                true,
                true,
                true,
                Some(0_i64),
                Some("sample choice:sample reason".to_string())
            ),
            current_version(),
        ),
    );
}
#[rstest]
fn adds_session_replacement_table_to_version_eighteen_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..18])
        .to_latest(&mut connection)
        .expect("version eighteen schema should be created");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version eighteen database should migrate to the latest schema");
    let actual = connection
        .query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM sqlite_master
                 WHERE type = 'table' AND name = 'session_replacement'
             )",
            [],
            |row| row.get::<_, bool>(0),
        )
        .expect("replacement table should be queryable");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!((actual, actual_user_version), (true, current_version()));
}

#[rstest]
fn adds_proposal_resolution_and_comment_to_version_nineteen_database(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..19])
        .to_latest(&mut connection)
        .expect("version nineteen schema should be created");
    connection
        .execute(
            "INSERT INTO agent_proposal (session_id, seq, body, created_at)
             VALUES ('fixture-session', 1, '{}', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("version nineteen proposal should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version nineteen database should migrate to the latest schema");
    let actual = connection
        .query_row(
            "SELECT resolution, comment,
                    EXISTS(SELECT 1 FROM pragma_table_info('agent_proposal') WHERE name = 'resolution'),
                    EXISTS(SELECT 1 FROM pragma_table_info('agent_proposal') WHERE name = 'comment')
             FROM agent_proposal WHERE session_id = 'fixture-session' AND seq = 1",
            [],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            },
        )
        .expect("legacy proposal and new columns should be queryable");
    let actual_user_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("database migration version should be readable");

    assert_eq!(
        (actual, actual_user_version),
        ((None, None, true, true), current_version())
    );
}

#[rstest]
fn treats_resolved_denials_in_version_twenty_four_database_as_approved(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..24])
        .to_latest(&mut connection)
        .expect("version twenty four schema should be created");
    connection
        .execute(
            "INSERT INTO agent_permission_denied (
                session_id, seq, tool_name, tool_input, created_at, resolved_at
             ) VALUES (
                'fixture-session', 1, 'Bash', '{}',
                '2026-01-01T00:00:00Z', '2026-01-01T00:01:00Z'
             )",
            [],
        )
        .expect("legacy resolved denial should be inserted");
    drop(connection);

    let operations = super::super::open_connection(temp_dir.path())
        .and_then(|_| {
            super::super::permission_denied_operations(temp_dir.path(), "fixture-session")
        })
        .expect("legacy denial should be readable after migration");

    assert_eq!(
        operations
            .iter()
            .map(|operation| (operation.resolved_at.is_some(), operation.resolution))
            .collect::<Vec<_>>(),
        vec![(
            true,
            Some(super::super::PermissionDeniedResolution::Approved)
        )],
    );
}

#[rstest]
fn resolves_legacy_queued_prompts_without_message_ids(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..16])
        .to_latest(&mut connection)
        .expect("version sixteen migrations should create the message id schema");
    connection
        .execute(
            indoc! {"
                INSERT INTO watch_web_queued_prompt (
                session_id, content, sent_at, message_id
                ) VALUES
                ('fixture-session', 'Legacy prompt.', '2026-01-01T00:00:00Z', NULL),
                ('fixture-session', 'New prompt.', '2026-01-01T00:00:01Z', 'fixture-message-cyan')",
            },
            [],
        )
        .expect("legacy and id-bearing queued prompts should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version sixteen database should migrate to the current schema");
    connection
        .execute(
            indoc! {"
                INSERT INTO watch_web_queued_prompt (session_id, content, sent_at)
                VALUES ('fixture-session', 'Old writer prompt.', '2026-01-01T00:00:02Z')
            "},
            [],
        )
        .expect("old writer should be able to insert into the migrated schema");
    let actual = connection
        .prepare(indoc! {"
                SELECT message_id, resolved, attachments
                FROM watch_web_queued_prompt ORDER BY id
            "})
        .expect("queued prompt migration query should prepare")
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .expect("queued prompts should be queryable")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("queued prompts should deserialize");

    assert_eq!(
        actual,
        vec![
            (None, 1, "[]".to_string()),
            (
                Some("fixture-message-cyan".to_string()),
                0,
                "[]".to_string()
            ),
            (None, 1, "[]".to_string()),
        ],
    );
}

#[rstest]
fn adds_todo_resolution_to_master_version_fourteen_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..14])
        .to_latest(&mut connection)
        .expect("master migration fourteen schema should be created");
    connection
        .execute(
            indoc! {"
                INSERT INTO agent_todo (
                    session_id, seq, title, created_at, completed_at, comment
                ) VALUES (
                    'sample-session', 1, 'Task', '2026-01-01T00:00:00Z',
                    '2026-01-02T00:00:00Z', 'Already handled'
                )
            "},
            [],
        )
        .expect("completed todo should be inserted before migration fifteen");
    drop(connection);

    let todos = super::super::agent_todos(temp_dir.path(), "sample-session")
        .expect("master version fourteen database should migrate and load todos");

    assert_eq!(
        todos,
        vec![super::super::AgentTodo {
            session_id: "sample-session".to_string(),
            seq: 1,
            title: "Task".to_string(),
            detail: None,
            folded: false,
            added_folded: false,
            created_at: chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                .unwrap()
                .to_utc(),
            completed_at: Some(
                chrono::DateTime::parse_from_rfc3339("2026-01-02T00:00:00Z")
                    .unwrap()
                    .to_utc(),
            ),
            resolution: Some(super::super::TodoResolution::Completed),
            withdrawal_reason: None,
            comment: Some("Already handled".to_string()),
        }],
    );
}

#[rstest]
fn adds_agent_file_schema_to_version_seventeen_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..17])
        .to_latest(&mut connection)
        .expect("version seventeen schema should be created");
    let initial_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("initial migration version should be readable");

    migrate_if_needed(&mut connection).expect("version seventeen database should upgrade");

    let file_schema = connection
        .query_row(
            "SELECT
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_file'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'agent_file_session_id_created_at'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'agent_file_delete_session')",
            [],
            |row| {
                Ok((
                    row.get::<_, bool>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .expect("file schema objects should be queryable");
    let final_version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("final migration version should be readable");

    assert_eq!(
        (initial_version, file_schema, final_version),
        (17, (true, true, true), current_version()),
    );
}

#[rstest]
fn adds_vibe_setting_revision_to_version_twenty_two_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..22])
        .to_latest(&mut connection)
        .expect("version twenty-two schema should be created");
    connection
        .execute(
            "INSERT INTO sessions (session_id, data, rev) VALUES ('fixture-session', '{}', 0)",
            [],
        )
        .expect("session row should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version twenty-two database should migrate");
    connection
        .execute(
            "INSERT INTO session_vibe_setting_revision (session_id, revision)
             VALUES ('fixture-session', 'fixture-token')",
            [],
        )
        .expect("vibe revision row should be inserted");
    connection
        .execute(
            "DELETE FROM sessions WHERE session_id = 'fixture-session'",
            [],
        )
        .expect("session row should be deleted");
    let actual = connection
        .query_row(
            "SELECT
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'session_vibe_setting_revision'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'session_vibe_setting_revision_delete_session'),
                EXISTS(SELECT 1 FROM session_vibe_setting_revision WHERE session_id = 'fixture-session'),
                (SELECT user_version FROM pragma_user_version)",
            [],
            |row| {
                Ok((
                    row.get::<_, bool>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .expect("vibe revision schema should be queryable");

    assert_eq!(actual, (true, true, false, current_version()));
}

#[rstest]
fn adds_pane_binding_state_to_version_thirty_four_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..34])
        .to_latest(&mut connection)
        .expect("version thirty-four schema should be created");
    connection
        .execute(
            "INSERT INTO sessions (session_id, data, rev) VALUES ('fixture-session-cedar', '{}', 0)",
            [],
        )
        .expect("session row should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version thirty-four database should migrate");
    connection
        .execute(
            indoc! {"
                INSERT INTO agent_session_pane_binding_state (session_id, has_parent_agent)
                VALUES ('fixture-session-cedar', 1)
            "},
            [],
        )
        .expect("pane binding state should be inserted");
    connection
        .execute(
            "DELETE FROM sessions WHERE session_id = 'fixture-session-cedar'",
            [],
        )
        .expect("session row should be deleted");
    let actual = connection
        .query_row(
            indoc! {"
                SELECT
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_session_pane_binding_state'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'agent_session_pane_binding_state_delete_session'),
                EXISTS(SELECT 1 FROM agent_session_pane_binding_state WHERE session_id = 'fixture-session-cedar'),
                (SELECT \"notnull\" = 1 FROM pragma_table_info('agent_session_pane_binding_state') WHERE name = 'has_parent_agent'),
                (SELECT user_version FROM pragma_user_version)
            "},
            [],
            |row| {
                Ok((
                    row.get::<_, bool>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .expect("pane binding state schema should be queryable");

    assert_eq!(actual, (true, true, false, true, current_version()));
}

#[rstest]
fn adds_withdrawal_reasons_to_version_thirty_five_database(database_fixture: DatabaseFixture) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..35])
        .to_latest(&mut connection)
        .expect("version thirty-five schema should be created");
    connection
        .execute(
            "INSERT INTO sessions (session_id, data, rev) VALUES ('fixture-session-elm', '{}', 0)",
            [],
        )
        .expect("session row should be inserted");
    connection
        .execute(
            indoc! {"
                INSERT INTO agent_todo (
                    session_id, seq, title, detail, created_at, completed_at, comment,
                    folded, added_folded, resolution
                ) VALUES (
                    'fixture-session-elm', 1, 'Legacy task', NULL,
                    '2026-01-01T00:00:00Z', '2026-01-02T00:00:00Z', 'Legacy note',
                    0, 0, 'withdrawn'
                )
            "},
            [],
        )
        .expect("legacy todo should be inserted");
    connection
        .execute(
            indoc! {"
                INSERT INTO agent_proposal (
                    session_id, seq, body, created_at, answer, resolved_at, resolution, comment
                ) VALUES (
                    'fixture-session-elm', 1, '{\"title\":\"Legacy choice\"}',
                    '2026-01-01T00:00:00Z', NULL, '2026-01-02T00:00:00Z',
                    'withdrawn', 'Legacy note'
                )
            "},
            [],
        )
        .expect("legacy proposal should be inserted");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version thirty-five database should migrate");
    let actual = (
        super::super::agent_todos(temp_dir.path(), "fixture-session-elm")
            .expect("legacy todo should load"),
        super::super::agent_proposals(temp_dir.path(), "fixture-session-elm")
            .expect("legacy proposal should load"),
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .expect("database version should be readable"),
    );
    assert_eq!(
        actual,
        (
            vec![super::super::AgentTodo {
                session_id: "fixture-session-elm".to_string(),
                seq: 1,
                title: "Legacy task".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                created_at: chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                    .unwrap()
                    .to_utc(),
                completed_at: Some(
                    chrono::DateTime::parse_from_rfc3339("2026-01-02T00:00:00Z")
                        .unwrap()
                        .to_utc(),
                ),
                resolution: Some(super::super::TodoResolution::Withdrawn),
                withdrawal_reason: None,
                comment: Some("Legacy note".to_string()),
            }],
            vec![super::super::AgentProposal {
                session_id: "fixture-session-elm".to_string(),
                seq: 1,
                body: r#"{"title":"Legacy choice"}"#.to_string(),
                created_at: chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
                    .unwrap()
                    .to_utc(),
                answer: None,
                resolved_at: Some(
                    chrono::DateTime::parse_from_rfc3339("2026-01-02T00:00:00Z")
                        .unwrap()
                        .to_utc(),
                ),
                resolution: Some(super::super::ProposalResolution::Withdrawn),
                withdrawal_reason: None,
                comment: Some("Legacy note".to_string()),
            }],
            current_version(),
        ),
    );
}

#[rstest]
fn adds_delivery_tracking_columns_to_version_thirty_six_database(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..36])
        .to_latest(&mut connection)
        .expect("version thirty-six schema should be created");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version thirty-six database should migrate");
    let columns = connection
        .query_row(
            "SELECT
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_queued_prompt') WHERE name = 'receiver_pid'),
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_queued_prompt') WHERE name = 'resend_message_id')",
            [],
            |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
        )
        .expect("queued prompt delivery columns should be queryable");
    let actual = (
        columns,
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .expect("database version should be readable"),
    );

    assert_eq!(actual, ((true, true), current_version()));
}

#[rstest]
fn adds_until_done_delivery_tracking_to_version_forty_two_database(
    database_fixture: DatabaseFixture,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    Migrations::from_slice(&RELEASED_MIGRATION_PREFIX[..42])
        .to_latest(&mut connection)
        .expect("version forty-two schema should be created");
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("version forty-two database should migrate");
    let actual = connection
        .query_row(
            "SELECT
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_session_state') WHERE name = 'until_done_message_id'),
                EXISTS(SELECT 1 FROM pragma_table_info('watch_web_session_state') WHERE name = 'until_done_message_sent_at'),
                EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'watch_web_session_state_until_done_task_id')",
            [],
            |row| {
                Ok((
                    row.get::<_, bool>(0)?,
                    row.get::<_, bool>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .expect("until-done delivery schema should be queryable");
    let actual = (
        actual,
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .expect("database version should be readable"),
    );

    assert_eq!(actual, ((true, true, true), current_version()));
}

#[rstest]
#[case::new_database(None, false)]
#[case::legacy_version_forty_two(Some(42), true)]
#[case::legacy_version_forty_three(Some(43), true)]
#[case::released_version_forty_six(Some(PREVIOUS_RELEASED_MIGRATION_COUNT), false)]
fn migrates_session_database_after_migration_order_change(
    database_fixture: DatabaseFixture,
    #[case] starting_version: Option<usize>,
    #[case] legacy_migration_order: bool,
) {
    let DatabaseFixture {
        temp_dir,
        mut connection,
    } = database_fixture;
    if let Some(starting_version) = starting_version {
        let released_migrations = if legacy_migration_order {
            released_migration_entries(starting_version)
        } else {
            RELEASED_MIGRATION_PREFIX[..starting_version].to_vec()
        };
        Migrations::from_slice(&released_migrations)
            .to_latest(&mut connection)
            .expect("released migration prefix should create the starting schema");
    }
    drop(connection);

    let connection = super::super::open_connection(temp_dir.path())
        .expect("released and new databases should migrate");
    connection
        .execute_batch(indoc! {"
            INSERT INTO sessions (session_id, data, rev)
                VALUES ('fixture-session-migration', '{}', 1);
            INSERT INTO watch_web_until_done_result (
                session_id, task_id, outcome, targets, occurred_at
            ) VALUES (
                'fixture-session-migration', 'fixture-task-migration', 'completed', '[]', '2026-01-01T00:00:00Z'
            );
            INSERT INTO watch_web_until_done_needs_action (session_id, task_id)
                VALUES ('fixture-session-migration', 'fixture-task-migration');
            DELETE FROM sessions WHERE session_id = 'fixture-session-migration';
        "})
        .expect("until-done records should be removed with their session");
    let actual = connection
        .query_row(
            indoc! {"
                SELECT
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'watch_web_until_done_result'),
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'watch_web_until_done_needs_action'),
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'watch_web_until_done_result_session_id_id'),
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'watch_web_until_done_result_delete_session'),
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'watch_web_until_done_needs_action_delete_session'),
                    EXISTS(SELECT 1 FROM pragma_table_info('watch_web_session_state') WHERE name = 'until_done_message_id'),
                    EXISTS(SELECT 1 FROM pragma_table_info('watch_web_session_state') WHERE name = 'until_done_message_sent_at'),
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'watch_web_session_state_until_done_task_id'),
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'agent_review_state'),
                    EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = 'agent_review_state_delete_session'),
                    (SELECT COUNT(*) FROM watch_web_until_done_result WHERE session_id = 'fixture-session-migration'),
                    (SELECT COUNT(*) FROM watch_web_until_done_needs_action WHERE session_id = 'fixture-session-migration'),
                    (SELECT COUNT(*) FROM agent_schema_migration),
                    EXISTS(SELECT 1 FROM agent_schema_migration WHERE name = 'create_agent_review_state')
            "},
            [],
            |row| {
                Ok((
                    [
                        row.get::<_, bool>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, bool>(4)?,
                        row.get::<_, bool>(5)?,
                        row.get::<_, bool>(6)?,
                        row.get::<_, bool>(7)?,
                        row.get::<_, bool>(8)?,
                        row.get::<_, bool>(9)?,
                    ],
                    [
                        row.get::<_, i64>(10)?,
                        row.get::<_, i64>(11)?,
                        row.get::<_, i64>(12)?,
                    ],
                    row.get::<_, bool>(13)?,
                ))
            },
        )
        .expect("session database schema should be queryable");
    let actual = (
        actual,
        connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .expect("database migration version should be readable"),
    );

    assert_eq!(
        actual,
        (
            (
                [true, true, true, true, true, true, true, true, true, true],
                [0, 0, current_version()],
                true,
            ),
            current_version(),
        ),
    );
}

#[rstest]
fn deleting_a_session_removes_its_review_state(database_fixture: DatabaseFixture) {
    let DatabaseFixture { mut connection, .. } = database_fixture;
    migrate_if_needed(&mut connection).expect("new database should apply all named migrations");

    connection
        .execute_batch(indoc! {"
            INSERT INTO sessions (session_id, data, rev) VALUES ('fixture-session', '{}', 0);
            INSERT INTO agent_review_state (session_id, pane_id, has_editors, shown)
                VALUES ('fixture-session', '%7', 0, 'fixture-review');
            DELETE FROM sessions WHERE session_id = 'fixture-session';
        "})
        .expect("session should be inserted and deleted");
    let actual = connection
        .query_row("SELECT COUNT(*) FROM agent_review_state", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("review state count should be queryable");

    assert_eq!(actual, 0);
}

#[rstest]
#[case::exemption_applied("create_agent_pane_release_exemption")]
#[case::exemption_not_applied("add_watch_web_leftover_processes")]
fn removes_the_pane_release_exemption(
    mut database_fixture: DatabaseFixture,
    #[case] last_applied: &str,
) {
    let connection = &mut database_fixture.connection;
    let applied = MIGRATION_ENTRIES
        .iter()
        .position(|migration| migration.name == last_applied)
        .expect("last applied migration");
    migrate_named_entries(connection, &MIGRATION_ENTRIES[..=applied]).expect("previous schema");

    migrate_if_needed(connection).expect("migrate");

    let remaining = connection
        .prepare("SELECT name FROM sqlite_master WHERE name LIKE 'agent_pane_release%'")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()
        })
        .expect("schema");
    assert_eq!(remaining, Vec::<String>::new());
}

#[rstest]
fn keeps_back_the_held_messages_of_already_failed_turns(mut database_fixture: DatabaseFixture) {
    let connection = &mut database_fixture.connection;
    let applied = MIGRATION_ENTRIES
        .iter()
        .position(|migration| migration.name == "fix_engine_of_codex_sessions")
        .expect("last applied migration");
    migrate_named_entries(connection, &MIGRATION_ENTRIES[..=applied]).expect("previous schema");
    connection
        .execute_batch(indoc! {r#"
            INSERT INTO sessions (session_id, data, rev) VALUES
                ('failed-session', '{"status":"failed"}', 0),
                ('stopped-session', '{"status":"stopped"}', 0),
                ('asking-session',
                    '{"status":"waiting_input","status_after_permission":"failed"}', 0);
            INSERT INTO watch_web_queued_prompt
                (session_id, message_id, content, attachments, sent_at, hold_state, resolved)
            VALUES
                ('failed-session', 'a', 'held', '[]', '2026-01-01T00:00:00+00:00', 'held', 0),
                ('failed-session', 'b', 'sent', '[]', '2026-01-01T00:00:00+00:00', NULL, 0),
                ('stopped-session', 'c', 'held', '[]', '2026-01-01T00:00:00+00:00', 'held', 0),
                ('asking-session', 'd', 'held', '[]', '2026-01-01T00:00:00+00:00', 'held', 0);
        "#})
        .expect("prompts");

    migrate_if_needed(connection).expect("migrate");

    let rows = connection
        .prepare(
            "SELECT message_id, awaiting_turn FROM watch_web_queued_prompt ORDER BY message_id",
        )
        .and_then(|mut statement| {
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<(String, bool)>>>()
        })
        .expect("prompts");
    let row = |id: &str, awaiting_turn| (id.to_string(), awaiting_turn);
    assert_eq!(
        rows,
        vec![
            row("a", true),
            row("b", false),
            row("c", false),
            row("d", true)
        ],
    );
}

#[rstest]
fn corrects_the_engine_of_misrecorded_codex_sessions(mut database_fixture: DatabaseFixture) {
    let connection = &mut database_fixture.connection;
    let applied = MIGRATION_ENTRIES
        .iter()
        .position(|migration| migration.name == "create_watch_web_passed_prompt")
        .expect("last applied migration");
    migrate_named_entries(connection, &MIGRATION_ENTRIES[..=applied]).expect("previous schema");
    connection
        .execute_batch(indoc! {r#"
            INSERT INTO sessions (session_id, data, rev) VALUES
                ('00000000-0000-7000-8000-000000000001', '{"engine":"claude"}', 0),
                ('00000000-0000-7000-8000-000000000002', '{}', 0),
                ('00000000-0000-7000-8000-000000000003', '{"engine":"codex"}', 0),
                ('00000000-0000-7000-8000-000000000004', 'broken', 0),
                ('00000000-0000-4000-8000-000000000005', '{"engine":"claude"}', 0),
                ('session-id', '{"engine":"claude"}', 0);
            UPDATE session_store_meta SET value = '5' WHERE key = 'revision';
        "#})
        .expect("sessions");

    migrate_if_needed(connection).expect("migrate");

    let rows = connection
        .prepare("SELECT session_id, data, rev FROM sessions ORDER BY session_id")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<Vec<(String, String, i64)>>>()
        })
        .expect("sessions");
    let row = |id: &str, data: &str, rev| (id.to_string(), data.to_string(), rev);
    assert_eq!(
        rows,
        vec![
            row(
                "00000000-0000-4000-8000-000000000005",
                r#"{"engine":"claude"}"#,
                0
            ),
            row(
                "00000000-0000-7000-8000-000000000001",
                r#"{"engine":"codex"}"#,
                6
            ),
            row(
                "00000000-0000-7000-8000-000000000002",
                r#"{"engine":"codex"}"#,
                6
            ),
            row(
                "00000000-0000-7000-8000-000000000003",
                r#"{"engine":"codex"}"#,
                0
            ),
            row("00000000-0000-7000-8000-000000000004", "broken", 0),
            row("session-id", r#"{"engine":"claude"}"#, 0),
        ],
    );
}

#[rstest]
fn removes_codex_desktop_sessions_and_their_watch_web_state(mut database_fixture: DatabaseFixture) {
    let connection = &mut database_fixture.connection;
    let migration_index = MIGRATION_ENTRIES
        .iter()
        .position(|migration| migration.name == "remove_codex_desktop_sessions")
        .expect("Codex Desktop migration");
    migrate_named_entries(connection, &MIGRATION_ENTRIES[..migration_index])
        .expect("previous schema");
    connection
        .execute_batch(indoc! {r#"
            INSERT INTO sessions (session_id, data, rev) VALUES
                ('codex-ended',
                    '{"engine":"codex","tmux_info":null,"launch_id":null,"label":null,"ancestor_session_ids":[],"status":"ended"}', 0),
                ('codex-active',
                    '{"engine":"codex","tmux_info":null,"launch_id":null,"label":null,"ancestor_session_ids":[],"status":"waiting_input"}', 0),
                ('codex-pending-todo',
                    '{"engine":"codex","tmux_info":null,"launch_id":null,"label":null,"ancestor_session_ids":[]}', 0),
                ('codex-completed-todo',
                    '{"engine":"codex","tmux_info":null,"launch_id":null,"label":null,"ancestor_session_ids":[]}', 0),
                ('codex-pane',
                    '{"engine":"codex","tmux_info":{"pane_id":"fixture-pane"},"launch_id":null,"label":null,"ancestor_session_ids":[]}', 0),
                ('codex-launch',
                    '{"engine":"codex","tmux_info":null,"launch_id":"fixture-launch","label":null,"ancestor_session_ids":[]}', 0),
                ('codex-label',
                    '{"engine":"codex","tmux_info":null,"launch_id":null,"label":"fixture-label","ancestor_session_ids":[]}', 0),
                ('codex-parent',
                    '{"engine":"codex","tmux_info":null,"launch_id":null,"label":null,"ancestor_session_ids":["fixture-parent"]}', 0),
                ('codex-missing-ancestors',
                    '{"engine":"codex","tmux_info":null,"launch_id":null,"label":null}', 0),
                ('claude-session',
                    '{"engine":"claude","tmux_info":null,"launch_id":null,"label":null,"ancestor_session_ids":[]}', 0),
                ('broken-session', 'not-json', 0);
            UPDATE session_store_meta SET value = '8' WHERE key = 'revision';
            INSERT INTO watch_web_session_state (session_id) VALUES
                ('codex-ended'), ('codex-completed-todo'), ('codex-pending-todo'), ('codex-pane');
            INSERT INTO watch_web_queued_prompt (session_id, content, sent_at) VALUES
                ('codex-ended', 'remove', 'fixture-time'),
                ('codex-completed-todo', 'remove', 'fixture-time'),
                ('codex-pending-todo', 'keep', 'fixture-time'),
                ('codex-pane', 'keep', 'fixture-time');
            INSERT INTO watch_web_peer_out_message
                (from_session_id, to_session_id, content, sent_at) VALUES
                ('codex-ended', 'fixture-target', 'remove', 'fixture-time'),
                ('codex-completed-todo', 'fixture-target', 'remove', 'fixture-time'),
                ('codex-pending-todo', 'fixture-target', 'keep', 'fixture-time'),
                ('codex-pane', 'fixture-target', 'keep', 'fixture-time');
            INSERT INTO agent_decision
                (session_id, seq, title, why, considered, easy_to_change, created_at) VALUES
                ('codex-ended', 1, 'remove', 'fixture', '[]', 'yes', 'fixture-time'),
                ('codex-completed-todo', 1, 'remove', 'fixture', '[]', 'yes', 'fixture-time'),
                ('codex-pending-todo', 1, 'keep', 'fixture', '[]', 'yes', 'fixture-time'),
                ('codex-pane', 1, 'keep', 'fixture', '[]', 'yes', 'fixture-time');
            INSERT INTO agent_todo (session_id, seq, title, created_at, completed_at) VALUES
                ('codex-pending-todo', 1, 'keep', 'fixture-time', NULL),
                ('codex-completed-todo', 1, 'remove', 'fixture-time', 'fixture-time');
        "#})
        .expect("sessions and related state");

    migrate_if_needed(connection).expect("migration");

    let read_values = |sql: &str| {
        connection
            .prepare(sql)
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()
            })
            .expect("migration output should be queryable")
    };
    let actual = (
        read_values("SELECT session_id FROM sessions ORDER BY session_id"),
        read_values("SELECT value FROM session_store_meta WHERE key = 'revision'"),
        read_values("SELECT session_id FROM watch_web_session_state ORDER BY session_id"),
        read_values(
            "SELECT session_id || ':' || content FROM watch_web_queued_prompt ORDER BY session_id",
        ),
        read_values(
            "SELECT from_session_id || ':' || content FROM watch_web_peer_out_message ORDER BY from_session_id",
        ),
        read_values("SELECT session_id || ':' || title FROM agent_decision ORDER BY session_id"),
        read_values(
            "SELECT session_id || ':' || COALESCE(completed_at, 'incomplete')
             FROM agent_todo ORDER BY session_id",
        ),
    );
    assert_eq!(
        actual,
        (
            vec![
                "broken-session".to_string(),
                "claude-session".to_string(),
                "codex-label".to_string(),
                "codex-launch".to_string(),
                "codex-missing-ancestors".to_string(),
                "codex-pane".to_string(),
                "codex-parent".to_string(),
                "codex-pending-todo".to_string(),
            ],
            vec!["9".to_string()],
            vec!["codex-pane".to_string(), "codex-pending-todo".to_string()],
            vec![
                "codex-pane:keep".to_string(),
                "codex-pending-todo:keep".to_string(),
            ],
            vec![
                "codex-pane:keep".to_string(),
                "codex-pending-todo:keep".to_string(),
            ],
            vec![
                "codex-pane:keep".to_string(),
                "codex-pending-todo:keep".to_string(),
            ],
            vec!["codex-pending-todo:incomplete".to_string()],
        ),
    );
}

#[rstest]
fn preserves_revision_when_no_codex_desktop_session_exists(mut database_fixture: DatabaseFixture) {
    let connection = &mut database_fixture.connection;
    let migration_index = MIGRATION_ENTRIES
        .iter()
        .position(|migration| migration.name == "remove_codex_desktop_sessions")
        .expect("Codex Desktop migration");
    migrate_named_entries(connection, &MIGRATION_ENTRIES[..migration_index])
        .expect("previous schema");
    connection
        .execute_batch(indoc! {r#"
            INSERT INTO sessions (session_id, data, rev) VALUES
                ('codex-pane',
                    '{"engine":"codex","tmux_info":{"pane_id":"fixture-pane"},"launch_id":null,"label":null,"ancestor_session_ids":[]}', 0);
            UPDATE session_store_meta SET value = '8' WHERE key = 'revision';
        "#})
        .expect("sessions");

    migrate_if_needed(connection).expect("migration");

    let actual = connection
        .query_row(
            "SELECT session_store_meta.value, sessions.session_id
             FROM session_store_meta CROSS JOIN sessions
             WHERE session_store_meta.key = 'revision'",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .expect("revision and session should remain queryable");
    assert_eq!(actual, ("8".to_string(), "codex-pane".to_string()));
}

#[rstest]
fn adds_session_revision_index_without_changing_existing_sessions(
    mut database_fixture: DatabaseFixture,
) {
    fn session_rows(connection: &Connection) -> Vec<(String, String, i64)> {
        let mut statement = connection
            .prepare("SELECT session_id, data, rev FROM sessions ORDER BY rowid")
            .expect("session rows should be queryable");
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .expect("session rows should be readable")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("session rows should be collected")
    }

    let connection = &mut database_fixture.connection;
    let migration_index = MIGRATION_ENTRIES
        .iter()
        .position(|migration| migration.name == "add_sessions_rev_session_id_index")
        .expect("session revision index migration");
    migrate_named_entries(connection, &MIGRATION_ENTRIES[..migration_index])
        .expect("previous schema");
    connection
        .execute_batch(
            "INSERT INTO sessions (session_id, data, rev) VALUES
                ('fixture-session-maple', '{\"fixture\":\"maple\"}', 11),
                ('fixture-session-cedar', '{\"fixture\":\"cedar\"}', 17);",
        )
        .expect("fixture sessions should be inserted");
    let before = session_rows(connection);

    migrate_if_needed(connection).expect("session revision index migration should apply");

    let after = session_rows(connection);
    let index_exists = connection
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master
                WHERE type = 'index' AND name = 'sessions_rev_session_id'
            )",
            [],
            |row| row.get::<_, bool>(0),
        )
        .expect("index should be queryable");
    let index_columns = {
        let mut statement = connection
            .prepare("PRAGMA index_info(sessions_rev_session_id)")
            .expect("index columns should be queryable");
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(2)?)))
            .expect("index columns should be readable")
            .collect::<rusqlite::Result<Vec<(i64, String)>>>()
            .expect("index columns should be collected")
    };
    let expected_rows = vec![
        (
            "fixture-session-maple".to_owned(),
            "{\"fixture\":\"maple\"}".to_owned(),
            11,
        ),
        (
            "fixture-session-cedar".to_owned(),
            "{\"fixture\":\"cedar\"}".to_owned(),
            17,
        ),
    ];

    assert_eq!(
        (before, after, index_exists, index_columns),
        (
            expected_rows.clone(),
            expected_rows,
            true,
            vec![(0, "rev".to_owned()), (1, "session_id".to_owned())],
        ),
    );
}
