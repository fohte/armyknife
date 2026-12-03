use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, backup::Backup};

use crate::commands::agent::{hook, store};
use crate::shared::{config, dirs};

pub(super) fn run() -> Result<()> {
    let temporary_directory = tempfile::Builder::new()
        .prefix("armyknife-doctor-")
        .tempdir()
        .context("creating self-check temporary directory")?;

    let source_sessions_dir = store::sessions_dir()
        .context("session database check failed: finding session directory")?;
    let copied_sessions_dir = temporary_directory.path().join("sessions");
    prepare_session_copy(&source_sessions_dir, &copied_sessions_dir)
        .context("session database check failed: copying session state")?;
    let connection = store::open_connection(&copied_sessions_dir)
        .context("session database check failed: opening and migrating database copy")?;
    drop(connection);
    println!("session database: ok");

    let copied_config_dir = temporary_directory.path().join("config");
    if let Some(config_root) = dirs::config_dir() {
        copy_config_files(&config_root.join("armyknife"), &copied_config_dir)
            .context("configuration check failed: copying config files")?;
    } else {
        fs::create_dir_all(&copied_config_dir)
            .context("configuration check failed: creating config copy")?;
    }
    config::load_config_from_dir_with_env(&copied_config_dir)
        .context("configuration check failed: loading copied config")?;
    println!("configuration: ok");

    hook::self_check::process(&copied_sessions_dir, temporary_directory.path())
        .context("hook event check failed")?;
    println!("hook event: ok");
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
    backup
        .run_to_completion(128, Duration::from_millis(10), None)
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

    use indoc::indoc;
    use rusqlite::params;

    use super::{copy_config_files, prepare_session_copy};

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
        fs::write(source.path().join("nested/config.yaml"), "invalid: true\n")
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
    fn copied_config_is_loaded_strictly() {
        let config_dir = tempfile::TempDir::new().expect("config directory should be created");
        fs::write(
            config_dir.path().join("doctor.yaml"),
            indoc! {"
                notification:
                  enabled: invalid
            "},
        )
        .expect("invalid config should be written");

        let result =
            temp_env::with_vars([("ARMYKNIFE_NOTIFICATION__ENABLED", None::<&str>)], || {
                crate::shared::config::load_config_from_dir_with_env(config_dir.path())
                    .map_err(|_| "invalid config")
            });

        assert_eq!(result, Err("invalid config"));
    }
}
