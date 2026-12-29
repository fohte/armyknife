use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Result, anyhow};
use rusqlite::{Connection, ErrorCode};

pub(super) type ConnectionOpener = fn(&Path) -> Result<Connection>;

#[derive(Clone)]
pub(super) struct ConnectionSlot {
    sessions_dir: Arc<PathBuf>,
    state: Arc<Mutex<ConnectionState>>,
    open_connection: ConnectionOpener,
}

struct ConnectionState {
    connection: Option<Connection>,
    generation: u64,
}

impl ConnectionSlot {
    pub(super) fn new(sessions_dir: &Path, open_connection: ConnectionOpener) -> Self {
        Self {
            sessions_dir: Arc::new(sessions_dir.to_path_buf()),
            state: Arc::new(Mutex::new(ConnectionState {
                connection: None,
                generation: 0,
            })),
            open_connection,
        }
    }

    pub(super) fn with<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.with_generation(|connection, _generation| read(connection))
    }

    pub(super) fn with_generation<T>(
        &self,
        read: impl FnOnce(&Connection, u64) -> Result<T>,
    ) -> Result<T> {
        let mut state = self.lock();
        if state.connection.is_none() {
            state.connection = Some((self.open_connection)(&self.sessions_dir)?);
            state.generation = state.generation.wrapping_add(1);
        }
        let Some(connection_ref) = state.connection.as_ref() else {
            return Err(anyhow!("watch-web database connection is unavailable"));
        };
        let result = read(connection_ref, state.generation);
        if result.as_ref().is_err_and(connection_must_be_reopened) {
            state.connection = None;
        }
        result
    }

    fn lock(&self) -> MutexGuard<'_, ConnectionState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn connection_must_be_reopened(error: &anyhow::Error) -> bool {
    let Some(rusqlite::Error::SqliteFailure(sqlite_error, _)) =
        error.downcast_ref::<rusqlite::Error>()
    else {
        return false;
    };

    matches!(
        sqlite_error.code,
        ErrorCode::InternalMalfunction
            | ErrorCode::SystemIoFailure
            | ErrorCode::DatabaseCorrupt
            | ErrorCode::CannotOpen
            | ErrorCode::FileLockingProtocolFailed
            | ErrorCode::NotADatabase
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use anyhow::Result;
    use rstest::rstest;
    use rusqlite::Connection;

    use super::{ConnectionSlot, ErrorCode};

    fn open_test_connection(_: &Path) -> Result<Connection> {
        Connection::open_in_memory().map_err(Into::into)
    }

    fn data_conversion_error() -> rusqlite::Error {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Integer,
            Box::new(std::io::Error::other("fixture decode failure")),
        )
    }

    fn database_busy_error() -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: ErrorCode::DatabaseBusy,
                extended_code: rusqlite::ffi::SQLITE_BUSY,
            },
            None,
        )
    }

    fn database_locked_error() -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: ErrorCode::DatabaseLocked,
                extended_code: rusqlite::ffi::SQLITE_LOCKED,
            },
            None,
        )
    }

    fn connection_failure_error() -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: ErrorCode::SystemIoFailure,
                extended_code: rusqlite::ffi::SQLITE_IOERR,
            },
            None,
        )
    }

    #[rstest]
    #[case::data_conversion_error(data_conversion_error(), 1)]
    #[case::database_busy(database_busy_error(), 1)]
    #[case::database_locked(database_locked_error(), 1)]
    #[case::connection_failure(connection_failure_error(), 0)]
    fn clones_keep_or_reopen_the_shared_connection_for_the_error_kind(
        #[case] error: rusqlite::Error,
        #[case] expected_marker_count: i64,
    ) {
        let slot = ConnectionSlot::new(Path::new("fixture"), open_test_connection);
        slot.with(|connection| {
            connection.execute_batch("CREATE TEMP TABLE connection_marker (id INTEGER)")?;
            Ok(())
        })
        .expect("test connection should be initialized");
        let cloned_slot = slot.clone();
        let read_failed = slot.with::<()>(|_| Err(error.into())).is_err();
        let marker_count = cloned_slot
            .with(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM sqlite_temp_master WHERE name = 'connection_marker'",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(Into::into)
            })
            .map_err(|error| error.to_string());

        assert_eq!(
            (read_failed, marker_count),
            (true, Ok(expected_marker_count))
        );
    }

    #[test]
    fn increments_generation_when_reopening_a_connection() {
        let slot = ConnectionSlot::new(Path::new("fixture"), open_test_connection);
        let first_generation = slot
            .with_generation(|_, generation| Ok(generation))
            .expect("first connection should open");
        let read_failed = slot.with::<()>(|_| Err(connection_failure_error().into()));
        let second_generation = slot
            .with_generation(|_, generation| Ok(generation))
            .expect("replacement connection should open");

        assert_eq!(
            (first_generation, read_failed.is_err(), second_generation),
            (1, true, 2)
        );
    }
}
