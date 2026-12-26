use std::path::Path;

use anyhow::{Result, ensure};
use chrono::Utc;
use clap::{Args, Subcommand};

use super::error::CcError;
use super::store;
use super::types::AgentStatus;
use super::wait::{LiveSource, StateSource};
use crate::shared::config::{self, AgentConfig, AgentStatusState};
use crate::shared::env_var::EnvVars;

mod targets;

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum StatusCommands {
    /// Set the calling session's reason for stopping; ignored in Codex subagent threads
    Set(SetArgs),
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct SetArgs {
    /// Why the agent stopped
    #[arg(value_name = "KIND")]
    pub kind: String,

    /// One-line description of what is needed
    pub note: String,

    /// Resume this session once the target settles: a pull request is merged, an issue
    /// closed or a tq task completed. Takes `owner/repo#123`, a GitHub pull request or
    /// issue URL, or `tq-123`; repeat to wait for all of several. For a pull request this
    /// session created or updated with `a ai pr-draft submit` or from one of its drafts in
    /// watch-web, the session is also resumed
    /// when changes are requested after this command
    #[arg(long, value_name = "TARGET")]
    pub until: Vec<String>,

    /// Like `--until`, but settled once the pull request is approved or merged; the
    /// session is also resumed when changes are requested after this command. Takes
    /// `owner/repo#123` or a pull request URL
    #[arg(long, value_name = "PR")]
    pub until_approved: Vec<String>,
}

pub async fn run(command: &StatusCommands) -> Result<()> {
    let agent_config = config::load_config()?.agent;
    match command {
        StatusCommands::Set(args) => {
            if let Some(notice) = set(args, &agent_config, &LiveSource).await? {
                println!("{notice}");
            }
            Ok(())
        }
    }
}

/// Saves the status, and returns what the calling agent should be told about it.
async fn set(
    args: &SetArgs,
    agent_config: &AgentConfig,
    source: &impl StateSource,
) -> Result<Option<String>> {
    ensure!(
        agent_config.statuses.contains_key(&args.kind),
        "unknown agent status kind `{}`; configured kinds: {}",
        args.kind,
        configured_kind_names(agent_config),
    );
    ensure_single_line(&args.note)?;

    let env_vars = EnvVars::load();
    // Codex shares the root session ID with subagent threads, so their statuses
    // must not overwrite the root record.
    if is_codex_subagent_thread(&env_vars) {
        return Ok(None);
    }

    let session_id = env_vars
        .own_session_id()
        .ok_or(CcError::SelfSessionUnknown)?;
    let sessions_dir = store::sessions_dir()?;

    let waiting = agent_config.status_state(&args.kind) == AgentStatusState::Waiting;
    let has_targets = !args.until.is_empty() || !args.until_approved.is_empty();
    // Taken before the lookup, so that changes requested during it still count.
    let set_at = Utc::now();
    let mut changes_notice = None;
    let wait = if has_targets {
        ensure!(
            waiting,
            "--until and --until-approved need a kind whose state is `waiting`, which `{}` is \
             not; configured waiting kinds: {}",
            args.kind,
            waiting_kind_names(agent_config),
        );
        let created_pr_urls = store::load_session_from(&sessions_dir, &session_id)?
            .map(|session| session.created_pr_urls)
            .unwrap_or_default();
        let (wait, notice) =
            targets::resolve(&args.until, &args.until_approved, &created_pr_urls, source).await?;
        changes_notice = notice;
        Some(wait)
    } else {
        None
    };

    let status = AgentStatus {
        kind: args.kind.clone(),
        note: args.note.clone(),
        set_at: Some(set_at),
        wait,
    };
    set_status_in(&sessions_dir, &session_id, status)?;

    Ok(if has_targets {
        let notices = [
            changes_notice,
            open_requests_notice(&sessions_dir, &session_id),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        (!notices.is_empty()).then(|| notices.join("\n"))
    } else if waiting {
        targets::targets_suggestion(&args.kind, &args.note)
    } else {
        None
    })
}

fn waiting_kind_names(agent_config: &AgentConfig) -> String {
    let mut kinds = agent_config
        .statuses
        .iter()
        .filter(|(_, status)| status.state == AgentStatusState::Waiting)
        .map(|(kind, _)| kind.as_str())
        .collect::<Vec<_>>();
    kinds.sort_unstable();
    if kinds.is_empty() {
        "(none)".to_string()
    } else {
        kinds.join(", ")
    }
}

/// Unanswered proposals and open todos keep a waiting session in front of the user.
fn open_requests_notice(sessions_dir: &Path, session_id: &str) -> Option<String> {
    let read_store = store::WatchWebReadStore::open(sessions_dir);
    let ids = [session_id.to_string()];
    let open = read_store
        .unanswered_agent_proposals(&ids)
        .and_then(|proposals| {
            let todos = read_store.incomplete_agent_todos(&ids)?;
            Ok(proposals
                .iter()
                .map(|(_, seq, _, _)| format!("proposal {seq}"))
                .chain(
                    todos
                        .iter()
                        .filter(|todo| !todo.folded)
                        .map(|todo| format!("todo {}", todo.seq)),
                )
                .collect::<Vec<_>>())
        });
    // The status is saved by now, so a failure here must not fail the command.
    let open = open
        .inspect_err(|error| {
            tracing::warn!(
                event = "agent.status.open_requests_read_failed",
                error = %format!("{error:#}"),
            );
        })
        .ok()?;
    (!open.is_empty()).then(|| {
        format!(
            "This session stays in the user's needs-attention list while these remain open: {}. \
             Withdraw any that were raised only for this wait (`a agent proposal withdraw <seq>` \
             / `a agent todo withdraw <seq>`).",
            open.join(", "),
        )
    })
}

fn is_codex_subagent_thread(env_vars: &EnvVars) -> bool {
    matches!(
        (
            env_vars.codex_session_id.as_deref(),
            env_vars.codex_thread_id.as_deref(),
        ),
        (Some(session_id), Some(thread_id)) if session_id != thread_id
    )
}

fn configured_kind_names(agent_config: &AgentConfig) -> String {
    let mut kinds = agent_config
        .statuses
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    kinds.sort_unstable();
    if kinds.is_empty() {
        "(none)".to_string()
    } else {
        kinds.join(", ")
    }
}

fn set_status_in(
    sessions_dir: &std::path::Path,
    session_id: &str,
    status: AgentStatus,
) -> Result<()> {
    let lock = store::lock_session_for_update(sessions_dir, session_id)?;
    let mut session = lock
        .load()?
        .ok_or_else(|| CcError::OwnSessionNotFound(session_id.to_string()))?;
    session.agent_status = Some(status);
    session.agent_status_clear_pending = false;
    lock.save(&session)
}

fn ensure_single_line(note: &str) -> Result<()> {
    ensure!(
        !note.contains('\n') && !note.contains('\r'),
        "status note must be a single line"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{AgentWait, Engine, Session, SessionStatus, WaitTarget};
    use crate::commands::agent::wait::testing::{
        FakeSource, changes_requested_pull_request, merge_target, observed, pull_request, query,
    };
    use crate::commands::agent::wait::{Lookup, Progress};
    use crate::infra::github::IssueOrPrState;
    use crate::shared::config::AgentStatusConfig;
    use chrono::Utc;
    use clap::Parser;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use std::collections::{BTreeSet, HashMap};
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[derive(Parser)]
    struct TestCli {
        #[command(subcommand)]
        command: super::super::AgentCommands,
    }

    fn session(session_id: &str, engine: Engine) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: session_id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp/test"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Running,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[fixture]
    fn configured_status_home() -> TempDir {
        let home = TempDir::new().expect("config home should be created");
        let config_dir = home.path().join("armyknife");
        std::fs::create_dir_all(&config_dir).expect("config directory should be created");
        std::fs::write(
            config_dir.join("statuses.yaml"),
            indoc! {"
                agent:
                  statuses:
                    needs_attention: { state: user }
                    wait: { state: waiting }
            "},
        )
        .expect("config should be written");
        home
    }

    #[rstest]
    #[case::kind_and_note(&[], &[], &[])]
    #[case::targets(
        &["--until", "owner/repo#1", "--until-approved", "owner/repo#2", "--until", "tq-3"],
        &["owner/repo#1", "tq-3"],
        &["owner/repo#2"]
    )]
    fn set_command_parses_its_arguments(
        #[case] flags: &[&str],
        #[case] until: &[&str],
        #[case] until_approved: &[&str],
    ) {
        let args = [
            "a",
            "status",
            "set",
            "awaiting_build",
            "waiting for a build",
        ];
        let cli = TestCli::try_parse_from(args.iter().chain(flags))
            .expect("status set arguments should parse");
        let strings = |values: &[&str]| values.iter().map(ToString::to_string).collect();

        assert!(
            cli.command
                == super::super::AgentCommands::More(super::super::MoreCommands::Status(
                    StatusCommands::Set(SetArgs {
                        kind: "awaiting_build".to_string(),
                        note: "waiting for a build".to_string(),
                        until: strings(until),
                        until_approved: strings(until_approved),
                    }),
                ))
        );
    }

    fn set_args(kind: &str, note: &str, until: &[&str]) -> SetArgs {
        SetArgs {
            kind: kind.to_string(),
            note: note.to_string(),
            until: until.iter().map(ToString::to_string).collect(),
            until_approved: Vec::new(),
        }
    }

    fn waiting_config() -> AgentConfig {
        let mut config = AgentConfig::default();
        for (kind, state) in [
            ("needs_attention", AgentStatusState::User),
            ("wait", AgentStatusState::Waiting),
        ] {
            config
                .statuses
                .insert(kind.to_string(), AgentStatusConfig { state });
        }
        config
    }

    /// `#1` is an open pull request, `#2` a merged one and `#3` one with changes
    /// requested.
    fn source() -> FakeSource {
        FakeSource(Lookup {
            github: HashMap::from([
                (query(1), pull_request(IssueOrPrState::Open)),
                (query(2), pull_request(IssueOrPrState::Merged)),
                (
                    query(3),
                    changes_requested_pull_request(chrono::DateTime::UNIX_EPOCH),
                ),
            ]),
            ..Lookup::default()
        })
    }

    /// Runs `set` as the session `calling-session`, and returns its result with
    /// the status left on the session.
    async fn set_in(
        cache_home: &TempDir,
        args: &SetArgs,
    ) -> (Result<Option<String>, String>, Option<AgentStatus>) {
        let cache = cache_home
            .path()
            .to_str()
            .expect("temp dir path should be valid UTF-8");
        let result = temp_env::async_with_vars(
            [
                ("XDG_CACHE_HOME", Some(cache)),
                ("ARMYKNIFE_SESSION_ID", Some("calling-session")),
                ("CODEX_SESSION_ID", None),
                ("CODEX_THREAD_ID", None),
            ],
            async {
                set(args, &waiting_config(), &source())
                    .await
                    .map_err(|error| error.to_string())
            },
        )
        .await;
        let status = store::load_session_from(&sessions_dir_in(cache_home), "calling-session")
            .expect("session should load")
            .expect("session should exist")
            .agent_status
            .map(|status| AgentStatus {
                set_at: None,
                ..status
            });
        (result, status)
    }

    fn sessions_dir_in(cache_home: &TempDir) -> PathBuf {
        cache_home.path().join("armyknife/cc/sessions")
    }

    #[fixture]
    fn calling_session_home() -> TempDir {
        let home = TempDir::new().expect("temp dir creation should succeed");
        store::save_session_to(
            &sessions_dir_in(&home),
            &session("calling-session", Engine::Claude),
        )
        .expect("session should save");
        home
    }

    fn saved(kind: &str, note: &str, targets: &[u64]) -> Option<AgentStatus> {
        Some(AgentStatus {
            kind: kind.to_string(),
            note: note.to_string(),
            set_at: None,
            wait: (!targets.is_empty()).then(|| AgentWait {
                targets: targets.iter().copied().map(merge_target).collect(),
                observed: targets
                    .iter()
                    .map(|_| observed(Progress::Pending))
                    .collect(),
                notified: false,
            }),
        })
    }

    #[rstest]
    #[case::targets(
        "wait",
        "waiting for example-org/sample#1",
        &["example-org/sample#1"],
        Ok(None),
        saved("wait", "waiting for example-org/sample#1", &[1])
    )]
    #[case::note_with_references(
        "wait",
        "waiting for example-org/sample#1, tq-2 and Sam's reply on example-org/sample#1",
        &[],
        Ok(Some(
            "If you have work left once these settle, register them so that this session is resumed by itself (use --until-approved <PR> to resume on approval):\n  a agent status set 'wait' 'waiting for example-org/sample#1, tq-2 and Sam'\\''s reply on example-org/sample#1' --until example-org/sample#1 --until tq-2"
        )),
        saved(
            "wait",
            "waiting for example-org/sample#1, tq-2 and Sam's reply on example-org/sample#1",
            &[]
        )
    )]
    #[case::note_without_references(
        "wait",
        "waiting for CI",
        &[],
        Ok(None),
        saved("wait", "waiting for CI", &[])
    )]
    #[case::references_in_a_user_turn(
        "needs_attention",
        "check example-org/sample#1",
        &[],
        Ok(None),
        saved("needs_attention", "check example-org/sample#1", &[])
    )]
    #[case::targets_on_a_kind_that_does_not_wait(
        "needs_attention",
        "check",
        &["example-org/sample#1"],
        Err("--until and --until-approved need a kind whose state is `waiting`, which `needs_attention` is not; configured waiting kinds: wait"),
        None
    )]
    #[case::nothing_left_to_wait_for(
        "wait",
        "waiting",
        &["example-org/sample#2"],
        Err("nothing to wait for: example-org/sample#2 is merged; continue your work instead of waiting"),
        None
    )]
    #[tokio::test]
    async fn saves_what_the_session_waits_for(
        calling_session_home: TempDir,
        #[case] kind: &str,
        #[case] note: &str,
        #[case] until: &[&str],
        #[case] expected_result: Result<Option<&str>, &str>,
        #[case] expected_status: Option<AgentStatus>,
    ) {
        let actual = set_in(&calling_session_home, &set_args(kind, note, until)).await;

        let expected_result = expected_result
            .map(|notice| notice.map(str::to_string))
            .map_err(str::to_string);
        assert_eq!(actual, (expected_result, expected_status));
    }

    #[rstest]
    #[tokio::test]
    async fn tells_the_session_which_open_requests_keep_it_listed(calling_session_home: TempDir) {
        let sessions_dir = sessions_dir_in(&calling_session_home);
        let proposal =
            store::add_agent_proposal_in(&sessions_dir, "calling-session", "synthetic proposal")
                .expect("proposal should save");
        let todo = store::add_agent_todo_in(
            &sessions_dir,
            "calling-session",
            "synthetic task",
            None,
            false,
        )
        .expect("todo should save");
        store::add_agent_todo_in(&sessions_dir, "calling-session", "folded task", None, true)
            .expect("todo should save");
        let note = "waiting for a review";

        let actual = set_in(
            &calling_session_home,
            &set_args("wait", note, &["example-org/sample#1"]),
        )
        .await;

        assert_eq!(
            actual,
            (
                Ok(Some(format!(
                    "This session stays in the user's needs-attention list while these remain open: proposal {proposal}, todo {todo}. Withdraw any that were raised only for this wait (`a agent proposal withdraw <seq>` / `a agent todo withdraw <seq>`)."
                ))),
                saved("wait", note, &[1]),
            ),
        );
    }

    #[rstest]
    #[case::own_pull_request(
        &["https://github.com/example-org/sample/pull/3"],
        Some(
            "Changes are already requested on example-org/sample#3. This wait does not end for changes requested before it was registered, so if they are not addressed yet, address them now instead of waiting."
        )
    )]
    #[case::anothers_pull_request(&[], None)]
    #[tokio::test]
    async fn tells_the_author_about_changes_standing_on_a_merge_wait(
        calling_session_home: TempDir,
        #[case] created: &[&str],
        #[case] notice: Option<&str>,
    ) {
        let mut calling_session = session("calling-session", Engine::Claude);
        calling_session.created_pr_urls = created.iter().map(ToString::to_string).collect();
        store::save_session_to(&sessions_dir_in(&calling_session_home), &calling_session)
            .expect("session should save");
        let note = "waiting for a merge";

        let actual = set_in(
            &calling_session_home,
            &set_args("wait", note, &["example-org/sample#3"]),
        )
        .await;

        assert_eq!(
            actual,
            (Ok(notice.map(str::to_string)), saved("wait", note, &[3])),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn tells_the_session_about_changes_already_requested(calling_session_home: TempDir) {
        let todo = store::add_agent_todo_in(
            &sessions_dir_in(&calling_session_home),
            "calling-session",
            "synthetic task",
            None,
            false,
        )
        .expect("todo should save");
        let note = "waiting for a review";
        let args = SetArgs {
            until_approved: vec!["example-org/sample#3".to_string()],
            ..set_args("wait", note, &[])
        };

        let actual = set_in(&calling_session_home, &args).await;

        let status = saved("wait", note, &[]).map(|status| AgentStatus {
            wait: Some(AgentWait {
                targets: vec![WaitTarget::PullRequestApproval {
                    owner: "example-org".to_string(),
                    repo: "sample".to_string(),
                    number: 3,
                }],
                observed: vec![observed(Progress::Pending)],
                notified: false,
            }),
            ..status
        });
        assert_eq!(
            actual,
            (
                Ok(Some(format!(
                    "Changes are already requested on example-org/sample#3. This wait does not end for changes requested before it was registered, so if they are not addressed yet, address them now instead of waiting.\nThis session stays in the user's needs-attention list while these remain open: todo {todo}. Withdraw any that were raised only for this wait (`a agent proposal withdraw <seq>` / `a agent todo withdraw <seq>`)."
                ))),
                status,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn set_rejects_kinds_missing_from_configuration(configured_status_home: TempDir) {
        let config_home = configured_status_home
            .path()
            .to_str()
            .expect("config home path should be valid UTF-8");
        let error = temp_env::async_with_vars([("XDG_CONFIG_HOME", Some(config_home))], async {
            run(&StatusCommands::Set(set_args(
                "old_name",
                "review the proposal",
                &[],
            )))
            .await
        })
        .await
        .expect_err("unconfigured status names should be rejected");
        assert_eq!(
            error.to_string(),
            "unknown agent status kind `old_name`; configured kinds: needs_attention, wait",
        );
    }

    #[rstest]
    #[case::single_line("waiting for CI", true)]
    #[case::empty("", true)]
    #[case::line_feed(indoc! {"
        first
        second
    "}, false)]
    #[case::carriage_return("first\rsecond", false)]
    fn status_note_is_one_line(#[case] note: &str, #[case] expected: bool) {
        assert_eq!(ensure_single_line(note).is_ok(), expected);
    }

    #[rstest]
    #[case::codex_root_without_thread(Engine::Codex, None, None, Some("codex-session"), None)]
    #[case::codex_root_with_matching_thread_id(
        Engine::Codex,
        None,
        None,
        Some("codex-session"),
        Some("codex-session")
    )]
    #[case::empty_thread_id(Engine::Codex, None, None, Some("codex-session"), Some(""))]
    #[case::claude_hook_session(Engine::Claude, Some("codex-session"), None, None, None)]
    #[case::claude_code_session_id(Engine::Claude, None, Some("codex-session"), None, None)]
    #[case::thread_id_without_session_id(
        Engine::Claude,
        Some("codex-session"),
        None,
        None,
        Some("codex-subagent-thread")
    )]
    #[tokio::test]
    async fn set_status_persists_to_the_calling_session(
        configured_status_home: TempDir,
        #[case] engine: Engine,
        #[case] armyknife_session_id: Option<&str>,
        #[case] claude_code_session_id: Option<&str>,
        #[case] codex_session_id: Option<&str>,
        #[case] codex_thread_id: Option<&str>,
    ) {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let xdg_cache_home = temp_dir
            .path()
            .to_str()
            .expect("temp dir path should be valid UTF-8");
        let sessions_dir = temp_dir.path().join("armyknife/cc/sessions");
        let mut calling_session = session("codex-session", engine);
        calling_session.agent_status_clear_pending = true;
        let other_session = session("other-session", Engine::Claude);
        store::save_session_to(&sessions_dir, &calling_session).expect("session should save");
        store::save_session_to(&sessions_dir, &other_session).expect("session should save");
        let started_at = Utc::now();
        let expected = AgentStatus {
            kind: "needs_attention".to_string(),
            note: "choose a schedule".to_string(),
            set_at: None,
            wait: None,
        };
        let xdg_config_home = configured_status_home
            .path()
            .to_str()
            .expect("config home path should be valid UTF-8");

        temp_env::async_with_vars(
            [
                ("XDG_CACHE_HOME", Some(xdg_cache_home)),
                ("XDG_CONFIG_HOME", Some(xdg_config_home)),
                ("ARMYKNIFE_SESSION_ID", armyknife_session_id),
                ("CLAUDE_CODE_SESSION_ID", claude_code_session_id),
                ("CODEX_SESSION_ID", codex_session_id),
                ("CODEX_THREAD_ID", codex_thread_id),
            ],
            async {
                run(&StatusCommands::Set(set_args(
                    &expected.kind,
                    &expected.note,
                    &[],
                )))
                .await
                .expect("status should save");
            },
        )
        .await;
        let finished_at = Utc::now();

        let calling_session = store::load_session_from(&sessions_dir, "codex-session")
            .expect("calling session should load")
            .expect("calling session should exist");
        let actual_status = calling_session.agent_status.map(|status| {
            let set_at_is_current = status
                .set_at
                .as_ref()
                .is_some_and(|set_at| (started_at..=finished_at).contains(set_at));
            (
                AgentStatus {
                    set_at: None,
                    ..status
                },
                set_at_is_current,
            )
        });
        let actual = (
            (actual_status, calling_session.agent_status_clear_pending),
            store::load_session_from(&sessions_dir, "other-session")
                .expect("other session should load")
                .expect("other session should exist")
                .agent_status,
        );

        assert_eq!(actual, ((Some((expected, true)), false), None));
    }

    #[rstest]
    #[case::valid_note("child status", &[], None)]
    #[case::targets("child status", &["example-org/sample#1"], None)]
    #[case::multiline_note(
        indoc! {"
            first line
            second line
        "},
        &[],
        Some("status note must be a single line"),
    )]
    #[tokio::test]
    async fn set_from_codex_subagent_leaves_the_shared_session_unchanged(
        configured_status_home: TempDir,
        #[case] note: &str,
        #[case] until: &[&str],
        #[case] expected_error: Option<&str>,
    ) {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let xdg_cache_home = temp_dir
            .path()
            .to_str()
            .expect("temp dir path should be valid UTF-8");
        let sessions_dir = temp_dir.path().join("armyknife/cc/sessions");
        let mut parent_session = session("codex-session", Engine::Codex);
        parent_session.agent_status = Some(AgentStatus {
            kind: "needs_attention".to_string(),
            note: "parent status".to_string(),
            set_at: None,
            wait: None,
        });
        parent_session.agent_status_clear_pending = true;
        store::save_session_to(&sessions_dir, &parent_session).expect("session should save");
        let before = store::serialize_session(
            &store::load_session_from(&sessions_dir, "codex-session")
                .expect("session should load")
                .expect("session should exist"),
        )
        .expect("session should serialize");
        let before_revision =
            store::session_store_revision_from(&sessions_dir).expect("store revision should load");
        let xdg_config_home = configured_status_home
            .path()
            .to_str()
            .expect("config home path should be valid UTF-8");

        let actual_result = temp_env::async_with_vars(
            [
                ("XDG_CACHE_HOME", Some(xdg_cache_home)),
                ("XDG_CONFIG_HOME", Some(xdg_config_home)),
                ("ARMYKNIFE_SESSION_ID", Some("codex-session")),
                ("CODEX_SESSION_ID", Some("codex-session")),
                ("CODEX_THREAD_ID", Some("codex-subagent-thread")),
            ],
            async {
                run(&StatusCommands::Set(set_args(
                    "needs_attention",
                    note,
                    until,
                )))
                .await
                .map_err(|error| error.to_string())
            },
        )
        .await;
        let expected_result: std::result::Result<(), String> =
            expected_error.map_or(Ok(()), |error| Err(error.to_string()));

        let after = store::serialize_session(
            &store::load_session_from(&sessions_dir, "codex-session")
                .expect("session should load")
                .expect("session should exist"),
        )
        .expect("session should serialize");
        let after_revision =
            store::session_store_revision_from(&sessions_dir).expect("store revision should load");

        assert_eq!(
            (actual_result, after, after_revision),
            (expected_result, before, before_revision),
        );
    }
}
