//! Proposal and to-do cards referred to as `<session-id>/proposal-<seq>` and
//! `<session-id>/todo-<seq>`.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use anyhow::Result;
use axum::http::StatusCode;
use serde::Serialize;

use super::super::messages::proposal_summary;
use super::cache::Lookup;
use crate::commands::agent::store::{
    AgentProposal, AgentTodo, ProposalResolution, TodoResolution, WatchWebReadStore,
};

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CardReference {
    reference: String,
    title: String,
    state: CardState,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolved_at: Option<String>,
    /// Only proposals have options.
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<Vec<CardOption>>,
    /// Only to-dos have a detail.
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    /// Set on a rejected to-do, whose state stays `done`: a page that is already open drops a
    /// whole response holding a state it does not know.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    rejected: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct CardOption {
    label: String,
    chosen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CardState {
    Waiting,
    Answered,
    Done,
    Withdrawn,
}

/// Not cached: a card can be answered at any moment, and reading it needs no outside service.
pub(super) async fn lookup(
    store: &WatchWebReadStore,
    keys: &[String],
) -> Result<Lookup<String, CardReference>, StatusCode> {
    let store = store.clone();
    let keys = keys.to_vec();
    tokio::task::spawn_blocking(move || {
        let mut lookup = Lookup {
            found: Vec::new(),
            failed: Vec::new(),
        };
        let mut lists = SessionLists::default();
        for key in keys {
            match card(&store, &mut lists, &key) {
                Ok(Some(card)) => lookup.found.push(card),
                Ok(None) => {}
                Err(error) if super::super::is_invalid_session_id_error(&error) => {}
                Err(error) => {
                    tracing::warn!(%error, %key, "failed to look up a referenced card");
                    lookup.failed.push(key);
                }
            }
        }
        lookup
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// The lists read for one request, by session ID.
#[derive(Default)]
struct SessionLists {
    proposals: HashMap<String, Vec<AgentProposal>>,
    todos: HashMap<String, Vec<AgentTodo>>,
}

fn read_once<'a, T>(
    lists: &'a mut HashMap<String, Vec<T>>,
    session_id: &str,
    read: impl FnOnce() -> Result<Vec<T>>,
) -> Result<&'a Vec<T>> {
    Ok(match lists.entry(session_id.to_owned()) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry.insert(read()?),
    })
}

/// Returns `None` for a key that names no card.
fn card(
    store: &WatchWebReadStore,
    lists: &mut SessionLists,
    key: &str,
) -> Result<Option<CardReference>> {
    let Some((session_id, card_id)) = key.split_once('/') else {
        return Ok(None);
    };
    let Some((kind, seq)) = card_id.split_once('-') else {
        return Ok(None);
    };
    let Ok(seq) = seq.parse::<u32>().map(i64::from) else {
        return Ok(None);
    };
    match kind {
        "proposal" => read_once(&mut lists.proposals, session_id, || {
            store.agent_proposals(session_id)
        })?
        .iter()
        .find(|proposal| proposal.seq == seq)
        .map(|proposal| proposal_card(key, proposal))
        .transpose(),
        "todo" => Ok(read_once(&mut lists.todos, session_id, || {
            store.agent_todos(session_id)
        })?
        .iter()
        .find(|todo| todo.seq == seq)
        .map(|todo| todo_card(key, todo))),
        _ => Ok(None),
    }
}

fn proposal_card(key: &str, proposal: &AgentProposal) -> Result<CardReference> {
    let summary = proposal_summary(proposal)?;
    let state = match proposal.resolution {
        Some(ProposalResolution::Withdrawn) => CardState::Withdrawn,
        None if summary.waiting => CardState::Waiting,
        None => CardState::Answered,
    };
    let options = summary
        .options
        .into_iter()
        .enumerate()
        .map(|(index, option)| CardOption {
            label: option.label,
            chosen: summary.choice == Some(index),
        })
        .collect();
    Ok(CardReference {
        reference: key.to_owned(),
        title: summary.title,
        state,
        resolved_at: proposal.resolved_at.map(|at| at.to_rfc3339()),
        options: Some(options),
        detail: None,
        rejected: false,
    })
}

fn todo_card(key: &str, todo: &AgentTodo) -> CardReference {
    CardReference {
        reference: key.to_owned(),
        title: todo.title.clone(),
        state: match todo.resolution {
            None => CardState::Waiting,
            Some(TodoResolution::Completed | TodoResolution::Rejected) => CardState::Done,
            Some(TodoResolution::Withdrawn) => CardState::Withdrawn,
        },
        resolved_at: todo.completed_at.map(|at| at.to_rfc3339()),
        options: None,
        detail: todo.detail.clone(),
        rejected: todo.resolution == Some(TodoResolution::Rejected),
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::lookup;
    use crate::commands::agent::store::{self, WatchWebReadStore};

    const BODY: &str = r#"{"title":"Pick a format","summary":null,"options":[{"label":"Format A"},{"label":"Format B"}]}"#;
    const CREATED_AT: &str = "2026-06-01T12:00:00+00:00";
    const RESOLVED_AT: &str = "2026-06-01T12:06:00+00:00";

    #[fixture]
    fn sessions_dir() -> TempDir {
        let sessions_dir = tempfile::tempdir().expect("temporary sessions directory should exist");
        let connection =
            store::open_connection(sessions_dir.path()).expect("session database should open");
        connection
            .execute(
                indoc! {r#"
                    INSERT INTO agent_proposal
                        (session_id, seq, body, created_at, answer, resolved_at, resolution)
                    VALUES
                        ('sample-session', 1, ?1, ?2, NULL, NULL, NULL),
                        ('sample-session', 2, ?1, ?2, '{"choice":1,"comment":null}', ?3, NULL),
                        ('sample-session', 3, ?1, ?2, '{"choice":null,"comment":null}', ?3, NULL),
                        ('sample-session', 4, ?1, ?2, NULL, ?3, NULL),
                        ('sample-session', 5, ?1, ?2, NULL, ?3, 'withdrawn'),
                        ('sample-session', 6, 'unreadable', ?2, NULL, NULL, NULL)
                "#},
                [BODY, CREATED_AT, RESOLVED_AT],
            )
            .expect("proposals should be inserted");
        connection
            .execute(
                indoc! {"
                    INSERT INTO agent_todo
                        (session_id, seq, title, detail, created_at, folded, completed_at, resolution)
                    VALUES
                        ('sample-session', 1, 'Check the page', NULL, ?1, 1, NULL, NULL),
                        ('sample-session', 2, 'Check the page', 'Open the preview.', ?1, 0, ?2, 'completed'),
                        ('sample-session', 3, 'Check the page', NULL, ?1, 0, ?2, 'rejected'),
                        ('sample-session', 4, 'Check the page', NULL, ?1, 0, ?2, 'withdrawn')
                "},
                [CREATED_AT, RESOLVED_AT],
            )
            .expect("to-dos should be inserted");
        sessions_dir
    }

    async fn answer(sessions_dir: &TempDir, key: &str) -> Value {
        let store = WatchWebReadStore::open(sessions_dir.path());
        let answer = lookup(&store, &[key.to_owned()])
            .await
            .expect("lookup should finish");
        serde_json::to_value(answer).expect("lookup should serialize")
    }

    fn options(chosen: [bool; 2]) -> Value {
        json!([
            {"label": "Format A", "chosen": chosen[0]},
            {"label": "Format B", "chosen": chosen[1]},
        ])
    }

    #[rstest]
    #[case::waiting_proposal(json!({
        "reference": "sample-session/proposal-1",
        "title": "Pick a format",
        "state": "waiting",
        "options": options([false, false]),
    }))]
    #[case::chosen_proposal(json!({
        "reference": "sample-session/proposal-2",
        "title": "Pick a format",
        "state": "answered",
        "resolvedAt": RESOLVED_AT,
        "options": options([false, true]),
    }))]
    #[case::no_option_fits(json!({
        "reference": "sample-session/proposal-3",
        "title": "Pick a format",
        "state": "answered",
        "resolvedAt": RESOLVED_AT,
        "options": options([false, false]),
    }))]
    #[case::resolved_without_an_answer(json!({
        "reference": "sample-session/proposal-4",
        "title": "Pick a format",
        "state": "answered",
        "resolvedAt": RESOLVED_AT,
        "options": options([false, false]),
    }))]
    #[case::withdrawn_proposal(json!({
        "reference": "sample-session/proposal-5",
        "title": "Pick a format",
        "state": "withdrawn",
        "resolvedAt": RESOLVED_AT,
        "options": options([false, false]),
    }))]
    #[case::folded_todo(json!({
        "reference": "sample-session/todo-1",
        "title": "Check the page",
        "state": "waiting",
    }))]
    #[case::completed_todo(json!({
        "reference": "sample-session/todo-2",
        "title": "Check the page",
        "state": "done",
        "resolvedAt": RESOLVED_AT,
        "detail": "Open the preview.",
    }))]
    #[case::rejected_todo(json!({
        "reference": "sample-session/todo-3",
        "title": "Check the page",
        "state": "done",
        "resolvedAt": RESOLVED_AT,
        "rejected": true,
    }))]
    #[case::withdrawn_todo(json!({
        "reference": "sample-session/todo-4",
        "title": "Check the page",
        "state": "withdrawn",
        "resolvedAt": RESOLVED_AT,
    }))]
    #[tokio::test]
    async fn answers_a_card_with_its_state(#[case] card: Value, sessions_dir: TempDir) {
        let key = card["reference"]
            .as_str()
            .expect("expected card should name its reference")
            .to_owned();

        assert_eq!(
            answer(&sessions_dir, &key).await,
            json!({"found": [card], "failed": []}),
        );
    }

    #[rstest]
    #[case::missing_card("sample-session/proposal-99")]
    #[case::other_session("other-session/proposal-1")]
    #[case::without_a_session("proposal-1")]
    #[case::invalid_session_id("../proposal-1")]
    #[case::unknown_kind("sample-session/note-1")]
    #[case::not_a_number("sample-session/todo-x")]
    #[tokio::test]
    async fn leaves_out_a_key_that_names_no_card(#[case] key: &str, sessions_dir: TempDir) {
        assert_eq!(
            answer(&sessions_dir, key).await,
            json!({"found": [], "failed": []}),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn answers_every_card_of_one_request(sessions_dir: TempDir) {
        let store = WatchWebReadStore::open(sessions_dir.path());
        let keys = [
            "sample-session/todo-1",
            "sample-session/proposal-1",
            "sample-session/todo-99",
            "sample-session/todo-3",
        ]
        .map(str::to_owned);

        let answer = lookup(&store, &keys).await.expect("lookup should finish");

        assert_eq!(
            serde_json::to_value(answer).expect("lookup should serialize"),
            json!({
                "found": [
                    {
                        "reference": "sample-session/todo-1",
                        "title": "Check the page",
                        "state": "waiting",
                    },
                    {
                        "reference": "sample-session/proposal-1",
                        "title": "Pick a format",
                        "state": "waiting",
                        "options": options([false, false]),
                    },
                    {
                        "reference": "sample-session/todo-3",
                        "title": "Check the page",
                        "state": "done",
                        "resolvedAt": RESOLVED_AT,
                        "rejected": true,
                    },
                ],
                "failed": [],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn reports_a_card_it_cannot_read(sessions_dir: TempDir) {
        assert_eq!(
            answer(&sessions_dir, "sample-session/proposal-6").await,
            json!({"found": [], "failed": ["sample-session/proposal-6"]}),
        );
    }
}
