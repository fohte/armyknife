use std::path::Path;

use anyhow::Result;
use chrono::Utc;

use super::super::super::store;
use super::super::super::types::Session;
use super::super::messages::queued_prompt;

pub(super) struct ActionEventMessage<'a> {
    pub(super) marker: Option<&'a str>,
    pub(super) message_content: &'a str,
    pub(super) event_text: &'a str,
    pub(super) attachments: &'a [store::WatchWebQueuedAttachment],
    pub(super) action_event_kind: store::WatchWebActionEventKind,
    pub(super) todo: Option<&'a store::WatchWebTodoEventData>,
}

pub(super) fn send_action_event_message(
    sessions_dir: &Path,
    session: &Session,
    message: ActionEventMessage<'_>,
    deliver: impl FnOnce(&Session, &str) -> Result<Option<u32>>,
) -> Result<()> {
    let message_id = super::super::messages::action_event::new_action_message_id();
    let queued_prompt_id = match message.todo {
        Some(todo) => store::insert_watch_web_todo_event_from(
            sessions_dir,
            &session.session_id,
            &message_id,
            message.event_text,
            message.attachments,
            (message.action_event_kind, todo),
            Utc::now(),
        ),
        None => store::insert_watch_web_queued_prompt_from(
            sessions_dir,
            &session.session_id,
            &message_id,
            message.event_text,
            message.attachments,
            Some(message.action_event_kind),
            Utc::now(),
        ),
    }?;
    let content = super::messages::watch_web_message_content(
        session,
        message.marker,
        message.message_content,
    );
    let content = queued_prompt::add_id_marker(&content, &message_id);
    let receiver_pid = match deliver(session, &content) {
        Ok(receiver_pid) => receiver_pid,
        Err(error) => {
            if let Err(cleanup_error) = store::delete_watch_web_queued_prompts_from(
                sessions_dir,
                &session.session_id,
                &[queued_prompt_id],
            ) {
                tracing::warn!(
                    session_id = %session.session_id,
                    error = %cleanup_error,
                    "failed to remove unsent watch-web action event"
                );
                if let Err(resolve_error) = store::mark_watch_web_queued_prompts_resolved_from(
                    sessions_dir,
                    &session.session_id,
                    &[queued_prompt_id],
                ) {
                    tracing::warn!(
                        session_id = %session.session_id,
                        error = %resolve_error,
                        "failed to resolve unsent watch-web action event"
                    );
                }
            }
            return Err(error);
        }
    };
    if let Some(receiver_pid) = receiver_pid
        && let Err(error) = store::set_watch_web_queued_prompt_receiver_pid_from(
            sessions_dir,
            &session.session_id,
            queued_prompt_id,
            receiver_pid,
        )
    {
        tracing::warn!(
            session_id = %session.session_id,
            error = %error,
            "failed to save the receiving process for a watch-web action event"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use rstest::{fixture, rstest};
    use serde_json::json;
    use tempfile::tempdir;

    use super::{ActionEventMessage, send_action_event_message};
    use crate::commands::agent::store::{self, WatchWebActionEventKind};
    use crate::commands::agent::types::{Engine, Session};

    #[fixture]
    fn sessions_dir() -> tempfile::TempDir {
        tempdir().unwrap()
    }

    #[fixture]
    fn codex_session() -> Session {
        serde_json::from_value(json!({
            "session_id": "fixture-session",
            "engine": "codex",
            "cwd": "/fixture/worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": "running",
            "created_at": "2026-03-14T09:26:53Z",
            "updated_at": "2026-03-14T09:26:53Z",
            "last_message": null,
        }))
        .unwrap()
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn action_delivery_records_its_kind_with_the_transcript_message_id(
        sessions_dir: tempfile::TempDir,
        codex_session: Session,
        #[case] engine: Engine,
    ) {
        let mut session = codex_session;
        session.engine = engine;
        let receiver_pid = (engine == Engine::Claude).then_some(4242);
        let message_content = "<armyknife-todo-completed>The user marked the to-do as done: Review the fixture.</armyknife-todo-completed>";
        let mut delivered_message = None;

        send_action_event_message(
            sessions_dir.path(),
            &session,
            ActionEventMessage {
                marker: None,
                message_content,
                event_text: "The user marked the to-do as done: Review the fixture.",
                attachments: &[],
                action_event_kind: WatchWebActionEventKind::TodoCompleted,
                todo: None,
            },
            |session, content| {
                delivered_message = Some((session.session_id.clone(), content.to_owned()));
                Ok(receiver_pid)
            },
        )
        .unwrap();

        let mut prompt =
            store::watch_web_queued_prompts_from(sessions_dir.path(), &session.session_id)
                .unwrap()
                .pop()
                .unwrap();
        let message_id = prompt.message_id.clone().unwrap();
        prompt.message_id = Some("<message-id>".to_owned());
        prompt.sent_at = chrono::Utc
            .with_ymd_and_hms(2026, 3, 14, 9, 26, 53)
            .unwrap();
        let delivered_message = delivered_message.unwrap();

        assert_eq!(
            (
                prompt,
                delivered_message.0,
                delivered_message.1.replace(&message_id, "<message-id>"),
            ),
            (
                store::WatchWebQueuedPrompt {
                    id: 1,
                    message_id: Some("<message-id>".to_owned()),
                    content: "The user marked the to-do as done: Review the fixture.".to_owned(),
                    action_event_kind: Some(WatchWebActionEventKind::TodoCompleted),
                    action_event_data: None,
                    attachments: Vec::new(),
                    resolved: false,
                    receiver_pid,
                    sent_at: chrono::Utc
                        .with_ymd_and_hms(2026, 3, 14, 9, 26, 53)
                        .unwrap(),
                    hold: None,
                },
                "fixture-session".to_owned(),
                "<armyknife-todo-completed>The user marked the to-do as done: Review the fixture.</armyknife-todo-completed>\n<!-- armyknife-queued-prompt-id:<message-id> -->".to_owned(),
            ),
        );
    }

    #[rstest]
    fn codex_action_delivery_removes_its_record_when_delivery_fails(
        sessions_dir: tempfile::TempDir,
        codex_session: Session,
    ) {
        let message_content = "<armyknife-todo-rejected>The user rejected the to-do: Review the fixture.</armyknife-todo-rejected>";
        let error = send_action_event_message(
            sessions_dir.path(),
            &codex_session,
            ActionEventMessage {
                marker: None,
                message_content,
                event_text: "The user rejected the to-do: Review the fixture.",
                attachments: &[],
                action_event_kind: WatchWebActionEventKind::TodoRejected,
                todo: None,
            },
            |_, _| Err(anyhow::anyhow!("delivery failed")),
        )
        .unwrap_err();
        let prompts =
            store::watch_web_queued_prompts_from(sessions_dir.path(), &codex_session.session_id)
                .unwrap();

        assert_eq!(
            (error.to_string(), prompts),
            (
                "delivery failed".to_owned(),
                Vec::<store::WatchWebQueuedPrompt>::new()
            ),
        );
    }
}
