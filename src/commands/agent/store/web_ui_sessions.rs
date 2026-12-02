use std::path::Path;

use anyhow::Result;

use super::{database, sort_sessions};
use crate::commands::agent::types::Session;

pub(crate) fn list_sessions_with_web_ui_registrations_from(
    sessions_dir: &Path,
) -> Result<Vec<Session>> {
    let mut sessions = database::sessions_with_web_ui_registrations(sessions_dir)?;
    sort_sessions(&mut sessions);
    Ok(sessions)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::super::{database, save_session_to};
    use super::list_sessions_with_web_ui_registrations_from;
    use crate::commands::agent::types::Session;

    fn session(
        session_id: &str,
        status: &str,
        created_at: &str,
        with_web_ui: bool,
        archived_at: Option<&str>,
    ) -> Session {
        let mut value = json!({
            "session_id": session_id,
            "cwd": "/tmp/fixture-worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": status,
            "created_at": created_at,
            "updated_at": created_at,
            "last_message": null,
            "web_uis": if with_web_ui {
                json!([{
                    "name": "fixture-preview",
                    "url": "https://preview.example.test"
                }])
            } else {
                json!([])
            },
        });
        if let Some(archived_at) = archived_at {
            value["archived_at"] = json!(archived_at);
        }
        serde_json::from_value(value).expect("fixture session should deserialize")
    }

    fn save(sessions_dir: &Path, session: &Session) {
        save_session_to(sessions_dir, session).expect("fixture session should save");
    }

    #[test]
    fn returns_only_unreplaced_living_sessions_with_web_ui_registrations() {
        let temp_dir = tempfile::tempdir().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path().join("sessions");
        let registered = session(
            "fixture-session-maple",
            "stopped",
            "2026-01-03T00:00:00Z",
            true,
            None,
        );
        let ended = session(
            "fixture-session-river",
            "ended",
            "2026-01-06T00:00:00Z",
            true,
            None,
        );
        let without_web_ui = session(
            "fixture-session-amber",
            "stopped",
            "2026-01-05T00:00:00Z",
            false,
            None,
        );
        let archived = session(
            "fixture-session-cedar",
            "stopped",
            "2026-01-04T00:00:00Z",
            true,
            Some("2026-01-04T00:00:00Z"),
        );
        let replaced = session(
            "fixture-session-lagoon",
            "stopped",
            "2026-01-07T00:00:00Z",
            true,
            None,
        );
        let replacement = session(
            "fixture-session-orchid",
            "stopped",
            "2026-01-02T00:00:00Z",
            true,
            None,
        );
        for candidate in [
            &registered,
            &ended,
            &without_web_ui,
            &archived,
            &replaced,
            &replacement,
        ] {
            save(&sessions_dir, candidate);
        }
        database::open_connection(&sessions_dir)
            .expect("session database should open")
            .execute(
                "INSERT INTO session_replacement (session_id, replaced_by_session_id)
                 VALUES (?1, ?2)",
                [&replaced.session_id, &replacement.session_id],
            )
            .expect("replacement relation should save");

        let actual = list_sessions_with_web_ui_registrations_from(&sessions_dir)
            .expect("eligible sessions should load");
        let expected = vec![registered, replacement];

        assert_eq!(
            serde_json::to_value(actual).expect("actual sessions should serialize"),
            serde_json::to_value(expected).expect("expected sessions should serialize"),
        );
    }
}
