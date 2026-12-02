use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Result, anyhow};
use rusqlite::{Connection, ErrorCode};

pub(super) type ConnectionOpener = fn(&Path) -> Result<Connection>;

#[derive(Clone)]
pub(super) struct ConnectionSlot {
    sessions_dir: Arc<PathBuf>,
    connection: Arc<Mutex<Option<Connection>>>,
    open_connection: ConnectionOpener,
}

impl ConnectionSlot {
    pub(super) fn new(sessions_dir: &Path, open_connection: ConnectionOpener) -> Self {
        Self {
            sessions_dir: Arc::new(sessions_dir.to_path_buf()),
            connection: Arc::new(Mutex::new(None)),
            open_connection,
        }
    }

    pub(super) fn with<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut connection = self.lock();
        if connection.is_none() {
            *connection = Some((self.open_connection)(&self.sessions_dir)?);
        }
        let Some(connection_ref) = connection.as_ref() else {
            return Err(anyhow!("watch-web database connection is unavailable"));
        };
        let result = read(connection_ref);
        if result.as_ref().is_err_and(connection_must_be_reopened) {
            *connection = None;
        }
        result
    }

    fn lock(&self) -> MutexGuard<'_, Option<Connection>> {
        self.connection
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
    use rusqlite::Connection;

    use super::{ConnectionSlot, ErrorCode};

    fn open_test_connection(_: &Path) -> Result<Connection> {
        Connection::open_in_memory().map_err(Into::into)
    }

    #[test]
    fn keeps_connection_after_a_data_conversion_error() {
        let slot = ConnectionSlot::new(Path::new("fixture"), open_test_connection);
        let conversion_failed = slot
            .with(|connection| {
                connection.execute_batch("CREATE TEMP TABLE connection_marker")?;
                connection.query_row("SELECT 1", [], |_| {
                    Err(rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Integer,
                        Box::new(std::io::Error::other("fixture decode failure")),
                    ))
                })?;
                Ok(())
            })
            .is_err();
        let marker_count = slot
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

        assert_eq!((conversion_failed, marker_count), (true, Ok(1)));
    }

    #[test]
    fn reopens_after_a_connection_failure() {
        let slot = ConnectionSlot::new(Path::new("fixture"), open_test_connection);
        let connection_failed = slot
            .with::<()>(|connection| {
                connection.execute_batch("CREATE TEMP TABLE connection_marker")?;
                Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error {
                        code: ErrorCode::SystemIoFailure,
                        extended_code: rusqlite::ffi::SQLITE_IOERR,
                    },
                    None,
                )
                .into())
            })
            .is_err();
        let marker_count = slot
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

        assert_eq!((connection_failed, marker_count), (true, Ok(0)));
    }
}
