use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Result, anyhow};
use rusqlite::{Connection, ErrorCode};

pub(super) type ConnectionOpener = Arc<dyn Fn(&Path) -> Result<Connection> + Send + Sync>;

#[derive(Clone)]
pub(super) struct ConnectionSlot {
    sessions_dir: Arc<PathBuf>,
    connection: Arc<Mutex<Option<Connection>>>,
    open_connection: ConnectionOpener,
}

impl ConnectionSlot {
    pub(super) fn new(
        sessions_dir: &Path,
        open_connection: impl Fn(&Path) -> Result<Connection> + Send + Sync + 'static,
    ) -> Self {
        Self {
            sessions_dir: Arc::new(sessions_dir.to_path_buf()),
            connection: Arc::new(Mutex::new(None)),
            open_connection: Arc::new(open_connection),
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    #[test]
    fn clones_reuse_one_opened_connection() {
        let open_count = Arc::new(AtomicUsize::new(0));
        let opener_count = Arc::clone(&open_count);
        let slot = ConnectionSlot::new(Path::new("fixture"), move |path| {
            opener_count.fetch_add(1, Ordering::SeqCst);
            open_test_connection(path)
        });
        let cloned_slot = slot.clone();
        slot.with(|connection| {
            connection.execute_batch("CREATE TEMP TABLE connection_marker (id INTEGER)")?;
            Ok(())
        })
        .expect("first read should open connection");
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
            .expect("cloned slot should use the opened connection");

        assert_eq!((marker_count, open_count.load(Ordering::SeqCst)), (1, 1));
    }

    #[rstest]
    #[case::data_conversion_error(data_conversion_error(), 1)]
    #[case::database_busy(database_busy_error(), 1)]
    #[case::database_locked(database_locked_error(), 1)]
    #[case::connection_failure(connection_failure_error(), 0)]
    fn keeps_or_reopens_connection_for_the_error_kind(
        #[case] error: rusqlite::Error,
        #[case] expected_marker_count: i64,
    ) {
        let slot = ConnectionSlot::new(Path::new("fixture"), open_test_connection);
        slot.with(|connection| {
            connection.execute_batch("CREATE TEMP TABLE connection_marker (id INTEGER)")?;
            Ok(())
        })
        .expect("test connection should be initialized");
        let read_failed = slot.with::<()>(|_| Err(error.into())).is_err();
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

        assert_eq!(
            (read_failed, marker_count),
            (true, Ok(expected_marker_count))
        );
    }
}
