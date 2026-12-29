use std::ffi::c_int;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, backup::Backup};

use crate::commands::agent::{process_self_check, store};
use crate::shared::{config, dirs};

pub(super) fn run() -> Result<()> {
    let source_sessions_dir = store::sessions_dir()
        .context("session database check failed: finding session directory")?;
    let config_dir = dirs::config_dir().map(|directory| directory.join("armyknife"));
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    run_with(&source_sessions_dir, config_dir.as_deref(), &mut stdout)
}

fn run_with(
    source_sessions_dir: &Path,
    config_dir: Option<&Path>,
    output: &mut impl Write,
) -> Result<()> {
    let temporary_directory = tempfile::Builder::new()
        .prefix("armyknife-doctor-")
        .tempdir()
        .context("creating self-check temporary directory")?;

    let copied_sessions_dir = temporary_directory.path().join("sessions");
    prepare_session_copy(source_sessions_dir, &copied_sessions_dir)
        .context("session database check failed: copying session state")?;
    let connection = store::open_connection(&copied_sessions_dir)
        .context("session database check failed: opening and migrating database copy")?;
    drop(connection);
    writeln!(output, "session database: ok").context("writing self-check result")?;

    let copied_config_dir = temporary_directory.path().join("config");
    if let Some(config_dir) = config_dir {
        copy_config_files(config_dir, &copied_config_dir)
            .context("configuration check failed: copying config files")?;
    } else {
        fs::create_dir_all(&copied_config_dir)
            .context("configuration check failed: creating config copy")?;
    }
    config::load_config_from_dir_with_env(&copied_config_dir)
        .context("configuration check failed: loading copied config")?;
    writeln!(output, "configuration: ok").context("writing self-check result")?;

    process_self_check(&copied_sessions_dir, temporary_directory.path())
        .context("hook event check failed")?;
    writeln!(output, "hook event: ok").context("writing self-check result")?;
    Ok(())
}

fn prepare_session_copy(source_dir: &Path, target_dir: &Path) -> Result<()> {
    fs::create_dir_all(target_dir)
        .with_context(|| format!("creating copied session directory {}", target_dir.display()))?;
    copy_legacy_session_state(source_dir, target_dir)?;

    let source_database = source_dir.join("sessions.db");
    if !source_database.is_file() {
        return Ok(());
    }

    let target_database = target_dir.join("sessions.db");
    let source = Connection::open_with_flags(&source_database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| {
            format!(
                "opening session database {} read-only",
                source_database.display()
            )
        })?;
    let mut target = Connection::open(&target_database).with_context(|| {
        format!(
            "creating session database copy {}",
            target_database.display()
        )
    })?;
    let backup = Backup::new(&source, &mut target).context("starting session database backup")?;
    // One step for all pages: SQLite restarts the copy if the source is written between steps.
    backup
        .run_to_completion(c_int::MAX, Duration::from_millis(10), None)
        .context("copying session database")?;
    Ok(())
}

fn copy_legacy_session_state(source_dir: &Path, target_dir: &Path) -> Result<()> {
    let entries = match fs::read_dir(source_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("reading session directory {}", source_dir.display()));
        }
    };

    for entry in entries {
        let entry = entry?;
        let source = entry.path();
        let target = target_dir.join(entry.file_name());
        let file_type = entry.file_type()?;
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();

        if file_type.is_file()
            && (source
                .extension()
                .is_some_and(|extension| extension == "json")
                || file_name.ends_with(".json.lock"))
        {
            copy_optional_file(&source, &target)?;
        }
    }
    Ok(())
}

fn copy_optional_file(source: &Path, target: &Path) -> Result<()> {
    match fs::copy(source, target) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => {
            Err(error).with_context(|| format!("copying legacy session file {}", source.display()))
        }
    }
}

fn copy_config_files(source_dir: &Path, target_dir: &Path) -> Result<()> {
    fs::create_dir_all(target_dir)
        .with_context(|| format!("creating copied config directory {}", target_dir.display()))?;
    let entries = match fs::read_dir(source_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("reading config directory {}", source_dir.display()));
        }
    };

    for entry in entries {
        let entry = entry?;
        let source = entry.path();
        let extension = source.extension();
        let yaml_file =
            extension.is_some_and(|extension| extension == "yaml" || extension == "yml");
        if yaml_file && fs::metadata(&source)?.is_file() {
            let target = target_dir.join(entry.file_name());
            fs::copy(&source, &target)
                .with_context(|| format!("copying config file {}", source.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use indoc::indoc;
    use rstest::rstest;
    use rusqlite::{Connection, OpenFlags, params};

    use super::{copy_config_files, prepare_session_copy, run_with};

    const SUCCESS_OUTPUT: &str = indoc! {"
        session database: ok
        configuration: ok
        hook event: ok
    "};

    #[derive(Clone, Copy)]
    enum SessionDatabaseScenario {
        NewerVersion,
        Unmigratable,
        Missing,
    }

    #[rstest]
    #[case::newer_release_database(SessionDatabaseScenario::NewerVersion, 0, None, SUCCESS_OUTPUT)]
    #[case::unmigratable_database(
        SessionDatabaseScenario::Unmigratable,
        1,
        Some("session database check failed: opening and migrating database copy"),
        ""
    )]
    #[case::missing_database(SessionDatabaseScenario::Missing, 0, None, SUCCESS_OUTPUT)]
    fn self_check_runs_all_checks_against_a_database_copy(
        #[case] scenario: SessionDatabaseScenario,
        #[case] expected_exit_code: i32,
        #[case] expected_failure: Option<&str>,
        #[case] expected_output: &str,
    ) {
        let root = tempfile::TempDir::new().expect("test directory should be created");
        let source_sessions_dir = root.path().join("real-cache/armyknife/cc/sessions");
        fs::create_dir_all(&source_sessions_dir).expect("source session directory should exist");
        let source_database = source_sessions_dir.join("sessions.db");
        let source_user_version = match scenario {
            SessionDatabaseScenario::NewerVersion => {
                drop(
                    crate::commands::agent::store::open_connection(&source_sessions_dir)
                        .expect("current schema should be created"),
                );
                let connection =
                    Connection::open(&source_database).expect("source database should open");
                connection
                    .execute_batch("CREATE TABLE future_data (value TEXT);")
                    .expect("newer release table should be created");
                let current_version: i64 = connection
                    .pragma_query_value(None, "user_version", |row| row.get(0))
                    .expect("current migration version should be readable");
                let future_version = current_version + 1;
                connection
                    .pragma_update(None, "user_version", future_version)
                    .expect("newer migration version should be stored");
                Some(future_version)
            }
            SessionDatabaseScenario::Unmigratable => {
                let connection = Connection::open(&source_database)
                    .expect("invalid source database should open");
                connection
                    .execute_batch("CREATE TABLE sessions (session_id TEXT PRIMARY KEY);")
                    .expect("incompatible table should be created");
                Some(0)
            }
            SessionDatabaseScenario::Missing => None,
        };

        let mut output = Vec::new();
        let result =
            with_config_environment_cleared(|| run_with(&source_sessions_dir, None, &mut output));
        let (exit_code, failure) = match result {
            Ok(()) => (0, None),
            Err(error) => (1, Some(error.to_string())),
        };
        let output = String::from_utf8(output).expect("self-check output should be UTF-8");
        let actual_source_user_version = if source_database.exists() {
            let connection =
                Connection::open_with_flags(&source_database, OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .expect("source database should remain readable");
            Some(
                connection
                    .pragma_query_value(None, "user_version", |row| row.get(0))
                    .expect("source migration version should remain readable"),
            )
        } else {
            None
        };

        assert_eq!(
            (
                exit_code,
                failure,
                output.as_str(),
                actual_source_user_version
            ),
            (
                expected_exit_code,
                expected_failure.map(str::to_string),
                expected_output,
                source_user_version,
            ),
        );
    }

    #[test]
    fn self_check_names_configuration_failure_after_database_check() {
        let root = tempfile::TempDir::new().expect("test directory should be created");
        let source_sessions_dir = root.path().join("real-cache/armyknife/cc/sessions");
        fs::create_dir_all(&source_sessions_dir).expect("source session directory should exist");
        let config_dir = tempfile::TempDir::new().expect("config directory should be created");
        fs::write(
            config_dir.path().join("doctor.yaml"),
            indoc! {"
                agent:
                  auto_pause:
                    enabled: invalid
            "},
        )
        .expect("invalid config should be written");

        let mut output = Vec::new();
        let result = with_config_environment_cleared(|| {
            run_with(&source_sessions_dir, Some(config_dir.path()), &mut output)
        });
        let (exit_code, failure) = match result {
            Ok(()) => (0, None),
            Err(error) => (1, Some(error.to_string())),
        };
        let output = String::from_utf8(output).expect("self-check output should be UTF-8");

        assert_eq!(
            (exit_code, failure, output.as_str()),
            (
                1,
                Some("configuration check failed: loading copied config".to_string()),
                "session database: ok\n",
            ),
        );
    }

    fn with_config_environment_cleared<T>(operation: impl FnOnce() -> T) -> T {
        let variable_names = std::env::vars()
            .map(|(name, _)| name)
            .filter(|name| name.starts_with("ARMYKNIFE_"))
            .collect::<Vec<_>>();
        let variables = variable_names
            .iter()
            .map(|name| (name.as_str(), None::<&str>))
            .collect::<Vec<_>>();
        temp_env::with_vars(&variables, operation)
    }

    #[test]
    fn session_database_copy_includes_wal_commits_without_changing_the_source() {
        let source_dir = tempfile::TempDir::new().expect("source directory should be created");
        let target_dir = tempfile::TempDir::new().expect("target directory should be created");
        let source_path = source_dir.path().join("sessions.db");
        let source = rusqlite::Connection::open(&source_path).expect("source database should open");
        source
            .execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE sample (value INTEGER);")
            .expect("WAL database should initialize");
        source
            .execute("INSERT INTO sample VALUES (?1)", params![42])
            .expect("uncheckpointed row should be inserted");

        let copied_dir = target_dir.path().join("copy");
        prepare_session_copy(source_dir.path(), &copied_dir)
            .expect("consistent database copy should be created");
        let copied = rusqlite::Connection::open(copied_dir.join("sessions.db"))
            .expect("copied database should open");
        let source_value: i64 = source
            .query_row("SELECT value FROM sample", [], |row| row.get(0))
            .expect("source row should remain readable");
        let copied_value: i64 = copied
            .query_row("SELECT value FROM sample", [], |row| row.get(0))
            .expect("WAL row should be present in the copy");

        assert_eq!((source_value, copied_value), (42, 42));
    }

    #[test]
    fn session_database_copy_finishes_while_another_connection_keeps_writing() {
        let source_dir = tempfile::TempDir::new().expect("source directory should be created");
        let target_dir = tempfile::TempDir::new().expect("target directory should be created");
        let writer = Connection::open(source_dir.path().join("sessions.db"))
            .expect("source database should open");
        writer
            .execute_batch(indoc! {"
                PRAGMA journal_mode=WAL;
                CREATE TABLE sample (data BLOB);
                INSERT INTO sample VALUES (zeroblob(16777216));
            "})
            .expect("WAL database spanning thousands of pages should initialize");

        let (committed_sender, committed) = mpsc::channel();
        let (stop, stop_receiver) = mpsc::channel::<()>();
        let writer_thread = thread::spawn(move || {
            // Bounded so that a copy which keeps restarting fails the test instead of hanging it.
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                writer
                    .execute("INSERT INTO sample VALUES (NULL)", [])
                    .expect("concurrent write should commit");
                let _ = committed_sender.send(());
                if stop_receiver.recv_timeout(Duration::from_millis(1)).is_ok() {
                    return true;
                }
            }
            false
        });
        committed.recv().expect("writer should start committing");

        prepare_session_copy(source_dir.path(), &target_dir.path().join("copy"))
            .expect("database copy should be created");
        let _ = stop.send(());

        assert!(
            writer_thread.join().expect("writer should not panic"),
            "the copy only finished after the writes stopped"
        );
    }

    #[test]
    fn config_copy_keeps_only_top_level_yaml_files() {
        let source = tempfile::TempDir::new().expect("source directory should be created");
        let target = tempfile::TempDir::new().expect("target directory should be created");
        let config = indoc! {"
            editor:
              editor_command: nvim
        "};
        fs::write(source.path().join("doctor.yaml"), config).expect("config should be written");
        fs::write(source.path().join("ignored.json"), "{}")
            .expect("unrelated file should be written");
        fs::create_dir(source.path().join("nested")).expect("nested directory should be created");
        fs::write(source.path().join("nested/config.yaml"), "invalid: true")
            .expect("nested config should be written");
        fs::create_dir(source.path().join("ignored.yaml"))
            .expect("yaml-named directory should be created");

        copy_config_files(source.path(), target.path()).expect("config should be copied");

        assert_eq!(
            (
                fs::read_to_string(target.path().join("doctor.yaml")).ok(),
                target.path().join("ignored.json").exists(),
                target.path().join("nested").exists(),
            ),
            (Some(config.to_string()), false, false),
        );
    }

    #[test]
    fn session_copy_keeps_pending_legacy_files_without_changing_the_source() {
        let source = tempfile::TempDir::new().expect("source directory should be created");
        let target = tempfile::TempDir::new().expect("target directory should be created");
        let legacy_json = indoc! {r#"
            {"session_id":"fixture-session"}
        "#};
        fs::write(source.path().join("fixture-session.json"), legacy_json)
            .expect("legacy session should be written");
        fs::write(source.path().join("fixture-session.json.lock"), "lock")
            .expect("legacy lock should be written");

        let copied_dir = target.path().join("copy");
        prepare_session_copy(source.path(), &copied_dir).expect("legacy state should be copied");

        assert_eq!(
            (
                fs::read_to_string(source.path().join("fixture-session.json")).ok(),
                fs::read_to_string(copied_dir.join("fixture-session.json")).ok(),
                fs::read_to_string(source.path().join("fixture-session.json.lock")).ok(),
                fs::read_to_string(copied_dir.join("fixture-session.json.lock")).ok(),
            ),
            (
                Some(legacy_json.to_string()),
                Some(legacy_json.to_string()),
                Some("lock".to_string()),
                Some("lock".to_string()),
            ),
        );
    }

    #[test]
    fn copied_config_uses_the_current_loader() {
        let config_dir = tempfile::TempDir::new().expect("config directory should be created");
        fs::write(
            config_dir.path().join("doctor.yaml"),
            indoc! {"
                agent:
                  auto_pause:
                    enabled: invalid
            "},
        )
        .expect("invalid config should be written");

        let result = with_config_environment_cleared(|| {
            crate::shared::config::load_config_from_dir_with_env(config_dir.path())
                .map_err(|_| "invalid config")
        });

        assert_eq!(result, Err("invalid config"));
    }
}
