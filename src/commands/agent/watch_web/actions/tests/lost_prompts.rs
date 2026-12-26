use axum::http::StatusCode;
use chrono::Utc;
use rstest::rstest;
use tower::ServiceExt;

use super::held_prompts::{SESSION_ID, held, holds, message_id, sessions_dir};
use super::{ActionContext, action_context, post_empty, session};
use crate::commands::agent::codex_steer::RunningTurn;
use crate::commands::agent::store::{self, WatchWebPromptHold, held_prompts};
use crate::commands::agent::types::{Engine, Session, SessionStatus};
use crate::commands::agent::watch_web::actions::lost_prompts::LostPrompts;

const UNDELIVERED: Option<WatchWebPromptHold> = Some(WatchWebPromptHold::Undelivered);

fn running(turn_id: &str) -> RunningTurn {
    RunningTurn::InProgress(turn_id.to_owned())
}

fn unknown() -> RunningTurn {
    RunningTurn::Unknown(anyhow::anyhow!("fixture timeout"))
}

/// A Codex session whose transcript shows that it received the listed messages.
fn codex_session(context: &ActionContext, received: &[u8]) -> Session {
    let transcript = context.temp_dir.path().join("transcript.jsonl");
    let lines = received
        .iter()
        .map(|number| {
            format!(
                "<!-- armyknife-queued-prompt-id:{} -->\n",
                message_id(*number)
            )
        })
        .collect::<String>();
    std::fs::write(&transcript, lines).unwrap();
    let mut session = session(SESSION_ID);
    session.engine = Engine::Codex;
    session.status = SessionStatus::Running;
    session.transcript_path = Some(transcript);
    session
}

fn insert(
    context: &ActionContext,
    message_id: &str,
    content: &str,
    event_kind: Option<store::WatchWebActionEventKind>,
) -> i64 {
    store::insert_watch_web_queued_prompt_from(
        &sessions_dir(context),
        SESSION_ID,
        message_id,
        content,
        &[],
        event_kind,
        Utc::now(),
    )
    .unwrap()
}

fn find(context: &ActionContext) -> LostPrompts {
    LostPrompts::find(&sessions_dir(context)).unwrap()
}

fn revision(context: &ActionContext) -> i64 {
    store::session_store_revision_from(&sessions_dir(context)).unwrap()
}

#[rstest]
#[case::turn_still_running(vec![running("a"), running("a")], None, false)]
#[case::turn_stopped(vec![running("a"), RunningTurn::Idle], UNDELIVERED, true)]
#[case::next_turn_already_started(vec![running("a"), running("b")], UNDELIVERED, true)]
#[case::no_turn_on_startup(vec![RunningTurn::Idle], UNDELIVERED, true)]
#[case::refused(vec![RunningTurn::Refused(anyhow::anyhow!("fixture rejection"))], None, true)]
#[case::unknown(vec![unknown()], None, false)]
#[case::known_after_unknown(vec![unknown(), running("a"), RunningTurn::Idle], UNDELIVERED, true)]
fn message_is_settled_once_the_turn_running_on_startup_ends(
    #[case] turns: Vec<RunningTurn>,
    #[case] hold: Option<WatchWebPromptHold>,
    #[case] done: bool,
    action_context: ActionContext,
) {
    action_context.save_session(&codex_session(&action_context, &[]));
    insert(&action_context, &message_id(1), "first", None);
    let mut lost = find(&action_context);
    let checks = turns.len();
    *action_context.runtime.codex_turns.lock().unwrap() = turns.into();
    let before = revision(&action_context);

    for _ in 0..checks {
        lost.check(action_context.runtime.as_ref());
    }

    assert_eq!(
        (
            holds(&action_context),
            lost.is_empty(),
            revision(&action_context) != before,
        ),
        (vec![held("first", hold)], done, hold.is_some()),
    );
}

enum LeftAlone {
    Received,
    LaunchPrompt,
    NotificationCard,
    ClaudeSession,
    ArchivedSession,
    NoTranscript,
    UnreadableTranscript,
}

#[rstest]
#[case::received(LeftAlone::Received)]
#[case::launch_prompt(LeftAlone::LaunchPrompt)]
#[case::notification_card(LeftAlone::NotificationCard)]
#[case::claude_session(LeftAlone::ClaudeSession)]
#[case::archived_session(LeftAlone::ArchivedSession)]
#[case::no_transcript(LeftAlone::NoTranscript)]
#[case::unreadable_transcript(LeftAlone::UnreadableTranscript)]
fn message_that_may_not_be_lost_stays_as_it_is(
    #[case] case: LeftAlone,
    action_context: ActionContext,
) {
    let mut session = codex_session(&action_context, &[1]);
    let mut id = message_id(2);
    let mut event_kind = None;
    match case {
        LeftAlone::Received => id = message_id(1),
        LeftAlone::LaunchPrompt => id = store::watch_web_launch_session_id("fixture-launch"),
        LeftAlone::NotificationCard => {
            event_kind = Some(store::WatchWebActionEventKind::TodoCompleted);
        }
        LeftAlone::ClaudeSession => session.engine = Engine::Claude,
        LeftAlone::ArchivedSession => session.archived_at = Some(Utc::now()),
        LeftAlone::NoTranscript => session.transcript_path = None,
        LeftAlone::UnreadableTranscript => {
            session.transcript_path = Some(action_context.temp_dir.path().join("missing.jsonl"));
        }
    }
    action_context.save_session(&session);
    insert(&action_context, &id, "first", event_kind);
    let before = revision(&action_context);

    find(&action_context).check(action_context.runtime.as_ref());

    assert_eq!(
        (holds(&action_context), revision(&action_context)),
        (vec![held("first", None)], before),
    );
}

#[rstest]
fn message_sent_after_startup_stays_queued(action_context: ActionContext) {
    action_context.save_session(&codex_session(&action_context, &[]));
    insert(&action_context, &message_id(1), "first", None);
    let mut lost = find(&action_context);
    insert(&action_context, &message_id(2), "second", None);

    lost.check(action_context.runtime.as_ref());

    assert_eq!(
        holds(&action_context),
        vec![held("first", UNDELIVERED), held("second", None)],
    );
}

#[rstest]
fn received_message_is_not_looked_at_again(action_context: ActionContext) {
    action_context.save_session(&codex_session(&action_context, &[1]));
    insert(&action_context, &message_id(1), "first", None);

    find(&action_context).check(action_context.runtime.as_ref());

    assert!(find(&action_context).is_empty());
}

#[rstest]
#[case::dropped(&[], UNDELIVERED)]
#[case::received(&[2], None)]
fn interrupted_resend_leaves_one_message(
    #[case] received: &[u8],
    #[case] hold: Option<WatchWebPromptHold>,
    action_context: ActionContext,
) {
    action_context.save_session(&codex_session(&action_context, received));
    let dir = sessions_dir(&action_context);
    let source = insert(&action_context, &message_id(1), "source", None);
    held_prompts::mark_undelivered(&dir, SESSION_ID, source).unwrap();
    store::set_watch_web_queued_prompt_resend_message_id_from(
        &dir,
        SESSION_ID,
        source,
        &message_id(2),
    )
    .unwrap();
    insert(&action_context, &message_id(2), "again", None);
    let before = revision(&action_context);

    find(&action_context).check(action_context.runtime.as_ref());

    // The source message disappears either way.
    assert_eq!(
        (holds(&action_context), revision(&action_context) != before),
        (vec![held("again", hold)], true),
    );
}

#[rstest]
#[tokio::test]
async fn settled_message_can_be_sent_again(action_context: ActionContext) {
    action_context.save_session(&codex_session(&action_context, &[]));
    insert(&action_context, &message_id(1), "first", None);
    find(&action_context).check(action_context.runtime.as_ref());

    let response = action_context
        .router()
        .oneshot(post_empty(&format!(
            "/sessions/{SESSION_ID}/queued-prompts/{}/resend",
            message_id(1)
        )))
        .await
        .unwrap();

    assert_eq!(
        (response.status(), holds(&action_context)),
        (StatusCode::OK, vec![held("first", None)]),
    );
}
