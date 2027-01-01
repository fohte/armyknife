#[path = "legacy_names.rs"]
mod legacy_names;
#[path = "schema_constants.rs"]
mod schema_constants;

pub(super) use legacy_names::{
    AGENT_REVIEW_STATE_MIGRATION_INDEX, LEGACY_AGENT_REVIEW_STATE_LAYOUTS,
    LEGACY_RELEASED_MIGRATION_NAMES, LegacyAgentReviewStateLayout,
};
use schema_constants::{AGENT_FILE_SCHEMA, WATCH_WEB_UNTIL_DONE_REPAIR_SCHEMA};

#[derive(Clone, Copy)]
pub(super) struct MigrationEntry {
    pub(super) name: &'static str,
    pub(super) sql: &'static str,
}

impl MigrationEntry {
    pub(super) const fn new(name: &'static str, sql: &'static str) -> Self {
        Self { name, sql }
    }
}

pub(super) static MIGRATION_ENTRIES: [MigrationEntry; 67] = [
    MigrationEntry::new(
        "create_session_tables",
        "CREATE TABLE sessions (
            session_id TEXT PRIMARY KEY,
            data TEXT NOT NULL,
            rev INTEGER NOT NULL
        );
        CREATE TABLE session_store_meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        INSERT INTO session_store_meta (key, value) VALUES ('revision', '0');",
    ),
    MigrationEntry::new(
        "create_watch_web_session_state",
        "CREATE TABLE watch_web_session_state (
        session_id TEXT PRIMARY KEY,
        later_until TEXT,
        activity_snapshot TEXT,
        until_activity INTEGER NOT NULL DEFAULT 0,
        is_today INTEGER NOT NULL DEFAULT 0
    );",
    ),
    MigrationEntry::new(
        "add_watch_web_user_marker",
        "ALTER TABLE watch_web_session_state ADD COLUMN watch_web_user_marker TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_is_compacting",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN is_compacting INTEGER;",
    ),
    MigrationEntry::new(
        "create_watch_web_queued_prompt",
        "CREATE TABLE watch_web_queued_prompt (
            id INTEGER PRIMARY KEY,
            session_id TEXT NOT NULL,
            content TEXT NOT NULL,
            sent_at TEXT NOT NULL
        );
        CREATE INDEX watch_web_queued_prompt_session_id_id
            ON watch_web_queued_prompt (session_id, id);",
    ),
    MigrationEntry::new(
        "create_agent_proposal",
        "CREATE TABLE agent_proposal (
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
            END;",
    ),
    MigrationEntry::new(
        "create_agent_decision",
        "CREATE TABLE IF NOT EXISTS agent_proposal (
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
        );",
    ),
    MigrationEntry::new(
        "create_watch_web_peer_out_message",
        "CREATE TABLE IF NOT EXISTS watch_web_peer_out_message (
            id INTEGER PRIMARY KEY,
            from_session_id TEXT NOT NULL,
            to_session_id TEXT NOT NULL,
            content TEXT NOT NULL,
            sent_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS watch_web_peer_out_message_sender_target_time
            ON watch_web_peer_out_message (from_session_id, to_session_id, sent_at, id);",
    ),
    MigrationEntry::new(
        "add_watch_web_primary_task_id",
        "ALTER TABLE watch_web_session_state ADD COLUMN primary_task_id TEXT;",
    ),
    MigrationEntry::new(
        "create_permission_request_decision",
        "CREATE TABLE permission_request_decision (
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
            END;",
    ),
    MigrationEntry::new(
        "add_permission_request_answers",
        "ALTER TABLE permission_request_decision ADD COLUMN answers TEXT;",
    ),
    MigrationEntry::new(
        "create_agent_todo",
        "CREATE TABLE agent_todo (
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
            END;",
    ),
    MigrationEntry::new(
        "create_agent_permission_denied",
        "CREATE TABLE agent_permission_denied (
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
            END;",
    ),
    MigrationEntry::new(
        "add_watch_web_peer_out_message_failed",
        "ALTER TABLE watch_web_peer_out_message
         ADD COLUMN failed INTEGER NOT NULL DEFAULT 0;",
    ),
    MigrationEntry::new(
        "add_agent_todo_resolution",
        "ALTER TABLE agent_todo ADD COLUMN resolution TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_attachments_and_message_id",
        "ALTER TABLE watch_web_queued_prompt
         ADD COLUMN attachments TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE watch_web_queued_prompt
         ADD COLUMN message_id TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_resolved",
        "ALTER TABLE watch_web_queued_prompt
         ADD COLUMN resolved INTEGER NOT NULL DEFAULT 1;
         UPDATE watch_web_queued_prompt
         SET resolved = CASE WHEN message_id IS NULL THEN 1 ELSE 0 END;",
    ),
    MigrationEntry::new("create_agent_file", AGENT_FILE_SCHEMA),
    MigrationEntry::new(
        "create_session_replacement",
        "CREATE TABLE session_replacement (
            session_id TEXT PRIMARY KEY,
            replaced_by_session_id TEXT NOT NULL
        );",
    ),
    MigrationEntry::new(
        "add_agent_proposal_resolution_and_comment",
        "ALTER TABLE agent_proposal ADD COLUMN resolution TEXT;
         ALTER TABLE agent_proposal ADD COLUMN comment TEXT;",
    ),
    MigrationEntry::new(
        "create_pending_initial_prompt",
        "CREATE TABLE pending_initial_prompt (
            session_id TEXT PRIMARY KEY,
            created_at INTEGER NOT NULL
        );",
    ),
    MigrationEntry::new(
        "create_agent_session_usage_and_engine_quota",
        "CREATE TABLE agent_session_usage (
            session_id TEXT PRIMARY KEY,
            engine TEXT NOT NULL,
            data TEXT NOT NULL,
            observed_at INTEGER NOT NULL
        );
        CREATE TABLE agent_engine_quota (
            engine TEXT PRIMARY KEY,
            data TEXT NOT NULL,
            observed_at INTEGER NOT NULL
        );",
    ),
    MigrationEntry::new(
        "create_session_vibe_setting_revision",
        "CREATE TABLE session_vibe_setting_revision (
            session_id TEXT PRIMARY KEY,
            revision TEXT NOT NULL
        );
        CREATE TRIGGER session_vibe_setting_revision_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM session_vibe_setting_revision WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "create_agent_title_generation_attempt",
        "CREATE TABLE agent_title_generation_attempt (
            session_id TEXT PRIMARY KEY
        );
        CREATE TRIGGER agent_title_generation_attempt_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_title_generation_attempt WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "add_agent_permission_denied_resolution",
        "ALTER TABLE agent_permission_denied ADD COLUMN resolution TEXT;",
    ),
    MigrationEntry::new(
        "create_agent_permission_retry_approval",
        "CREATE TABLE agent_permission_retry_approval (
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
            END;",
    ),
    MigrationEntry::new(
        "index_watch_web_queued_prompt_session_message_id",
        "CREATE INDEX watch_web_queued_prompt_session_message_id
            ON watch_web_queued_prompt (session_id, message_id)
            WHERE message_id IS NOT NULL;",
    ),
    MigrationEntry::new(
        "create_agent_unreported_stop_peer_cursor",
        "CREATE TABLE agent_unreported_stop_peer_cursor (
            session_id TEXT PRIMARY KEY,
            last_message_id INTEGER NOT NULL
        );
        CREATE TRIGGER agent_unreported_stop_peer_cursor_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_unreported_stop_peer_cursor WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "add_agent_todo_folded_fields",
        "ALTER TABLE agent_todo ADD COLUMN folded INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE agent_todo ADD COLUMN added_folded INTEGER NOT NULL DEFAULT 0;",
    ),
    MigrationEntry::new(
        "create_agent_session_close",
        "CREATE TABLE agent_session_close (
            session_id TEXT PRIMARY KEY
        );
        CREATE TRIGGER agent_session_close_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_session_close WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_action_event_kind",
        "ALTER TABLE watch_web_queued_prompt ADD COLUMN action_event_kind TEXT;",
    ),
    MigrationEntry::new(
        "create_agent_session_activity",
        "CREATE TABLE agent_session_activity (
            session_id TEXT PRIMARY KEY,
            last_responded_at INTEGER NOT NULL
        );
        CREATE TRIGGER agent_session_activity_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_session_activity WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "create_agent_deferred_unreported_stop",
        "CREATE TABLE agent_deferred_unreported_stop (
            session_id TEXT PRIMARY KEY,
            parent_session_id TEXT NOT NULL,
            stopped_at TEXT NOT NULL
        );
        CREATE TRIGGER agent_deferred_unreported_stop_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_deferred_unreported_stop WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "create_watch_web_session_start",
        "CREATE TABLE watch_web_session_start (
            session_id TEXT PRIMARY KEY,
            generation INTEGER NOT NULL
        );
        CREATE TRIGGER watch_web_session_start_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM watch_web_session_start WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "create_agent_session_pane_binding_state",
        "CREATE TABLE agent_session_pane_binding_state (
            session_id TEXT PRIMARY KEY,
            has_parent_agent INTEGER NOT NULL CHECK (has_parent_agent IN (0, 1)),
            created_at INTEGER NOT NULL DEFAULT 0
        );
        CREATE TRIGGER agent_session_pane_binding_state_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_session_pane_binding_state WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "add_withdrawal_reason",
        "ALTER TABLE agent_todo ADD COLUMN withdrawal_reason TEXT;
         ALTER TABLE agent_proposal ADD COLUMN withdrawal_reason TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_receiver_pid",
        "ALTER TABLE watch_web_queued_prompt ADD COLUMN receiver_pid INTEGER;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_resend_message_id",
        "ALTER TABLE watch_web_queued_prompt ADD COLUMN resend_message_id TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_session_blocker_later_disabled",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN blocker_later_disabled INTEGER NOT NULL DEFAULT 0;",
    ),
    MigrationEntry::new(
        "add_watch_web_session_until_done_task_id",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN until_done_task_id TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_session_until_done_targets",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN until_done_targets TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_action_event_data",
        "ALTER TABLE watch_web_queued_prompt ADD COLUMN action_event_data TEXT;",
    ),
    MigrationEntry::new(
        "create_watch_web_until_done_tables",
        "CREATE TABLE watch_web_until_done_result (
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
            END;",
    ),
    MigrationEntry::new(
        "add_watch_web_session_until_done_message_tracking",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN until_done_message_id TEXT;
         CREATE INDEX watch_web_session_state_until_done_task_id
            ON watch_web_session_state (until_done_task_id)
            WHERE until_done_task_id IS NOT NULL;",
    ),
    MigrationEntry::new(
        "add_watch_web_session_until_done_sent_at",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN until_done_message_sent_at TEXT;",
    ),
    MigrationEntry::new(
        "create_agent_review_state",
        "CREATE TABLE agent_review_state (
            session_id TEXT PRIMARY KEY,
            pane_id TEXT NOT NULL,
            has_editors INTEGER NOT NULL CHECK (has_editors IN (0, 1)),
            shown TEXT
        );
        CREATE TRIGGER agent_review_state_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_review_state WHERE session_id = OLD.session_id;
            END;",
    ),
    // A prior migration sequence may advance user_version without creating these tables.
    MigrationEntry::new(
        "repair_watch_web_until_done_schema",
        WATCH_WEB_UNTIL_DONE_REPAIR_SCHEMA,
    ),
    MigrationEntry::new(
        "add_watch_web_restart_when_idle",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN restart_when_idle INTEGER NOT NULL DEFAULT 0;",
    ),
    MigrationEntry::new(
        "add_watch_web_latest_model_update",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN latest_model_update TEXT
         CHECK (latest_model_update IN ('requested', 'resumed'));",
    ),
    MigrationEntry::new(
        "add_watch_web_session_until_done_registered_at",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN until_done_registered_at TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_leftover_processes",
        "ALTER TABLE watch_web_session_state
         ADD COLUMN leftover_processes TEXT;",
    ),
    // Databases have applied this, so it stays although the next entry drops
    // everything it creates.
    MigrationEntry::new(
        "create_agent_pane_release_exemption",
        "CREATE TABLE agent_pane_release_exemption (
            session_id TEXT PRIMARY KEY NOT NULL
        );
        INSERT INTO agent_pane_release_exemption (session_id)
            SELECT session_id FROM sessions
            WHERE CASE WHEN json_valid(data)
                THEN json_extract(data, '$.status') = 'paused' END;
        CREATE TRIGGER agent_pane_release_exemption_leave_paused
            AFTER UPDATE OF data ON sessions
            WHEN CASE WHEN json_valid(NEW.data)
                THEN json_extract(NEW.data, '$.status') IS NOT 'paused' END
            BEGIN
                DELETE FROM agent_pane_release_exemption WHERE session_id = NEW.session_id;
            END;
        CREATE TRIGGER agent_pane_release_exemption_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM agent_pane_release_exemption WHERE session_id = OLD.session_id;
            END;",
    ),
    MigrationEntry::new(
        "drop_agent_pane_release_exemption",
        "DROP TRIGGER agent_pane_release_exemption_leave_paused;
        DROP TRIGGER agent_pane_release_exemption_delete_session;
        DROP TABLE agent_pane_release_exemption;",
    ),
    MigrationEntry::new(
        "add_permission_request_outcome",
        "ALTER TABLE permission_request_decision ADD COLUMN outcome TEXT;
        ALTER TABLE permission_request_decision ADD COLUMN settled_at TEXT;",
    ),
    MigrationEntry::new(
        "drop_watch_web_leftover_processes",
        "ALTER TABLE watch_web_session_state
         DROP COLUMN leftover_processes;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_hold_state",
        "ALTER TABLE watch_web_queued_prompt ADD COLUMN hold_state TEXT;
        ALTER TABLE watch_web_queued_prompt
            ADD COLUMN awaiting_turn INTEGER NOT NULL DEFAULT 0;
        CREATE INDEX watch_web_queued_prompt_pending_hold
            ON watch_web_queued_prompt (session_id)
            WHERE hold_state IN ('held', 'delivering');
        CREATE TRIGGER watch_web_queued_prompt_turn_started
            AFTER UPDATE OF data ON sessions
            WHEN CASE WHEN json_valid(NEW.data)
                THEN json_extract(NEW.data, '$.status') NOT IN ('stopped', 'paused') END
            BEGIN
                UPDATE watch_web_queued_prompt SET awaiting_turn = 0
                    WHERE session_id = NEW.session_id AND awaiting_turn = 1;
            END;
        CREATE TRIGGER watch_web_queued_prompt_session_over
            AFTER UPDATE OF data ON sessions
            WHEN CASE WHEN json_valid(NEW.data)
                THEN json_extract(NEW.data, '$.status') = 'ended'
                    OR json_extract(NEW.data, '$.archived_at') IS NOT NULL END
            BEGIN
                UPDATE watch_web_queued_prompt SET hold_state = 'undelivered'
                    WHERE session_id = NEW.session_id AND hold_state = 'held';
            END;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_read_by_agent",
        "ALTER TABLE watch_web_queued_prompt
            ADD COLUMN read_by_agent INTEGER NOT NULL DEFAULT 0;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_resend_after_prompt_id",
        "ALTER TABLE watch_web_queued_prompt ADD COLUMN resend_after_prompt_id TEXT;",
    ),
    MigrationEntry::new(
        "add_watch_web_queued_prompt_refusal",
        "ALTER TABLE watch_web_queued_prompt ADD COLUMN refused_at TEXT;
        ALTER TABLE watch_web_queued_prompt ADD COLUMN refused_prompt_id TEXT;",
    ),
    MigrationEntry::new(
        "create_watch_web_passed_prompt",
        "CREATE TABLE watch_web_passed_prompt (
            session_id TEXT PRIMARY KEY NOT NULL,
            passed_at TEXT NOT NULL
        );
        CREATE TRIGGER watch_web_passed_prompt_delete_session
            AFTER DELETE ON sessions
            BEGIN
                DELETE FROM watch_web_passed_prompt WHERE session_id = OLD.session_id;
            END;",
    ),
    // Codex thread IDs are UUIDv7 and Claude session IDs are UUIDv4.
    MigrationEntry::new(
        "fix_engine_of_codex_sessions",
        "UPDATE session_store_meta SET value = CAST(value AS INTEGER) + 1
            WHERE key = 'revision' AND EXISTS (
                SELECT 1 FROM sessions
                WHERE session_id LIKE '________-____-7___-____-____________'
                    AND CASE WHEN json_valid(data)
                        THEN json_extract(data, '$.engine') IS NOT 'codex' END);
        UPDATE sessions SET
            data = json_set(data, '$.engine', 'codex'),
            rev = (SELECT CAST(value AS INTEGER) FROM session_store_meta WHERE key = 'revision')
            WHERE session_id LIKE '________-____-7___-____-____________'
                AND CASE WHEN json_valid(data)
                    THEN json_extract(data, '$.engine') IS NOT 'codex' END;",
    ),
    // `awaiting_turn` also keeps back the held messages of a failed turn, until a turn runs.
    // The status is read from behind a permission wait, as `Session::status_behind_permission_wait`
    // does: a request left over from a failed turn keeps the whole next turn at `waiting_input`.
    MigrationEntry::new(
        "keep_watch_web_held_prompts_of_failed_turns",
        "DROP TRIGGER watch_web_queued_prompt_turn_started;
        CREATE TRIGGER watch_web_queued_prompt_turn_started
            AFTER UPDATE OF data ON sessions
            WHEN CASE WHEN json_valid(NEW.data)
                THEN CASE json_extract(NEW.data, '$.status')
                    WHEN 'waiting_input'
                    THEN COALESCE(json_extract(NEW.data, '$.status_after_permission'), 'running')
                    ELSE json_extract(NEW.data, '$.status')
                END = 'running' END
            BEGIN
                UPDATE watch_web_queued_prompt SET awaiting_turn = 0
                    WHERE session_id = NEW.session_id AND awaiting_turn = 1;
            END;
        CREATE TRIGGER watch_web_queued_prompt_turn_failed
            AFTER UPDATE OF data ON sessions
            WHEN CASE WHEN json_valid(NEW.data)
                THEN CASE json_extract(NEW.data, '$.status')
                    WHEN 'waiting_input'
                    THEN json_extract(NEW.data, '$.status_after_permission')
                    ELSE json_extract(NEW.data, '$.status')
                END = 'failed' END
            BEGIN
                UPDATE watch_web_queued_prompt SET awaiting_turn = 1
                    WHERE session_id = NEW.session_id AND hold_state = 'held';
            END;
        DROP TRIGGER watch_web_queued_prompt_session_over;
        CREATE TRIGGER watch_web_queued_prompt_session_over
            AFTER UPDATE OF data ON sessions
            WHEN CASE WHEN json_valid(NEW.data)
                THEN json_extract(NEW.data, '$.status') = 'ended'
                    OR json_extract(NEW.data, '$.archived_at') IS NOT NULL END
            BEGIN
                UPDATE watch_web_queued_prompt SET hold_state = 'undelivered'
                    WHERE session_id = NEW.session_id AND hold_state = 'held';
                UPDATE watch_web_queued_prompt SET awaiting_turn = 0
                    WHERE session_id = NEW.session_id AND awaiting_turn = 1;
            END;
        UPDATE watch_web_queued_prompt SET awaiting_turn = 1
            WHERE hold_state = 'held' AND session_id IN (
                SELECT session_id FROM sessions
                WHERE CASE WHEN json_valid(data)
                    THEN CASE json_extract(data, '$.status')
                        WHEN 'waiting_input'
                        THEN json_extract(data, '$.status_after_permission')
                        ELSE json_extract(data, '$.status')
                    END = 'failed' END);",
    ),
    MigrationEntry::new(
        "add_permission_request_requested_at",
        "ALTER TABLE permission_request_decision ADD COLUMN requested_at TEXT;",
    ),
    MigrationEntry::new(
        "remove_codex_desktop_sessions",
        "CREATE TEMP TABLE codex_desktop_sessions_to_delete AS
            SELECT session_id FROM sessions
            WHERE CASE WHEN json_valid(data) THEN
                json_extract(data, '$.engine') = 'codex'
                AND json_extract(data, '$.tmux_info') IS NULL
                AND json_extract(data, '$.launch_id') IS NULL
                AND json_extract(data, '$.label') IS NULL
                AND json_type(data, '$.ancestor_session_ids') = 'array'
                AND json_array_length(data, '$.ancestor_session_ids') = 0
                AND NOT EXISTS (
                    SELECT 1 FROM agent_todo
                    WHERE agent_todo.session_id = sessions.session_id
                        AND agent_todo.completed_at IS NULL
                )
            END;
        UPDATE session_store_meta
            SET value = CAST(value AS INTEGER) + 1
            WHERE key = 'revision'
                AND EXISTS (SELECT 1 FROM codex_desktop_sessions_to_delete);
        DELETE FROM watch_web_session_state
            WHERE session_id IN (SELECT session_id FROM codex_desktop_sessions_to_delete);
        DELETE FROM watch_web_queued_prompt
            WHERE session_id IN (SELECT session_id FROM codex_desktop_sessions_to_delete);
        DELETE FROM watch_web_peer_out_message
            WHERE from_session_id IN (SELECT session_id FROM codex_desktop_sessions_to_delete);
        DELETE FROM agent_decision
            WHERE session_id IN (SELECT session_id FROM codex_desktop_sessions_to_delete);
        DELETE FROM sessions
            WHERE session_id IN (SELECT session_id FROM codex_desktop_sessions_to_delete);
        DROP TABLE codex_desktop_sessions_to_delete;",
    ),
    MigrationEntry::new(
        "add_watch_web_compaction_progress",
        "ALTER TABLE watch_web_session_state ADD COLUMN compacting_started_at TEXT;
        UPDATE watch_web_session_state
            SET compacting_started_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
            WHERE is_compacting = 1;
        CREATE TABLE watch_web_compaction_history (
            id INTEGER PRIMARY KEY,
            duration_seconds INTEGER NOT NULL CHECK (duration_seconds >= 5)
        );
        CREATE TRIGGER watch_web_compaction_start_after_insert
            AFTER INSERT ON watch_web_session_state
            WHEN NEW.is_compacting = 1 AND NEW.compacting_started_at IS NULL
            BEGIN
                UPDATE watch_web_session_state
                    SET compacting_started_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                    WHERE session_id = NEW.session_id;
            END;
        CREATE TRIGGER watch_web_compaction_start_after_legacy_update
            AFTER UPDATE OF is_compacting ON watch_web_session_state
            WHEN NEW.is_compacting = 1
                AND NEW.compacting_started_at IS OLD.compacting_started_at
            BEGIN
                UPDATE watch_web_session_state
                    SET compacting_started_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                    WHERE session_id = NEW.session_id;
            END;
        CREATE TRIGGER watch_web_compaction_clear_after_legacy_update
            AFTER UPDATE OF is_compacting ON watch_web_session_state
            WHEN COALESCE(NEW.is_compacting, 0) = 0
                AND NEW.compacting_started_at IS NOT NULL
            BEGIN
                UPDATE watch_web_session_state
                    SET compacting_started_at = NULL
                    WHERE session_id = NEW.session_id;
            END;",
    ),
    MigrationEntry::new(
        "add_sessions_rev_session_id_index",
        "CREATE INDEX sessions_rev_session_id ON sessions (rev, session_id);",
    ),
    MigrationEntry::new(
        "create_pending_launch_vibe",
        "CREATE TABLE pending_launch_vibe (
            launch_id TEXT PRIMARY KEY,
            created_at INTEGER NOT NULL
        );",
    ),
];
