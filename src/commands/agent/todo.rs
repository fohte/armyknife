use std::io::Read;
use std::num::ParseIntError;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};

use super::error::CcError;
use super::{delegated_request_notification, store};
use crate::shared::env_var::EnvVars;

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum TodoCommands {
    /// Record one task the user needs to do
    #[command(
        long_about = r#"Record one task the user needs to do for the calling session.
Use a proposal when the user should choose from options.

Read a JSON object from stdin with a required title and optional detail and folded marker:

{
  "title": "Check the layout on an iPhone",
  "detail": "Open the preview and confirm the header fits.",
  "folded": true
}

Set folded to true when the user needs to check the task later. It starts folded and is marked as added folded in watch-web.

When `agent.delegated_request_notification` is configured and this session has an available parent, a delegated session forwards the request. Otherwise, it is recorded. After forwarding, wait for the parent to respond, then end this turn.

In watch-web, todo card `detail` and `comment` text can embed local PNG, JPEG, GIF, or WebP images using `![](<absolute path>)`."#
    )]
    Add(AddArgs),
    /// Replace one of this session's pending tasks from JSON read from stdin
    Edit(EditArgs),
    /// Withdraw one of this session's pending tasks
    Withdraw(WithdrawArgs),
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct AddArgs {}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct EditArgs {
    /// Number of the todo, as `2` or `todo-2`
    #[arg(value_parser = parse_seq)]
    seq: i64,
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct WithdrawArgs {
    /// Number of the todo, as `2` or `todo-2`
    #[arg(value_parser = parse_seq)]
    seq: i64,
    /// Optional reason for withdrawing the todo
    #[arg(long)]
    comment: Option<String>,
}

fn parse_seq(value: &str) -> Result<i64, ParseIntError> {
    // Unsigned, so `todo--2` is rejected instead of read as -2.
    value
        .strip_prefix("todo-")
        .unwrap_or(value)
        .parse::<u32>()
        .map(i64::from)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TodoBody {
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) detail: Option<String>,
    #[serde(default)]
    pub(crate) folded: bool,
}

pub fn run(command: &TodoCommands) -> Result<()> {
    match command {
        TodoCommands::Add(_) => add(),
        TodoCommands::Edit(args) => edit(args),
        TodoCommands::Withdraw(args) => withdraw(args),
    }
}

fn edit(args: &EditArgs) -> Result<()> {
    let session_id = EnvVars::load()
        .own_session_id()
        .ok_or(CcError::SelfSessionUnknown)?;
    let sessions_dir = store::sessions_dir()?;
    let stdin = std::io::stdin();
    edit_todo(&sessions_dir, &session_id, args.seq, stdin.lock())?;
    println!("Edited todo-{}", args.seq);
    Ok(())
}

fn edit_todo(sessions_dir: &Path, session_id: &str, seq: i64, input: impl Read) -> Result<()> {
    let body = read_todo_body(input)?;
    let _todo_lock = store::lock_agent_todo_resolution(sessions_dir, session_id)?;
    ensure!(
        store::edit_agent_todo_from(
            sessions_dir,
            session_id,
            seq,
            &body.title,
            body.detail.as_deref(),
            body.folded,
        )?,
        "todo is already resolved or does not exist"
    );
    Ok(())
}

fn withdraw(args: &WithdrawArgs) -> Result<()> {
    let session_id = EnvVars::load()
        .own_session_id()
        .ok_or(CcError::SelfSessionUnknown)?;
    let sessions_dir = store::sessions_dir()?;
    withdraw_todo(
        &sessions_dir,
        &session_id,
        args.seq,
        args.comment.as_deref(),
    )?;
    println!("Withdrew todo-{}", args.seq);
    Ok(())
}

fn withdraw_todo(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    comment: Option<&str>,
) -> Result<()> {
    let comment = comment.map(str::trim).filter(|comment| !comment.is_empty());
    let _todo_lock = store::lock_agent_todo_resolution(sessions_dir, session_id)?;
    ensure!(
        store::resolve_agent_todo_from_with_reason(
            sessions_dir,
            session_id,
            seq,
            store::TodoResolution::Withdrawn,
            comment,
            store::WithdrawalReason::Manual,
        )?,
        "todo is already resolved or does not exist"
    );
    Ok(())
}

fn add() -> Result<()> {
    let session_id = EnvVars::load()
        .own_session_id()
        .ok_or(CcError::SelfSessionUnknown)?;
    let sessions_dir = store::sessions_dir()?;
    let stdin = std::io::stdin();
    match add_or_forward(
        &sessions_dir,
        &session_id,
        stdin.lock(),
        || crate::shared::config::load_config().map(|config| config.agent),
        |recipient, message| {
            super::peer::notify::notify(recipient, message, Some(&session_id), None).map(|_| ())
        },
    )? {
        delegated_request_notification::RequestOutcome::Recorded(seq) => {
            println!("Recorded todo-{seq}")
        }
        delegated_request_notification::RequestOutcome::Forwarded => {
            println!(
                "Forwarded the request to the parent. Wait for the parent's response, then end this turn."
            );
        }
    }
    Ok(())
}

fn add_or_forward(
    sessions_dir: &Path,
    session_id: &str,
    input: impl Read,
    load_config: impl FnOnce() -> Result<crate::shared::config::AgentConfig>,
    notify: impl FnMut(&str, &str) -> Result<()>,
) -> Result<delegated_request_notification::RequestOutcome<i64>> {
    let body = read_todo_body(input)?;
    let (session, agent_config) =
        delegated_request_notification::load_routing_context(sessions_dir, session_id, load_config);
    delegated_request_notification::notify_or_record(
        sessions_dir,
        session.as_ref(),
        "todo",
        &body,
        &agent_config,
        notify,
        || save_todo(sessions_dir, session_id, &body),
    )
}

fn save_todo(sessions_dir: &Path, session_id: &str, body: &TodoBody) -> Result<i64> {
    store::add_agent_todo_in(
        sessions_dir,
        session_id,
        &body.title,
        body.detail.as_deref(),
        body.folded,
    )
}

fn read_todo_body(mut input: impl Read) -> Result<TodoBody> {
    let mut raw = String::new();
    input
        .read_to_string(&mut raw)
        .context("reading todo JSON from stdin")?;
    let body: TodoBody = serde_json::from_str(&raw).context("parsing todo JSON")?;
    ensure!(
        !body.title.trim().is_empty(),
        "todo title must not be empty"
    );
    Ok(body)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use clap::Parser;
    use clap::error::ErrorKind;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{TodoCommands, add_or_forward, edit_todo, withdraw_todo};
    use crate::commands::agent::store::{self, TodoResolution};

    #[derive(Parser)]
    struct TodoCli {
        #[command(subcommand)]
        command: TodoCommands,
    }

    #[fixture]
    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("temporary sessions directory should be created")
    }

    fn stored_todos(sessions_dir: &Path) -> Vec<(String, Option<String>, bool, bool)> {
        crate::commands::agent::store::session_store_revision_from(sessions_dir)
            .expect("session store should initialize");
        let connection = rusqlite::Connection::open(sessions_dir.join("sessions.db"))
            .expect("session database should open");
        let mut statement = connection
            .prepare(
                "SELECT title, detail, folded, added_folded FROM agent_todo WHERE session_id = 'session-a' ORDER BY seq",
            )
            .expect("todo query should prepare");
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("todos should query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("todo bodies should load")
    }

    fn create_session(sessions_dir: &Path) {
        for session_id in ["session-a", "session-b"] {
            let session = serde_json::from_value(serde_json::json!({
                "session_id": session_id,
                "cwd": "/tmp/fixture-worktree",
                "status": "running",
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z",
            }))
            .expect("test session should deserialize");
            store::save_session_to(sessions_dir, &session).expect("test session should save");
        }
    }

    #[rstest]
    fn records_a_todo_with_optional_detail(sessions_dir: TempDir) {
        create_session(sessions_dir.path());
        let actual = add_or_forward(
            sessions_dir.path(),
            "session-a",
            std::io::Cursor::new(r#"{"title":"Check the page","detail":"Use a phone."}"#),
            || Ok(crate::shared::config::AgentConfig::default()),
            |_, _| Ok(()),
        )
        .expect("valid todo should save");

        assert_eq!(
            (actual, stored_todos(sessions_dir.path())),
            (
                crate::commands::agent::delegated_request_notification::RequestOutcome::Recorded(1),
                vec![(
                    "Check the page".to_string(),
                    Some("Use a phone.".to_string()),
                    false,
                    false,
                )],
            ),
        );
    }

    #[rstest]
    fn forwards_a_delegated_todo_without_recording_a_card(sessions_dir: TempDir) {
        crate::commands::agent::test_support::save_paused_parent_and_delegated_child(
            sessions_dir.path(),
            "session-a",
        )
        .expect("delegated sessions should save");
        let agent_config = crate::shared::config::AgentConfig {
            delegated_request_notification: Some("{session_id}: {request}".to_string()),
            ..Default::default()
        };
        let mut sent = None;

        let actual = add_or_forward(
            sessions_dir.path(),
            "session-a",
            std::io::Cursor::new(r#"{"title":"Check the page","detail":"Use a phone."}"#),
            move || Ok(agent_config),
            |recipient, message| {
                sent = Some((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("delegated todo should be forwarded");

        let expected_message = indoc! {r#"
            {
              "request": {
                "detail": "Use a phone.",
                "folded": false,
                "title": "Check the page"
              },
              "type": "todo"
            }
        "#};
        assert_eq!(
            (actual, stored_todos(sessions_dir.path()), sent),
            (
                crate::commands::agent::delegated_request_notification::RequestOutcome::Forwarded,
                vec![],
                Some((
                    "parent-session".to_string(),
                    format!("session-a: {}", expected_message.trim()),
                )),
            ),
        );
    }

    #[rstest]
    #[rstest]
    #[case::template_unset(None, &["parent-session"], Some("paused"))]
    #[case::no_parent(Some("{session_id}: {request}"), &[], None)]
    #[case::parent_missing(Some("{session_id}: {request}"), &["missing-parent"], None)]
    #[case::parent_ended(Some("{session_id}: {request}"), &["parent-session"], Some("ended"))]
    fn records_a_todo_when_forwarding_is_unavailable(
        sessions_dir: TempDir,
        #[case] template: Option<&str>,
        #[case] ancestors: &[&str],
        #[case] parent_status: Option<&str>,
    ) {
        crate::commands::agent::test_support::save_child_with_parent_state(
            sessions_dir.path(),
            "session-a",
            crate::commands::agent::types::ChildLaunchPermission::Deny,
            ancestors,
            parent_status,
        )
        .expect("child and optional parent sessions should save");
        let agent_config = crate::shared::config::AgentConfig {
            delegated_request_notification: template.map(str::to_string),
            ..Default::default()
        };
        let mut sent = Vec::new();

        let actual = add_or_forward(
            sessions_dir.path(),
            "session-a",
            std::io::Cursor::new(r#"{"title":"Check the page","detail":"Use a phone."}"#),
            move || Ok(agent_config),
            |recipient, message| {
                sent.push((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("todo should be saved when forwarding is unavailable");

        assert_eq!(
            (actual, stored_todos(sessions_dir.path()), sent),
            (
                crate::commands::agent::delegated_request_notification::RequestOutcome::Recorded(1),
                vec![(
                    "Check the page".to_string(),
                    Some("Use a phone.".to_string()),
                    false,
                    false,
                )],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn records_a_todo_when_child_launch_is_allowed_even_with_a_parent(sessions_dir: TempDir) {
        crate::commands::agent::test_support::save_child_with_parent_state(
            sessions_dir.path(),
            "session-a",
            crate::commands::agent::types::ChildLaunchPermission::Allow,
            &["parent-session"],
            Some("paused"),
        )
        .expect("parent and child sessions should save");
        let agent_config = crate::shared::config::AgentConfig {
            delegated_request_notification: Some("{session_id}: {request}".to_string()),
            ..Default::default()
        };
        let mut sent = Vec::new();

        let actual = add_or_forward(
            sessions_dir.path(),
            "session-a",
            std::io::Cursor::new(r#"{"title":"Check the page"}"#),
            move || Ok(agent_config),
            |recipient, message| {
                sent.push((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("non-delegated todo should be recorded");

        assert_eq!(
            (actual, stored_todos(sessions_dir.path()), sent),
            (
                crate::commands::agent::delegated_request_notification::RequestOutcome::Recorded(1),
                vec![("Check the page".to_string(), None, false, false)],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[case::omitted_marker(r#"{"title":"Check the page"}"#, false)]
    #[case::folded_marker(r#"{"title":"Check the page","folded":true}"#, true)]
    fn records_the_initial_fold_state(
        sessions_dir: TempDir,
        #[case] body: &str,
        #[case] folded: bool,
    ) {
        create_session(sessions_dir.path());
        add_or_forward(
            sessions_dir.path(),
            "session-a",
            std::io::Cursor::new(body),
            || Ok(crate::shared::config::AgentConfig::default()),
            |_, _| Ok(()),
        )
        .expect("valid todo should save");

        assert_eq!(
            stored_todos(sessions_dir.path()),
            vec![("Check the page".to_string(), None, folded, folded)],
        );
    }

    #[rstest]
    fn replaces_a_pending_todo_without_changing_its_identity_or_position(sessions_dir: TempDir) {
        create_session(sessions_dir.path());
        let seq = store::add_agent_todo_in(
            sessions_dir.path(),
            "session-a",
            "Original title",
            Some("Original detail"),
            true,
        )
        .expect("todo should save");
        let before =
            store::agent_todos_from(sessions_dir.path(), "session-a").expect("todo should load");
        let before_revision =
            store::session_store_revision_from(sessions_dir.path()).expect("revision should load");
        edit_todo(
            sessions_dir.path(),
            "session-a",
            seq,
            std::io::Cursor::new(
                r#"{"title":"Updated title","detail":"Updated detail","folded":false}"#,
            ),
        )
        .expect("pending todo should be editable");
        let after = store::agent_todos_from(sessions_dir.path(), "session-a")
            .expect("updated todo should load");
        let after_revision =
            store::session_store_revision_from(sessions_dir.path()).expect("revision should load");

        assert_eq!(
            (
                before[0].seq,
                before[0].created_at,
                after
                    .into_iter()
                    .map(|todo| (
                        todo.seq,
                        todo.title,
                        todo.detail,
                        todo.folded,
                        todo.added_folded,
                        todo.created_at,
                        todo.completed_at,
                        todo.resolution,
                        todo.comment,
                    ))
                    .collect::<Vec<_>>(),
                after_revision,
            ),
            (
                seq,
                before[0].created_at,
                vec![(
                    seq,
                    "Updated title".to_string(),
                    Some("Updated detail".to_string()),
                    false,
                    true,
                    before[0].created_at,
                    None,
                    None,
                    None,
                )],
                before_revision + 1,
            ),
        );
    }

    #[rstest]
    #[case::missing("missing")]
    #[case::another_session("another_session")]
    #[case::completed("completed")]
    #[case::rejected("rejected")]
    #[case::withdrawn("withdrawn")]
    fn refuses_to_edit_a_todo_that_is_not_pending(sessions_dir: TempDir, #[case] target: &str) {
        create_session(sessions_dir.path());
        let seq = if target == "another_session" {
            store::add_agent_todo_in(sessions_dir.path(), "session-b", "Other", None, false)
                .expect("other session todo should save")
        } else if target == "missing" {
            1
        } else {
            let seq =
                store::add_agent_todo_in(sessions_dir.path(), "session-a", "Existing", None, false)
                    .expect("todo should save");
            let resolution = match target {
                "completed" => TodoResolution::Completed,
                "rejected" => TodoResolution::Rejected,
                "withdrawn" => TodoResolution::Withdrawn,
                _ => unreachable!(),
            };
            store::resolve_agent_todo_from(sessions_dir.path(), "session-a", seq, resolution, None)
                .expect("todo should resolve");
            seq
        };
        let before =
            store::agent_todos_from(sessions_dir.path(), "session-a").expect("todos should load");
        let before_revision =
            store::session_store_revision_from(sessions_dir.path()).expect("revision should load");
        let error = edit_todo(
            sessions_dir.path(),
            "session-a",
            seq,
            std::io::Cursor::new(r#"{"title":"Replacement"}"#),
        )
        .err()
        .map(|error| error.to_string());
        let after =
            store::agent_todos_from(sessions_dir.path(), "session-a").expect("todos should load");
        let after_revision =
            store::session_store_revision_from(sessions_dir.path()).expect("revision should load");

        assert_eq!(
            (
                error,
                before.clone(),
                after,
                before_revision,
                after_revision
            ),
            (
                Some("todo is already resolved or does not exist".to_string()),
                before.clone(),
                before,
                before_revision,
                before_revision,
            ),
        );
    }

    #[rstest]
    fn withdraws_only_the_selected_session_todo_with_a_comment(sessions_dir: TempDir) {
        create_session(sessions_dir.path());
        let session_a_seq = store::add_agent_todo_in(
            sessions_dir.path(),
            "session-a",
            "Check the page",
            None,
            false,
        )
        .expect("todo should save");
        store::add_agent_todo_in(sessions_dir.path(), "session-b", "Other task", None, false)
            .expect("other session todo should save");
        withdraw_todo(
            sessions_dir.path(),
            "session-a",
            session_a_seq,
            Some("  The plan changed.  "),
        )
        .expect("todo should be withdrawn");

        let actual = ["session-a", "session-b"].map(|session_id| {
            store::agent_todos_from(sessions_dir.path(), session_id)
                .expect("todos should load")
                .into_iter()
                .map(|todo| (todo.title, todo.resolution, todo.comment))
                .collect::<Vec<_>>()
        });

        assert_eq!(
            actual,
            [
                vec![(
                    "Check the page".to_string(),
                    Some(TodoResolution::Withdrawn),
                    Some("The plan changed.".to_string()),
                )],
                vec![("Other task".to_string(), None, None)],
            ],
        );
    }

    #[rstest]
    #[case::number("3")]
    #[case::reference("todo-3")]
    fn parses_the_withdraw_command_and_optional_comment(#[case] seq: &str) {
        let cli =
            TodoCli::try_parse_from(["todo", "withdraw", seq, "--comment", "No longer needed."])
                .expect("withdraw arguments should parse");

        let actual = match cli.command {
            TodoCommands::Withdraw(args) => (args.seq, args.comment),
            TodoCommands::Add(_) | TodoCommands::Edit(_) => (0, None),
        };

        assert_eq!(actual, (3, Some("No longer needed.".to_string())));
    }

    #[rstest]
    #[case::number("3")]
    #[case::reference("todo-3")]
    fn parses_the_edit_command_sequence(#[case] seq: &str) {
        let cli =
            TodoCli::try_parse_from(["todo", "edit", seq]).expect("edit arguments should parse");
        let actual = match cli.command {
            TodoCommands::Edit(args) => args.seq,
            TodoCommands::Add(_) | TodoCommands::Withdraw(_) => 0,
        };

        assert_eq!(actual, 3);
    }

    #[rstest]
    #[case::another_kind("proposal-3")]
    #[case::not_a_number("todo-three")]
    #[case::negative_number("todo--3")]
    fn rejects_a_sequence_that_does_not_name_a_todo(#[case] seq: &str) {
        let error = TodoCli::try_parse_from(["todo", "edit", seq])
            .err()
            .map(|error| error.kind());

        assert_eq!(error, Some(ErrorKind::ValueValidation));
    }

    #[rstest]
    #[case::missing_title(
        r#"{"detail":"optional"}"#,
        "parsing todo JSON: missing field `title` at line 1 column 21"
    )]
    #[case::empty_title(r#"{"title":" "}"#, "todo title must not be empty")]
    #[case::unknown_field(
        r#"{"title":"Title","extra":true}"#,
        "parsing todo JSON: unknown field `extra`, expected one of `title`, `detail`, `folded` at line 1 column 24"
    )]
    fn rejects_invalid_todos_without_saving(
        sessions_dir: TempDir,
        #[case] input: &str,
        #[case] expected_error: &str,
    ) {
        crate::commands::agent::test_support::save_paused_parent_and_delegated_child(
            sessions_dir.path(),
            "session-a",
        )
        .expect("delegated sessions should save");
        let agent_config = crate::shared::config::AgentConfig {
            delegated_request_notification: Some("{session_id}: {request}".to_string()),
            ..Default::default()
        };
        let mut sent = Vec::new();

        let result = add_or_forward(
            sessions_dir.path(),
            "session-a",
            std::io::Cursor::new(input),
            move || Ok(agent_config),
            |recipient, message| {
                sent.push((recipient.to_string(), message.to_string()));
                Ok(())
            },
        );
        let error = result.err().map(|error| format!("{error:#}"));

        assert_eq!(
            (error, stored_todos(sessions_dir.path()), sent),
            (Some(expected_error.to_string()), Vec::new(), Vec::new())
        );
    }
}
