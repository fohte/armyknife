// Keep older binaries compatible: new columns need defaults or must be nullable.
pub(super) const AGENT_FILE_SCHEMA: &str = "CREATE TABLE agent_file (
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
    END;";

pub(super) const WATCH_WEB_UNTIL_DONE_REPAIR_SCHEMA: &str =
    "CREATE TABLE IF NOT EXISTS watch_web_until_done_result (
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
    END;";
