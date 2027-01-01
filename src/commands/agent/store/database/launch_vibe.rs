//! One-time permissions to start a launched session with vibe mode on, keyed by launch ID.
//!
//! Only watch-web's launch API may grant one: anything an agent could set itself, such as an
//! environment variable, would let it turn on vibe mode without the user.

use std::path::Path;

use anyhow::Result;
use chrono::Utc;
use rusqlite::{Connection, TransactionBehavior, params};

use super::open_connection;

const PENDING_LAUNCH_VIBE_TTL_MILLIS: i64 = 10 * 60 * 1000;

pub(crate) fn grant_pending_launch_vibe(sessions_dir: &Path, launch_id: &str) -> Result<()> {
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = Utc::now().timestamp_millis();
    transaction.execute(
        "DELETE FROM pending_launch_vibe WHERE created_at < ?1",
        [now - PENDING_LAUNCH_VIBE_TTL_MILLIS],
    )?;
    transaction.execute(
        "INSERT OR REPLACE INTO pending_launch_vibe (launch_id, created_at)
         VALUES (?1, ?2)",
        params![launch_id, now],
    )?;
    transaction.commit()?;
    Ok(())
}

pub(crate) fn revoke_pending_launch_vibe(sessions_dir: &Path, launch_id: &str) -> Result<()> {
    let connection = open_connection(sessions_dir)?;
    connection.execute(
        "DELETE FROM pending_launch_vibe WHERE launch_id = ?1",
        [launch_id],
    )?;
    Ok(())
}

/// Returns whether an unexpired grant existed. It cannot be used again.
pub(super) fn consume_pending_launch_vibe(
    connection: &Connection,
    launch_id: &str,
) -> Result<bool> {
    let consumed = connection.execute(
        "DELETE FROM pending_launch_vibe WHERE launch_id = ?1 AND created_at >= ?2",
        params![
            launch_id,
            Utc::now().timestamp_millis() - PENDING_LAUNCH_VIBE_TTL_MILLIS
        ],
    )?;
    Ok(consumed > 0)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::granted("launch-a", false, 0, [true, false])]
    #[case::other_launch("launch-b", false, 0, [false, false])]
    #[case::revoked("launch-a", true, 0, [false, false])]
    #[case::expired("launch-a", false, PENDING_LAUNCH_VIBE_TTL_MILLIS + 1, [false, false])]
    fn a_grant_is_consumed_at_most_once(
        #[case] granted: &str,
        #[case] revoked: bool,
        #[case] age_millis: i64,
        #[case] expected: [bool; 2],
    ) {
        let sessions_dir = tempfile::tempdir().unwrap();
        grant_pending_launch_vibe(sessions_dir.path(), granted).unwrap();
        if revoked {
            revoke_pending_launch_vibe(sessions_dir.path(), granted).unwrap();
        }
        let connection = open_connection(sessions_dir.path()).unwrap();
        connection
            .execute(
                "UPDATE pending_launch_vibe SET created_at = created_at - ?1",
                [age_millis],
            )
            .unwrap();

        let actual =
            [(); 2].map(|()| consume_pending_launch_vibe(&connection, "launch-a").unwrap());

        assert_eq!(actual, expected);
    }
}
