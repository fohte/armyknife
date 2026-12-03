pub(in crate::commands::agent::store::database::migrations) const
    AGENT_REVIEW_STATE_MIGRATION_INDEX: usize = 45;
pub(in crate::commands::agent::store::database::migrations) struct LegacyAgentReviewStateLayout {
    pub(in crate::commands::agent::store::database::migrations) user_version: usize,
    pub(in crate::commands::agent::store::database::migrations) preceding_migration_count: usize,
}

// Released databases at these counts place this migration after different canonical prefixes.
pub(in crate::commands::agent::store::database::migrations) const
    LEGACY_AGENT_REVIEW_STATE_LAYOUTS: [LegacyAgentReviewStateLayout; 2] = [
    LegacyAgentReviewStateLayout {
        user_version: 42,
        preceding_migration_count: 41,
    },
    LegacyAgentReviewStateLayout {
        user_version: 43,
        preceding_migration_count: 42,
    },
];

// Keep this sequence frozen because released databases use it to recover names from user_version.
pub(in crate::commands::agent::store::database::migrations) const
    LEGACY_RELEASED_MIGRATION_NAMES: [&str; 47] = [
    "create_session_tables",
    "create_watch_web_session_state",
    "add_watch_web_user_marker",
    "add_watch_web_is_compacting",
    "create_watch_web_queued_prompt",
    "create_agent_proposal",
    "create_agent_decision",
    "create_watch_web_peer_out_message",
    "add_watch_web_primary_task_id",
    "create_permission_request_decision",
    "add_permission_request_answers",
    "create_agent_todo",
    "create_agent_permission_denied",
    "add_watch_web_peer_out_message_failed",
    "add_agent_todo_resolution",
    "add_watch_web_queued_prompt_attachments_and_message_id",
    "add_watch_web_queued_prompt_resolved",
    "create_agent_file",
    "create_session_replacement",
    "add_agent_proposal_resolution_and_comment",
    "create_pending_initial_prompt",
    "create_agent_session_usage_and_engine_quota",
    "create_session_vibe_setting_revision",
    "create_agent_title_generation_attempt",
    "add_agent_permission_denied_resolution",
    "create_agent_permission_retry_approval",
    "index_watch_web_queued_prompt_session_message_id",
    "create_agent_unreported_stop_peer_cursor",
    "add_agent_todo_folded_fields",
    "create_agent_session_close",
    "add_watch_web_queued_prompt_action_event_kind",
    "create_agent_session_activity",
    "create_agent_deferred_unreported_stop",
    "create_watch_web_session_start",
    "create_agent_session_pane_binding_state",
    "add_withdrawal_reason",
    "add_watch_web_queued_prompt_receiver_pid",
    "add_watch_web_queued_prompt_resend_message_id",
    "add_watch_web_session_blocker_later_disabled",
    "add_watch_web_session_until_done_task_id",
    "add_watch_web_session_until_done_targets",
    "add_watch_web_queued_prompt_action_event_data",
    "create_watch_web_until_done_tables",
    "add_watch_web_session_until_done_message_tracking",
    "add_watch_web_session_until_done_sent_at",
    "create_agent_review_state",
    "repair_watch_web_until_done_schema",
];
