use std::io::{Read, Write};
use std::num::ParseIntError;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};

use super::error::CcError;
use super::{delegated_request_notification, store};
use crate::shared::env_var::EnvVars;

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum ProposalCommands {
    /// Record a proposal from JSON read from stdin
    #[command(
        long_about = r#"Record a proposal for the calling session. The JSON must have this shape:

{
  "title": "Choose a storage strategy",
  "summary": "Optional context for the choice",
  "options": [
    {
      "label": "Store it on disk",
      "description": "Write data after each update",
      "pros": ["Survives restarts"],
      "cons": ["Needs cleanup"],
      "recommended": true
    },
    {
      "label": "Keep it in memory"
    }
  ]
}

The title and each option label are required. There must be 2 to 9 options,
and at most one option may be recommended. Optional fields are summary,
description, pros, cons, and recommended.

When `agent.delegated_request_notification` is configured and this session has an available parent, a delegated session forwards the request. Otherwise, it is recorded. After forwarding, wait for the parent to respond, then end this turn.

The summary and option descriptions shown on the card can embed local PNG, JPEG, GIF, or WebP images using `![](<absolute path>)`."#
    )]
    Add(AddArgs),
    /// Replace one of this session's pending proposals from JSON read from stdin
    Edit(EditArgs),
    /// Read a proposal by session ID and sequence number
    Get(GetArgs),
    /// Withdraw one of this session's pending proposals
    Withdraw(WithdrawArgs),
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct AddArgs {}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct EditArgs {
    /// Number of the proposal, as `4` or `proposal-4`
    #[arg(value_parser = parse_seq)]
    seq: i64,
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct GetArgs {
    /// Session ID that owns the proposal
    session_id: String,
    /// Number of the proposal, as `4` or `proposal-4`
    #[arg(value_parser = parse_seq)]
    seq: i64,
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct WithdrawArgs {
    /// Number of the proposal, as `4` or `proposal-4`
    #[arg(value_parser = parse_seq)]
    seq: i64,
    /// Optional reason for withdrawing the proposal
    #[arg(long)]
    comment: Option<String>,
}

fn parse_seq(value: &str) -> Result<i64, ParseIntError> {
    // Unsigned, so `proposal--4` is rejected instead of read as -4.
    value
        .strip_prefix("proposal-")
        .unwrap_or(value)
        .parse::<u32>()
        .map(i64::from)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProposalBody {
    pub(crate) title: String,
    pub(crate) summary: Option<String>,
    pub(crate) options: Vec<ProposalOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProposalOption {
    pub(crate) label: String,
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) pros: Vec<String>,
    #[serde(default)]
    pub(crate) cons: Vec<String>,
    #[serde(default)]
    pub(crate) recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProposalAnswer {
    pub(crate) choice: Option<usize>,
    pub(crate) comment: Option<String>,
}

pub fn run(command: &ProposalCommands, output: &mut impl Write) -> Result<()> {
    match command {
        ProposalCommands::Add(_) => add(),
        ProposalCommands::Edit(args) => edit(args),
        ProposalCommands::Get(args) => get(args, output),
        ProposalCommands::Withdraw(args) => withdraw(args),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum ProposalResolutionKind {
    Answered,
    Withdrawn,
}

#[derive(Debug, Serialize)]
struct GetProposalOutput {
    session_id: String,
    seq: i64,
    body: ProposalBody,
    answer: Option<ProposalAnswer>,
    created_at: chrono::DateTime<chrono::Utc>,
    resolved_at: Option<chrono::DateTime<chrono::Utc>>,
    resolution: Option<ProposalResolutionKind>,
    withdrawal_reason: Option<store::WithdrawalReason>,
}

fn get(args: &GetArgs, output: &mut impl Write) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    let proposal = get_proposal(&sessions_dir, &args.session_id, args.seq)?;
    writeln!(output, "{}", serde_json::to_string_pretty(&proposal)?)?;
    Ok(())
}

fn get_proposal(sessions_dir: &Path, session_id: &str, seq: i64) -> Result<GetProposalOutput> {
    let proposal = store::agent_proposal_from(sessions_dir, session_id, seq)?
        .ok_or_else(|| anyhow::anyhow!("proposal not found: {session_id}:{seq}"))?;
    let body = serde_json::from_str(&proposal.body).context("parsing stored proposal body")?;
    let answer = proposal
        .answer
        .map(|answer| serde_json::from_str(&answer).context("parsing stored proposal answer"))
        .transpose()?;
    let resolution = match (answer.is_some(), proposal.resolution) {
        (true, _) => Some(ProposalResolutionKind::Answered),
        (false, Some(store::ProposalResolution::Withdrawn)) => {
            Some(ProposalResolutionKind::Withdrawn)
        }
        (false, None) => None,
    };
    Ok(GetProposalOutput {
        session_id: proposal.session_id,
        seq: proposal.seq,
        body,
        answer,
        created_at: proposal.created_at,
        resolved_at: proposal.resolved_at,
        resolution,
        withdrawal_reason: proposal.withdrawal_reason,
    })
}

fn edit(args: &EditArgs) -> Result<()> {
    let session_id = EnvVars::load()
        .own_session_id()
        .ok_or(CcError::SelfSessionUnknown)?;
    let sessions_dir = store::sessions_dir()?;
    let stdin = std::io::stdin();
    edit_proposal(&sessions_dir, &session_id, args.seq, stdin.lock())?;
    println!("Edited proposal-{}", args.seq);
    Ok(())
}

fn edit_proposal(sessions_dir: &Path, session_id: &str, seq: i64, input: impl Read) -> Result<()> {
    let body = read_proposal_body(input)?;
    let body_json = serde_json::to_string(&body).context("serializing validated proposal")?;
    let _proposal_lock = store::lock_agent_proposal_resolution_from(sessions_dir, session_id, seq)?;
    ensure!(
        store::edit_agent_proposal_from(sessions_dir, session_id, seq, &body_json)?,
        "proposal is already resolved or does not exist"
    );
    Ok(())
}

fn withdraw(args: &WithdrawArgs) -> Result<()> {
    let session_id = EnvVars::load()
        .own_session_id()
        .ok_or(CcError::SelfSessionUnknown)?;
    let sessions_dir = store::sessions_dir()?;
    withdraw_proposal(
        &sessions_dir,
        &session_id,
        args.seq,
        args.comment.as_deref(),
    )?;
    println!("Withdrew proposal-{}", args.seq);
    Ok(())
}

fn withdraw_proposal(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    comment: Option<&str>,
) -> Result<()> {
    let comment = comment.map(str::trim).filter(|comment| !comment.is_empty());
    let _proposal_lock = store::lock_agent_proposal_resolution_from(sessions_dir, session_id, seq)?;
    ensure!(
        store::resolve_agent_proposal_from_with_reason(
            sessions_dir,
            session_id,
            seq,
            comment,
            store::WithdrawalReason::Manual,
        )?,
        "proposal is already resolved or does not exist"
    );
    Ok(())
}

fn add() -> Result<()> {
    let session_id = EnvVars::load()
        .own_session_id()
        .ok_or(CcError::SelfSessionUnknown)?;
    let sessions_dir = store::sessions_dir()?;
    match add_or_forward(
        &sessions_dir,
        &session_id,
        std::io::stdin().lock(),
        || crate::shared::config::load_config().map(|config| config.agent),
        |recipient, message| {
            super::peer::notify::notify(recipient, message, Some(&session_id), None).map(|_| ())
        },
    )? {
        delegated_request_notification::RequestOutcome::Recorded(seq) => {
            println!("Recorded proposal-{seq}")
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
    let body = read_proposal_body(input)?;
    let (session, agent_config) =
        delegated_request_notification::load_routing_context(sessions_dir, session_id, load_config);
    delegated_request_notification::notify_or_record(
        sessions_dir,
        session.as_ref(),
        "proposal",
        &body,
        &agent_config,
        notify,
        || save_proposal(sessions_dir, session_id, &body),
    )
}

fn save_proposal(sessions_dir: &Path, session_id: &str, body: &ProposalBody) -> Result<i64> {
    let body_json = serde_json::to_string(&body).context("serializing validated proposal")?;
    store::add_agent_proposal_in(sessions_dir, session_id, &body_json)
}

fn read_proposal_body(mut input: impl Read) -> Result<ProposalBody> {
    let mut raw = String::new();
    input
        .read_to_string(&mut raw)
        .context("reading proposal JSON from stdin")?;
    let body: ProposalBody = serde_json::from_str(&raw).context("parsing proposal JSON")?;
    validate_body(&body)?;
    Ok(body)
}

fn validate_body(body: &ProposalBody) -> Result<()> {
    ensure!(
        !body.title.trim().is_empty(),
        "proposal title must not be empty"
    );
    ensure!(
        (2..=9).contains(&body.options.len()),
        "proposal must contain between 2 and 9 options"
    );
    ensure!(
        body.options
            .iter()
            .all(|option| !option.label.trim().is_empty()),
        "proposal option labels must not be empty"
    );
    ensure!(
        body.options
            .iter()
            .filter(|option| option.recommended)
            .count()
            <= 1,
        "proposal may have at most one recommended option"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use clap::Parser;
    use clap::error::ErrorKind;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde_json::Value;
    use tempfile::TempDir;

    use super::{
        ProposalCommands, add_or_forward, edit_proposal, get_proposal, run, withdraw_proposal,
    };
    use crate::commands::agent::store::{self, ProposalResolution};

    #[derive(Parser)]
    struct ProposalCli {
        #[command(subcommand)]
        command: ProposalCommands,
    }

    #[fixture]
    fn sessions_dir() -> TempDir {
        let sessions_dir =
            tempfile::tempdir().expect("temporary sessions directory should be created");
        for session_id in ["session-a", "session-b"] {
            save_test_session(sessions_dir.path(), session_id);
        }
        sessions_dir
    }

    fn save_test_session(sessions_dir: &Path, session_id: &str) {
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

    struct ProposalAddContext {
        _cache_home: TempDir,
        cache_home_path: String,
        sessions_dir: PathBuf,
    }

    #[fixture]
    fn proposal_add_context() -> ProposalAddContext {
        let cache_home = tempfile::tempdir().expect("temporary cache home should be created");
        let cache_home_path = cache_home
            .path()
            .to_str()
            .expect("cache path should be valid UTF-8")
            .to_string();
        let sessions_dir = cache_home.path().join("armyknife/cc/sessions");
        ProposalAddContext {
            _cache_home: cache_home,
            cache_home_path,
            sessions_dir,
        }
    }

    const VALID_PROPOSAL_INPUT: &str =
        r#"{"title":"Pick a format","options":[{"label":"Format A"},{"label":"Format B"}]}"#;

    #[rstest]
    fn forwards_a_delegated_proposal_without_recording_a_card(sessions_dir: TempDir) {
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
            std::io::Cursor::new(
                r#"{"title":"Pick a format","summary":"Need a decision","options":[{"label":"Compact","description":"A small format","pros":["Fast"],"cons":["Less detail"],"recommended":true},{"label":"Readable"}]}"#,
            ),
            move || Ok(agent_config),
            |recipient, message| {
                sent = Some((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("delegated proposal should be forwarded");

        let expected_message = indoc! {r#"
            {
              "request": {
                "options": [
                  {
                    "cons": [
                      "Less detail"
                    ],
                    "description": "A small format",
                    "label": "Compact",
                    "pros": [
                      "Fast"
                    ],
                    "recommended": true
                  },
                  {
                    "cons": [],
                    "description": null,
                    "label": "Readable",
                    "pros": [],
                    "recommended": false
                  }
                ],
                "summary": "Need a decision",
                "title": "Pick a format"
              },
              "type": "proposal"
            }
        "#};
        assert_eq!(
            (
                actual,
                stored_proposal_bodies(sessions_dir.path(), "session-a"),
                sent
            ),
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
    #[case::template_unset(None, &["parent-session"], Some("paused"))]
    #[case::no_parent(Some("{session_id}: {request}"), &[], None)]
    #[case::parent_missing(Some("{session_id}: {request}"), &["missing-parent"], None)]
    #[case::parent_ended(Some("{session_id}: {request}"), &["parent-session"], Some("ended"))]
    fn records_a_proposal_when_forwarding_is_unavailable(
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
            std::io::Cursor::new(VALID_PROPOSAL_INPUT),
            move || Ok(agent_config),
            |recipient, message| {
                sent.push((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("proposal should be saved when forwarding is unavailable");

        assert_eq!(
            (
                actual,
                stored_proposal_bodies(sessions_dir.path(), "session-a"),
                sent,
            ),
            (
                crate::commands::agent::delegated_request_notification::RequestOutcome::Recorded(1),
                vec![
                    r#"{"title":"Pick a format","summary":null,"options":[{"label":"Format A","description":null,"pros":[],"cons":[],"recommended":false},{"label":"Format B","description":null,"pros":[],"cons":[],"recommended":false}]}"#.to_string()
                ],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn records_a_proposal_when_child_launch_is_allowed_even_with_a_parent(sessions_dir: TempDir) {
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
            std::io::Cursor::new(VALID_PROPOSAL_INPUT),
            move || Ok(agent_config),
            |recipient, message| {
                sent.push((recipient.to_string(), message.to_string()));
                Ok(())
            },
        )
        .expect("non-delegated proposal should be recorded");

        assert_eq!(
            (
                actual,
                stored_proposal_bodies(sessions_dir.path(), "session-a"),
                sent,
            ),
            (
                crate::commands::agent::delegated_request_notification::RequestOutcome::Recorded(1),
                vec![r#"{"title":"Pick a format","summary":null,"options":[{"label":"Format A","description":null,"pros":[],"cons":[],"recommended":false},{"label":"Format B","description":null,"pros":[],"cons":[],"recommended":false}]}"#.to_string()],
                Vec::new(),
            ),
        );
    }

    fn add_proposal_for_session(
        context: &ProposalAddContext,
        session_id: &str,
    ) -> anyhow::Result<()> {
        temp_env::with_vars(
            [
                ("XDG_CACHE_HOME", Some(context.cache_home_path.as_str())),
                ("ARMYKNIFE_SESSION_ID", None::<&str>),
                ("CLAUDE_CODE_SESSION_ID", Some(session_id)),
                ("CODEX_SESSION_ID", None::<&str>),
            ],
            || {
                let sessions_dir = store::sessions_dir()?;
                add_or_forward(
                    &sessions_dir,
                    session_id,
                    std::io::Cursor::new(VALID_PROPOSAL_INPUT),
                    || Ok(crate::shared::config::AgentConfig::default()),
                    |_, _| Ok(()),
                )?;
                Ok(())
            },
        )
    }

    fn stored_proposal_bodies(sessions_dir: &Path, session_id: &str) -> Vec<String> {
        crate::commands::agent::store::session_store_revision_from(sessions_dir)
            .expect("session store should initialize");
        let connection = rusqlite::Connection::open(sessions_dir.join("sessions.db"))
            .expect("session database should open");
        let mut statement = connection
            .prepare("SELECT body FROM agent_proposal WHERE session_id = ?1 ORDER BY seq")
            .expect("proposal query should prepare");
        statement
            .query_map([session_id], |row| row.get(0))
            .expect("proposals should query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("proposal bodies should load")
    }

    #[rstest]
    fn withdraws_a_pending_proposal_with_a_trimmed_comment(sessions_dir: TempDir) {
        let seq = store::add_agent_proposal_in(sessions_dir.path(), "session-a", "{}")
            .expect("proposal should save");
        withdraw_proposal(
            sessions_dir.path(),
            "session-a",
            seq,
            Some("  The decision changed.  "),
        )
        .expect("proposal should be withdrawn");

        let actual = store::agent_proposals_from(sessions_dir.path(), "session-a")
            .expect("proposal should load")
            .into_iter()
            .map(|proposal| (proposal.resolution, proposal.comment))
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![(
                Some(ProposalResolution::Withdrawn),
                Some("The decision changed.".to_string()),
            )],
        );
    }

    #[rstest]
    fn rejects_withdrawing_another_sessions_proposal(sessions_dir: TempDir) {
        let seq = store::add_agent_proposal_in(sessions_dir.path(), "session-b", "{}")
            .expect("other session proposal should save");
        let error = withdraw_proposal(sessions_dir.path(), "session-a", seq, None)
            .expect_err("another session proposal should not be addressable");

        assert_eq!(
            error.to_string(),
            "proposal is already resolved or does not exist"
        );
    }

    #[rstest]
    fn rejects_withdrawing_an_answered_or_withdrawn_proposal(sessions_dir: TempDir) {
        let answered = store::add_agent_proposal_in(sessions_dir.path(), "session-a", "{}")
            .expect("proposal should save");
        store::write_agent_proposal_answer_at_from(
            sessions_dir.path(),
            "session-a",
            answered,
            "{}",
            chrono::Utc::now(),
        )
        .expect("answer should save");
        let withdrawn = store::add_agent_proposal_in(sessions_dir.path(), "session-a", "{}")
            .expect("proposal should save");
        withdraw_proposal(sessions_dir.path(), "session-a", withdrawn, None)
            .expect("proposal should be withdrawn");

        let results = [answered, withdrawn].map(|seq| {
            withdraw_proposal(sessions_dir.path(), "session-a", seq, None)
                .err()
                .map(|error| error.to_string())
        });
        assert_eq!(
            results,
            [
                Some("proposal is already resolved or does not exist".to_string()),
                Some("proposal is already resolved or does not exist".to_string()),
            ],
        );
    }

    #[rstest]
    fn replaces_a_pending_proposal_without_changing_its_identity_or_position(
        sessions_dir: TempDir,
    ) {
        let seq = store::add_agent_proposal_in(sessions_dir.path(), "session-a", "original")
            .expect("proposal should save");
        let before = store::agent_proposals_from(sessions_dir.path(), "session-a")
            .expect("proposal should load");
        let before_revision =
            store::session_store_revision_from(sessions_dir.path()).expect("revision should load");
        edit_proposal(
            sessions_dir.path(),
            "session-a",
            seq,
            std::io::Cursor::new(
                r#"{"title":"Choose a format","summary":"Updated context","options":[{"label":"Compact","pros":["Small"],"recommended":true},{"label":"Readable","cons":["Longer"]}]}"#,
            ),
        )
        .expect("pending proposal should be editable");
        let after = store::agent_proposals_from(sessions_dir.path(), "session-a")
            .expect("updated proposal should load");
        let after_revision =
            store::session_store_revision_from(sessions_dir.path()).expect("revision should load");

        assert_eq!(
            (
                before[0].seq,
                before[0].created_at,
                after
                    .into_iter()
                    .map(|proposal| (
                        proposal.seq,
                        proposal.body,
                        proposal.created_at,
                        proposal.answer,
                        proposal.resolved_at,
                        proposal.resolution,
                        proposal.comment,
                    ))
                    .collect::<Vec<_>>(),
                after_revision,
            ),
            (
                seq,
                before[0].created_at,
                vec![(
                    seq,
                    r#"{"title":"Choose a format","summary":"Updated context","options":[{"label":"Compact","description":null,"pros":["Small"],"cons":[],"recommended":true},{"label":"Readable","description":null,"pros":[],"cons":["Longer"],"recommended":false}]}"#.to_string(),
                    before[0].created_at,
                    None,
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
    #[case::answered("answered")]
    #[case::withdrawn("withdrawn")]
    fn refuses_to_edit_a_proposal_that_is_not_pending(sessions_dir: TempDir, #[case] target: &str) {
        let seq = if target == "another_session" {
            store::add_agent_proposal_in(sessions_dir.path(), "session-b", "original")
                .expect("other session proposal should save")
        } else if target == "missing" {
            1
        } else {
            let seq = store::add_agent_proposal_in(sessions_dir.path(), "session-a", "original")
                .expect("proposal should save");
            match target {
                "answered" => {
                    store::write_agent_proposal_answer_at_from(
                        sessions_dir.path(),
                        "session-a",
                        seq,
                        "answer",
                        chrono::Utc::now(),
                    )
                    .expect("answer should save");
                }
                "withdrawn" => {
                    store::resolve_agent_proposal_from(sessions_dir.path(), "session-a", seq, None)
                        .expect("proposal should be withdrawn");
                }
                _ => unreachable!(),
            }
            seq
        };
        let before = store::agent_proposals_from(sessions_dir.path(), "session-a")
            .expect("proposals should load");
        let before_revision =
            store::session_store_revision_from(sessions_dir.path()).expect("revision should load");
        let error = edit_proposal(
            sessions_dir.path(),
            "session-a",
            seq,
            std::io::Cursor::new(
                r#"{"title":"Replacement","options":[{"label":"A"},{"label":"B"}]}"#,
            ),
        )
        .err()
        .map(|error| error.to_string());
        let after = store::agent_proposals_from(sessions_dir.path(), "session-a")
            .expect("proposals should load");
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
                Some("proposal is already resolved or does not exist".to_string()),
                before.clone(),
                before,
                before_revision,
                before_revision,
            ),
        );
    }

    #[rstest]
    fn rejects_answering_a_withdrawn_proposal(sessions_dir: TempDir) {
        let seq = store::add_agent_proposal_in(sessions_dir.path(), "session-a", "{}")
            .expect("proposal should save");
        withdraw_proposal(sessions_dir.path(), "session-a", seq, None)
            .expect("proposal should be withdrawn");

        let answer_after_withdrawal = store::write_agent_proposal_answer_at_from(
            sessions_dir.path(),
            "session-a",
            seq,
            "{}",
            chrono::Utc::now(),
        )
        .expect("withdrawn proposal answer should be rejected");
        assert!(!answer_after_withdrawal);
    }

    #[rstest]
    #[case::number("3")]
    #[case::reference("proposal-3")]
    fn parses_the_withdraw_command_and_optional_comment(#[case] seq: &str) {
        let cli = ProposalCli::try_parse_from([
            "proposal",
            "withdraw",
            seq,
            "--comment",
            "No longer needed.",
        ])
        .expect("withdraw arguments should parse");
        let actual = match cli.command {
            ProposalCommands::Withdraw(args) => (args.seq, args.comment),
            ProposalCommands::Add(_) | ProposalCommands::Edit(_) | ProposalCommands::Get(_) => {
                (0, None)
            }
        };
        assert_eq!(actual, (3, Some("No longer needed.".to_string())));
    }

    #[rstest]
    #[case::number("3")]
    #[case::reference("proposal-3")]
    fn parses_the_edit_command_sequence(#[case] seq: &str) {
        let cli = ProposalCli::try_parse_from(["proposal", "edit", seq])
            .expect("edit arguments should parse");
        let actual = match cli.command {
            ProposalCommands::Edit(args) => args.seq,
            ProposalCommands::Add(_) | ProposalCommands::Get(_) | ProposalCommands::Withdraw(_) => {
                0
            }
        };

        assert_eq!(actual, 3);
    }

    #[rstest]
    #[case::number("4")]
    #[case::reference("proposal-4")]
    fn parses_the_get_command_session_and_sequence(#[case] seq: &str) {
        let cli = ProposalCli::try_parse_from(["proposal", "get", "session-b", seq])
            .expect("get arguments should parse");
        let actual = match cli.command {
            ProposalCommands::Get(args) => (args.session_id, args.seq),
            ProposalCommands::Add(_)
            | ProposalCommands::Edit(_)
            | ProposalCommands::Withdraw(_) => (String::new(), 0),
        };

        assert_eq!(actual, ("session-b".to_string(), 4));
    }

    #[rstest]
    #[case::another_kind("todo-3")]
    #[case::not_a_number("proposal-three")]
    #[case::negative_number("proposal--3")]
    fn rejects_a_sequence_that_does_not_name_a_proposal(#[case] seq: &str) {
        let error = ProposalCli::try_parse_from(["proposal", "edit", seq])
            .err()
            .map(|error| error.kind());

        assert_eq!(error, Some(ErrorKind::ValueValidation));
    }

    #[rstest]
    fn writes_the_selected_proposal_as_json(proposal_add_context: ProposalAddContext) {
        save_test_session(&proposal_add_context.sessions_dir, "session-b");
        let seq = store::add_agent_proposal_in(
            &proposal_add_context.sessions_dir,
            "session-b",
            r#"{"title":"Choose a format","summary":"Compare readability","options":[{"label":"Compact","recommended":true},{"label":"Verbose"}]}"#,
        )
        .expect("proposal should save");
        store::write_agent_proposal_answer_at_from(
            &proposal_add_context.sessions_dir,
            "session-b",
            seq,
            r#"{"choice":0,"comment":"Use the concise format."}"#,
            chrono::DateTime::parse_from_rfc3339("2026-02-03T04:05:06Z")
                .expect("timestamp should parse")
                .with_timezone(&chrono::Utc),
        )
        .expect("proposal should be answered");

        let cli = ProposalCli::try_parse_from(["proposal", "get", "session-b", "1"])
            .expect("get arguments should parse");
        let mut output = Vec::new();
        temp_env::with_vars(
            [(
                "XDG_CACHE_HOME",
                Some(proposal_add_context.cache_home_path.as_str()),
            )],
            || run(&cli.command, &mut output),
        )
        .expect("get command should succeed");
        let mut actual: Value = serde_json::from_slice(&output).expect("output should be JSON");
        actual["created_at"] = serde_json::json!("created-at");

        assert_eq!(
            actual,
            serde_json::json!({
                "session_id": "session-b",
                "seq": 1,
                "body": {
                    "title": "Choose a format",
                    "summary": "Compare readability",
                    "options": [
                        {
                            "label": "Compact",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": true
                        },
                        {
                            "label": "Verbose",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": false
                        }
                    ]
                },
                "answer": {"choice": 0, "comment": "Use the concise format."},
                "created_at": "created-at",
                "resolved_at": "2026-02-03T04:05:06Z",
                "resolution": "answered",
                "withdrawal_reason": null
            }),
        );
    }

    #[rstest]
    fn gets_a_withdrawal_reason(sessions_dir: TempDir) {
        let seq = store::add_agent_proposal_in(
            sessions_dir.path(),
            "session-b",
            r#"{"title":"Choose a format","summary":null,"options":[{"label":"Compact"},{"label":"Verbose"}]}"#,
        )
        .expect("proposal should save");
        store::resolve_agent_proposal_from_with_reason(
            sessions_dir.path(),
            "session-b",
            seq,
            None,
            store::WithdrawalReason::Manual,
        )
        .expect("proposal should be withdrawn");

        let mut actual = serde_json::to_value(
            get_proposal(sessions_dir.path(), "session-b", seq).expect("proposal should load"),
        )
        .expect("proposal should serialize");
        actual["created_at"] = serde_json::json!("created-at");
        actual["resolved_at"] = serde_json::json!("resolved-at");

        assert_eq!(
            actual,
            serde_json::json!({
                "session_id": "session-b",
                "seq": 1,
                "body": {
                    "title": "Choose a format",
                    "summary": null,
                    "options": [
                        {
                            "label": "Compact",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": false
                        },
                        {
                            "label": "Verbose",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": false
                        }
                    ]
                },
                "answer": null,
                "created_at": "created-at",
                "resolved_at": "resolved-at",
                "resolution": "withdrawn",
                "withdrawal_reason": "manual"
            }),
        );
    }

    #[rstest]
    fn gets_an_unresolved_proposal(sessions_dir: TempDir) {
        let seq = store::add_agent_proposal_in(
            sessions_dir.path(),
            "session-b",
            r#"{"title":"Choose a format","summary":null,"options":[{"label":"Compact"},{"label":"Verbose"}]}"#,
        )
        .expect("proposal should save");

        let mut actual = serde_json::to_value(
            get_proposal(sessions_dir.path(), "session-b", seq).expect("proposal should load"),
        )
        .expect("proposal should serialize");
        actual["created_at"] = serde_json::json!("created-at");

        assert_eq!(
            actual,
            serde_json::json!({
                "session_id": "session-b",
                "seq": 1,
                "body": {
                    "title": "Choose a format",
                    "summary": null,
                    "options": [
                        {
                            "label": "Compact",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": false
                        },
                        {
                            "label": "Verbose",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": false
                        }
                    ]
                },
                "answer": null,
                "created_at": "created-at",
                "resolved_at": null,
                "resolution": null,
                "withdrawal_reason": null
            }),
        );
    }

    #[rstest]
    fn reads_legacy_proposals_without_migrating_the_database(
        proposal_add_context: ProposalAddContext,
    ) {
        std::fs::create_dir_all(&proposal_add_context.sessions_dir)
            .expect("sessions directory should be created");
        let database_path = proposal_add_context.sessions_dir.join("sessions.db");
        let connection =
            rusqlite::Connection::open(&database_path).expect("legacy database should be created");
        connection
            .execute_batch(
                "CREATE TABLE agent_proposal (
                    session_id TEXT NOT NULL,
                    seq INTEGER NOT NULL,
                    body TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    answer TEXT,
                    resolved_at TEXT,
                    PRIMARY KEY (session_id, seq)
                );",
            )
            .expect("legacy table should be created");
        connection
            .execute(
                "INSERT INTO agent_proposal (session_id, seq, body, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    "session-b",
                    1,
                    r#"{"title":"Choose a format","options":[{"label":"Compact"},{"label":"Verbose"}]}"#,
                    "2026-02-03T04:05:06Z"
                ],
            )
            .expect("legacy proposal should be inserted");
        drop(connection);

        let cli = ProposalCli::try_parse_from(["proposal", "get", "session-b", "1"])
            .expect("get arguments should parse");
        let mut output = Vec::new();
        temp_env::with_vars(
            [(
                "XDG_CACHE_HOME",
                Some(proposal_add_context.cache_home_path.as_str()),
            )],
            || run(&cli.command, &mut output),
        )
        .expect("get should support the legacy schema");
        let actual: Value = serde_json::from_slice(&output).expect("output should be JSON");

        let connection =
            rusqlite::Connection::open(&database_path).expect("legacy database should reopen");
        let mut statement = connection
            .prepare("PRAGMA table_info(agent_proposal)")
            .expect("legacy schema should be readable");
        let columns = statement
            .query_map([], |row| row.get::<_, String>(1))
            .expect("legacy columns should query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("legacy columns should load");

        assert_eq!(
            (actual, columns),
            (
                serde_json::json!({
                    "session_id": "session-b",
                    "seq": 1,
                    "body": {
                        "title": "Choose a format",
                        "summary": null,
                        "options": [
                            {"label": "Compact", "description": null, "pros": [], "cons": [], "recommended": false},
                            {"label": "Verbose", "description": null, "pros": [], "cons": [], "recommended": false}
                        ]
                    },
                    "answer": null,
                    "created_at": "2026-02-03T04:05:06Z",
                    "resolved_at": null,
                    "resolution": null,
                    "withdrawal_reason": null
                }),
                vec![
                    "session_id".to_string(),
                    "seq".to_string(),
                    "body".to_string(),
                    "created_at".to_string(),
                    "answer".to_string(),
                    "resolved_at".to_string(),
                ],
            ),
        );
    }

    #[rstest]
    fn reports_when_a_proposal_does_not_exist(proposal_add_context: ProposalAddContext) {
        let cli = ProposalCli::try_parse_from(["proposal", "get", "session-b", "999"])
            .expect("get arguments should parse");
        let mut output = Vec::new();
        let actual = temp_env::with_vars(
            [(
                "XDG_CACHE_HOME",
                Some(proposal_add_context.cache_home_path.as_str()),
            )],
            || run(&cli.command, &mut output),
        )
        .expect_err("missing proposal should return an error");

        assert_eq!(actual.to_string(), "proposal not found: session-b:999");
    }

    #[rstest]
    fn records_a_validated_proposal_with_normalized_optional_fields(sessions_dir: TempDir) {
        let input = r#"{"title":"Pick a format","options":[{"label":"Format A","recommended":true},{"label":"Format B"}]}"#;

        let actual = add_or_forward(
            sessions_dir.path(),
            "session-a",
            std::io::Cursor::new(input),
            || Ok(crate::shared::config::AgentConfig::default()),
            |_, _| Ok(()),
        )
        .expect("valid proposal should save");
        let bodies = stored_proposal_bodies(sessions_dir.path(), "session-a")
            .iter()
            .map(|body| serde_json::from_str::<Value>(body))
            .collect::<serde_json::Result<Vec<_>>>()
            .expect("stored proposals should remain JSON");

        assert_eq!(
            (actual, bodies),
            (
                crate::commands::agent::delegated_request_notification::RequestOutcome::Recorded(1),
                vec![serde_json::json!({
                    "title": "Pick a format",
                    "summary": null,
                    "options": [
                        {
                            "label": "Format A",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": true,
                        },
                        {
                            "label": "Format B",
                            "description": null,
                            "pros": [],
                            "cons": [],
                            "recommended": false,
                        },
                    ],
                })],
            ),
        );
    }

    #[rstest]
    #[case::missing_title(
        r#"{"options":[{"label":"A"},{"label":"B"}]}"#,
        "parsing proposal JSON: missing field `title` at line 1 column 41"
    )]
    #[case::empty_title(
        r#"{"title":" ","options":[{"label":"A"},{"label":"B"}]}"#,
        "proposal title must not be empty"
    )]
    #[case::one_option(
        r#"{"title":"Title","options":[{"label":"A"}]}"#,
        "proposal must contain between 2 and 9 options"
    )]
    #[case::ten_options(
        r#"{"title":"Title","options":[{"label":"A"},{"label":"B"},{"label":"C"},{"label":"D"},{"label":"E"},{"label":"F"},{"label":"G"},{"label":"H"},{"label":"I"},{"label":"J"}]}"#,
        "proposal must contain between 2 and 9 options"
    )]
    #[case::empty_label(
        r#"{"title":"Title","options":[{"label":" "},{"label":"B"}]}"#,
        "proposal option labels must not be empty"
    )]
    #[case::multiple_recommendations(r#"{"title":"Title","options":[{"label":"A","recommended":true},{"label":"B","recommended":true}]}"#, "proposal may have at most one recommended option")]
    #[case::unknown_field(
        r#"{"title":"Title","options":[{"label":"A"},{"label":"B"}],"extra":true}"#,
        "parsing proposal JSON: unknown field `extra`, expected one of `title`, `summary`, `options` at line 1 column 64"
    )]
    fn rejects_invalid_proposals_without_saving(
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
        let proposals = stored_proposal_bodies(sessions_dir.path(), "session-a");
        let error = result.err().map(|error| format!("{error:#}"));

        assert_eq!(
            (error, proposals, sent),
            (Some(expected_error.to_string()), Vec::new(), Vec::new())
        );
    }

    #[rstest]
    fn add_records_a_proposal_for_the_claude_code_session_id(
        proposal_add_context: ProposalAddContext,
    ) {
        save_test_session(&proposal_add_context.sessions_dir, "claude-session");
        add_proposal_for_session(&proposal_add_context, "claude-session")
            .expect("proposal should be saved for the Claude Code session");

        let actual = stored_proposal_bodies(&proposal_add_context.sessions_dir, "claude-session");
        assert_eq!(
            actual,
            vec![r#"{"title":"Pick a format","summary":null,"options":[{"label":"Format A","description":null,"pros":[],"cons":[],"recommended":false},{"label":"Format B","description":null,"pros":[],"cons":[],"recommended":false}]}"#.to_string()],
        );
    }

    #[rstest]
    fn add_rejects_an_untracked_claude_code_session_id(proposal_add_context: ProposalAddContext) {
        let result = add_proposal_for_session(&proposal_add_context, "untracked-session")
            .map_err(|error| error.to_string());
        let proposals =
            stored_proposal_bodies(&proposal_add_context.sessions_dir, "untracked-session");

        assert_eq!(
            (result, proposals),
            (
                Err("session not found: untracked-session".to_string()),
                Vec::new(),
            ),
        );
    }
}
