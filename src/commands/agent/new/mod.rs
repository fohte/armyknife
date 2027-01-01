use anyhow::{Context, Result, bail};
use clap::Args;
use std::path::{Path, PathBuf};

use crate::commands::agent::types::{ChildLaunchPermission, Engine, ReasoningEffort};
use crate::commands::agent::{ensure_repo_vibe_access, is_vibe_enabled};
use crate::infra::git::{GitRepo, get_repo_root, github_owner_and_repo, open_repo, open_repo_at};
use crate::shared::config::{Config, LayoutNode, PaneConfig, load_config};
use crate::shared::env_var::EnvVars;
use crate::shared::hooks;

mod child_launch_guard;
mod launch_inputs;
mod launch_options;
mod profile_type;
mod prompt;
mod session_context;
mod session_metadata;
mod session_mode;
mod session_start_hook;
mod tmux;
mod worktree;
mod worktree_creation;
mod worktree_prompt;
mod worktree_reuse;
mod worktree_reuse_guard;

use child_launch_guard::ensure_caller_may_launch_children;
use launch_inputs::build_env_vars;
use launch_options::resolve_launch_options;
use prompt::{ResolvedArgs, delete_prompt_cache, resolve_args, save_prompt_cache};
use session_context::resolve_prompt;
use session_mode::{caller_repo_root, should_open_window};
use session_start_hook::run_pre_session_start_hook;
use tmux::{TmuxSplitPaneSpec, TmuxWindowSpec, setup_split_pane, setup_tmux_window};
use worktree_creation::run_worktree_creation;

/// CLI args shared by `a agent new`'s worktree and no-worktree modes.
#[derive(Args, Clone, PartialEq, Eq)]
pub struct CommonNewArgs {
    /// Internal correlation ID for a session launched through watch-web.
    #[arg(skip)]
    pub(crate) watch_web_launch_id: Option<String>,

    /// Exact working directory for watch-web launches outside a Git repository.
    #[arg(skip)]
    pub(crate) watch_web_directory: Option<PathBuf>,

    /// Initial prompt to send to the agent (Claude Code or Codex).
    /// When provided without a branch name, the branch name is auto-generated from this prompt.
    #[arg(long)]
    pub prompt: Option<String>,

    /// Whether the new session may launch child sessions (default: allow).
    #[arg(long, value_enum)]
    pub child_launch: Option<ChildLaunchPermission>,

    /// Label for the new session (displayed in agent watch).
    /// When not specified, the session will get its label via the
    /// user-prompt-submit hook (auto-generation from prompt).
    #[arg(long)]
    pub label: Option<String>,

    /// Initial work type label for the new session.
    /// A matching `agent.work_types` entry controls its display metadata.
    #[arg(long)]
    pub kind: Option<String>,

    /// Launch settings type from the active `agent.profiles` profile.
    /// Explicit engine, model, and reasoning effort flags override its values.
    #[arg(long = "type")]
    pub type_name: Option<String>,

    /// Model for the new session. Passed through to `<engine> --model`.
    /// Accepts an alias or a full model name. With `--type`, defaults to its
    /// model; otherwise falls back to the selected engine's kind profile, then
    /// Codex's global `agent.codex.model` when the selected engine is Codex.
    #[arg(long)]
    pub model: Option<String>,

    /// Parent session ID for tree view hierarchy.
    /// Sets ARMYKNIFE_ANCESTOR_SESSION_IDS for the child session.
    #[arg(long)]
    pub parent_session_id: Option<String>,

    /// Path to the target repository or linked worktree.
    /// Without --worktree, the session runs from the root of the worktree containing this path.
    /// With --worktree, new worktrees are created from the main repository root.
    #[arg(short = 'R', long)]
    pub repo: Option<PathBuf>,

    /// Coding agent CLI to launch for the new session. With `--type`, defaults
    /// to its engine; otherwise falls back to `agent.launch_profiles.<kind>.engine`,
    /// then `agent.default_engine` (default: `claude`).
    /// A different engine with `--type` requires an explicit `--model`.
    ///
    /// With `--worktree`, `config.agent.worktree.layout` panes running `claude` are
    /// replaced by this engine's CLI (without their arguments) unless the
    /// layout already has a pane for it; other panes are left as written.
    #[arg(long, value_enum)]
    pub engine: Option<Engine>,

    /// Reasoning effort for the new session. Passed as `claude --effort`.
    /// For Codex, sent in the first `turn/start` on the daemon route and as
    /// `-c model_reasoning_effort=...` otherwise. With `--type`, defaults to
    /// its reasoning effort; otherwise falls back to the selected engine's kind
    /// profile, then Codex's global `agent.codex.reasoning_effort` when the
    /// selected engine is Codex. `persistent` is Codex-only.
    #[arg(long, value_enum)]
    pub reasoning_effort: Option<ReasoningEffort>,
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct NewArgs {
    /// Create a worktree for the branch and run the session there in a new
    /// tmux window (existing branch will be checked out, non-existing
    /// branch will be created with fohte/ prefix). Branch name is optional:
    /// when omitted, it is auto-generated from --prompt. When the flag
    /// itself is omitted entirely, no worktree is created; instead the
    /// session runs in the current directory (or the root of the worktree
    /// containing -R when given). If that target is the same repo as the invoking Claude
    /// Code session's, this splits the tmux pane that invoked this command
    /// (requires running inside tmux); otherwise it opens a new tmux window
    /// in the target repo's own tmux session.
    #[arg(long, num_args = 0..=1, require_equals = true)]
    pub worktree: Option<Option<String>>,

    /// Base branch for new branch creation (requires --worktree;
    /// default: origin/main or origin/master)
    #[arg(long, requires = "worktree")]
    pub from: Option<String>,

    /// Force create new branch even if it already exists (requires --worktree)
    #[arg(long, requires = "worktree")]
    pub force: bool,

    /// Require vibe mode in the current or an ancestor session and an allowed target repository.
    /// This flag does not enable vibe mode.
    #[arg(long)]
    pub vibe: bool,

    /// Keeps prompt recovery independent of files removed after a failed watch-web launch.
    #[arg(skip)]
    pub(crate) watch_web_prompt_cache: Option<Option<String>>,

    /// Only watch-web's launch API sets this: a CLI flag would let an agent turn on vibe mode.
    #[arg(skip)]
    pub(crate) watch_web_vibe: bool,

    /// Makes watch-web use an exact branch and skip origin refresh when a reused worktree is busy or unknown.
    #[arg(skip)]
    pub(crate) watch_web_explicit_branch: bool,

    #[command(flatten)]
    pub common: CommonNewArgs,

    /// Skip post-worktree-create and pre-session-start hooks.
    #[arg(long)]
    pub skip_hooks: bool,

    /// Print the selected profile, type, effective settings, and their sources
    /// without launching a session.
    #[arg(long, requires = "type_name")]
    pub dry_run: bool,
}

pub fn run(args: &NewArgs) -> Result<()> {
    profile_type::dispatch(args, profile_type::run_dry_run, run_regular)
}

fn run_regular(args: &NewArgs) -> Result<()> {
    ensure_caller_may_launch_children()?;
    run_with_vibe_access(
        args,
        is_vibe_enabled,
        |args| ensure_target_repo_vibe_access(args, resolve_target_repo_identity, load_config),
        || run_inner(args),
    )
}

fn run_with_vibe_access(
    args: &NewArgs,
    vibe_check: impl FnOnce() -> Result<bool>,
    repo_access_check: impl FnOnce(&NewArgs) -> Result<()>,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if args.vibe {
        ensure_vibe_access(vibe_check()?)?;
        repo_access_check(args)?;
    }

    launch()
}

fn ensure_target_repo_vibe_access(
    args: &NewArgs,
    resolve_repo_identity: impl FnOnce(Option<&Path>) -> Result<(String, String)>,
    load_config: impl FnOnce() -> Result<Config>,
) -> Result<()> {
    let (owner, repo_name) = resolve_repo_identity(args.common.repo.as_deref())?;
    ensure_repo_vibe_access(&load_config()?, &owner, &repo_name)
}

fn resolve_target_repo_identity(repo_path: Option<&Path>) -> Result<(String, String)> {
    let repo = match repo_path {
        Some(path) => open_repo_at(path)?,
        None => open_repo()?,
    };
    github_owner_and_repo(&repo)
}

fn ensure_vibe_access(vibe_enabled: bool) -> Result<()> {
    if !vibe_enabled {
        bail!("Vibe mode must be enabled to use --vibe.");
    }

    Ok(())
}

fn run_inner(args: &NewArgs) -> Result<()> {
    let config = load_config()?;

    // Fail on invalid launch settings before a worktree or branch is created.
    resolve_launch_options(&args.common, &config)?;

    let repo = match &args.common.repo {
        Some(path) => Some(open_repo_at(path)?),
        None => None,
    };
    let repo_root = match (&repo, &args.common.watch_web_directory) {
        (_, Some(directory)) => directory
            .to_str()
            .context("Invalid watch-web working directory")?
            .to_string(),
        (Some(repo), None) => repo.main_workdir_string()?,
        (None, None) => get_repo_root()?,
    };

    match &args.worktree {
        Some(worktree_value) => {
            run_worktree_mode(args, worktree_value.as_deref(), &repo_root, &config)
        }
        None => run_session_only(args, repo.as_ref(), &repo_root, &config),
    }
}

fn run_worktree_mode(
    args: &NewArgs,
    worktree_value: Option<&str>,
    repo_root: &str,
    config: &Config,
) -> Result<()> {
    run_worktree_mode_with_deps(
        args,
        worktree_value,
        repo_root,
        resolve_args,
        save_prompt_cache,
        delete_prompt_cache,
        |args, name, prompt, repo_root| {
            run_worktree_creation(args, name, prompt, repo_root, config)
        },
    )
}

fn run_worktree_mode_with_deps(
    args: &NewArgs,
    worktree_value: Option<&str>,
    repo_root: &str,
    resolve: impl FnOnce(Option<&str>, Option<&str>) -> Result<ResolvedArgs>,
    save: impl FnOnce(&str, &str) -> Result<PathBuf>,
    delete: impl FnOnce(&Path),
    launch: impl FnOnce(&NewArgs, &str, Option<&str>, &str) -> Result<()>,
) -> Result<()> {
    let resolved = resolve(worktree_value, args.common.prompt.as_deref())?;
    let prompt_for_cache = prompt_cache_source(
        args.watch_web_prompt_cache.as_ref().map(Option::as_deref),
        resolved.prompt.as_deref(),
    );

    with_prompt_cache_recovery_with_deps(
        repo_root,
        prompt_for_cache,
        || {
            launch(
                args,
                &resolved.branch_name,
                resolved.prompt.as_deref(),
                repo_root,
            )
        },
        save,
        delete,
    )
}

fn prompt_cache_source<'a>(
    prompt_override: Option<Option<&'a str>>,
    resolved_prompt: Option<&'a str>,
) -> Option<&'a str> {
    prompt_override.unwrap_or(resolved_prompt)
}

/// Save `prompt` to the cache before running `f`, then clean it up on
/// success or report its location on failure. Shared by the worktree and
/// no-worktree paths so `--prompt` recovery doesn't diverge between them.
fn with_prompt_cache_recovery(
    repo_root: &str,
    prompt: Option<&str>,
    f: impl FnOnce() -> Result<()>,
) -> Result<()> {
    with_prompt_cache_recovery_with_deps(
        repo_root,
        prompt,
        f,
        save_prompt_cache,
        delete_prompt_cache,
    )
}

/// Internal implementation that accepts the cache save/delete functions as
/// dependencies. Allows testing the recovery control flow without touching
/// the real cache directory on disk.
fn with_prompt_cache_recovery_with_deps(
    repo_root: &str,
    prompt: Option<&str>,
    f: impl FnOnce() -> Result<()>,
    save: impl FnOnce(&str, &str) -> Result<PathBuf>,
    delete: impl FnOnce(&Path),
) -> Result<()> {
    let prompt_cache_path = prompt.map(|p| save(repo_root, p)).transpose()?;

    let result = f();

    if result.is_ok() {
        if let Some(path) = prompt_cache_path.as_deref() {
            delete(path);
        }
    } else if let Some(path) = prompt_cache_path {
        eprintln!("Prompt saved to: {}", path.display());
    }

    result
}

/// Build the env vars and background flag shared by both the worktree and
/// no-worktree tmux launch paths.
fn tmux_launch_inputs(common: &CommonNewArgs, vibe: bool) -> Result<(Vec<(String, String)>, bool)> {
    tmux_launch_inputs_with_vibe_check(common, vibe, is_vibe_enabled)
}

fn tmux_launch_inputs_with_vibe_check(
    common: &CommonNewArgs,
    vibe: bool,
    vibe_check: impl FnOnce() -> Result<bool>,
) -> Result<(Vec<(String, String)>, bool)> {
    let own_session_id = EnvVars::load().own_session_id();
    let vibe = vibe
        || match vibe_check() {
            Ok(enabled) => enabled,
            Err(error) => {
                tracing::warn!(event = "agent.new.vibe_state_unavailable", %error);
                false
            }
        };
    // Agent tools can invoke this command without a tmux context, so preserve the user's focus.
    let background = std::env::var("CLAUDECODE").is_ok()
        || own_session_id.is_some()
        || common.watch_web_launch_id.is_some();
    let env_vars = build_env_vars(common, vibe, own_session_id)?;
    Ok((env_vars, background))
}

/// Run `a agent new` without creating a worktree, either by splitting the
/// caller's pane or opening a window in the target repo's session (see
/// `should_open_window`).
fn run_session_only(
    args: &NewArgs,
    repo: Option<&GitRepo>,
    repo_root: &str,
    config: &Config,
) -> Result<()> {
    let prompt_for_cache = prompt_cache_source(
        args.watch_web_prompt_cache.as_ref().map(Option::as_deref),
        args.common.prompt.as_deref(),
    );

    with_prompt_cache_recovery(repo_root, prompt_for_cache, || {
        run_session_only_inner(args, repo, repo_root, config)
    })
}

fn run_session_only_inner(
    args: &NewArgs,
    repo: Option<&GitRepo>,
    repo_root: &str,
    config: &Config,
) -> Result<()> {
    let current_dir = match &args.common.watch_web_directory {
        Some(directory) => directory.to_string_lossy().to_string(),
        None => std::env::current_dir()
            .context("Failed to get current directory")?
            .to_string_lossy()
            .to_string(),
    };
    let caller_repo_root = caller_repo_root(&current_dir);

    run_session_only_inner_with_launchers(
        args,
        SessionOnlyRunContext {
            repo,
            repo_root,
            caller_repo_root: &caller_repo_root,
            current_dir: &current_dir,
            config,
        },
        crate::shared::caller_pane::resolve_caller_pane_id,
        |spec| setup_split_pane(spec).map(|route| route.display_suffix()),
        |spec, config| setup_tmux_window(spec, config).map(|route| route.display_suffix()),
        hooks::run_hook,
    )
}

struct SessionOnlyRunContext<'a> {
    repo: Option<&'a GitRepo>,
    repo_root: &'a str,
    caller_repo_root: &'a str,
    current_dir: &'a str,
    config: &'a Config,
}

fn run_session_only_inner_with_launchers(
    args: &NewArgs,
    context: SessionOnlyRunContext<'_>,
    resolve_caller_pane: impl FnOnce() -> Option<String>,
    launch_split: impl FnOnce(TmuxSplitPaneSpec<'_>) -> Result<String>,
    launch_window: impl FnOnce(TmuxWindowSpec<'_>, &Config) -> Result<String>,
    mut run_hook: impl FnMut(&str, &[(&str, &str)]) -> Result<()>,
) -> Result<()> {
    let cwd = context
        .repo
        .map(GitRepo::workdir_string)
        .unwrap_or_else(|| context.current_dir.to_string());

    let prompt = resolve_prompt(
        args.common.prompt.as_deref(),
        None,
        None,
        context.current_dir,
        &cwd,
    );

    let (env_vars, background) = tmux_launch_inputs(&args.common, args.vibe)?;
    let env_refs: Vec<(&str, &str)> = env_vars
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let background_suffix = if background { " (background)" } else { "" };
    let launch_options = resolve_launch_options(&args.common, context.config)?;

    let differs = should_open_window(
        context.repo_root,
        context.caller_repo_root,
        &context.config.agent.worktree.dir,
    );

    let caller_pane = resolve_caller_pane();
    let session_cwd = if args.skip_hooks {
        None
    } else {
        Some(std::fs::canonicalize(&cwd).context("Failed to resolve session CWD")?)
    };
    run_pre_session_start_hook(session_cwd.as_deref(), &mut run_hook)?;

    // Window mode doesn't need a pane, so it remains the fallback when no
    // caller pane can be resolved.
    match caller_pane {
        Some(target_pane) if !differs => {
            let route_suffix = launch_split(TmuxSplitPaneSpec {
                target_pane: &target_pane,
                cwd: &cwd,
                model: launch_options.model.as_deref(),
                reasoning_effort: launch_options.reasoning_effort,
                prompt: prompt.as_deref(),
                engine: launch_options.engine,
                env_vars: &env_refs,
                background,
                watch_web_launch: args.common.watch_web_launch_id.is_some(),
                watch_web_vibe: args.watch_web_vibe,
            })?;
            println!("Split tmux pane in '{cwd}'{background_suffix}{route_suffix}");
        }
        _ => {
            // PID-based placeholder: there's no worktree/branch name to use
            // here, and `restore_automatic_rename` below lets tmux relabel
            // the window once the engine's process starts instead of keeping
            // this name displayed.
            let window_name = format!(
                "{}-{}",
                launch_options.engine.process_name(),
                std::process::id()
            );
            let layout = LayoutNode::Pane(PaneConfig {
                command: launch_options.engine.process_name().to_string(),
                focus: true,
            });

            let route_suffix = launch_window(
                TmuxWindowSpec {
                    repo_root: context.repo_root,
                    cwd: &cwd,
                    window_name: &window_name,
                    layout: &layout,
                    model: launch_options.model.as_deref(),
                    reasoning_effort: launch_options.reasoning_effort,
                    prompt: prompt.as_deref(),
                    engine: launch_options.engine,
                    env_vars: &env_refs,
                    background,
                    watch_web_launch: args.common.watch_web_launch_id.is_some(),
                    watch_web_vibe: args.watch_web_vibe,
                    restore_automatic_rename: true,
                },
                context.config,
            )?;
            println!("Opened tmux window in '{cwd}'{background_suffix}{route_suffix}");
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::store;
    use crate::commands::agent::types::{Session, SessionStatus};
    use crate::commands::agent::vibe::{self, VibeCommands};
    use crate::shared::testing::TestRepo;
    use chrono::Utc;
    use clap::{CommandFactory, Parser};
    use rstest::{fixture, rstest};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use tempfile::TempDir;

    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        args: NewArgs,
    }

    struct TestStore {
        _temp_dir: TempDir,
        cache_home: PathBuf,
        sessions_dir: PathBuf,
    }

    #[fixture]
    fn test_store() -> TestStore {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let cache_home = temp_dir.path().to_path_buf();
        let sessions_dir = cache_home.join("armyknife/cc/sessions");
        TestStore {
            _temp_dir: temp_dir,
            cache_home,
            sessions_dir,
        }
    }

    fn session(session_id: &str, ancestors: &[&str], vibe_enabled: bool) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: session_id.to_string(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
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
            work_type: None,
            vibe_enabled,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: ancestors.iter().map(|id| (*id).to_string()).collect(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[rstest]
    #[case::explicit_value(&["a", "--worktree=my-branch"], Some(Some("my-branch")))]
    #[case::value_omitted(&["a", "--worktree"], Some(None))]
    #[case::flag_omitted(&["a"], None)]
    fn worktree_value_parses(#[case] argv: &[&str], #[case] expected: Option<Option<&str>>) {
        let cli = TestCli::try_parse_from(argv).unwrap();
        let actual = cli.args.worktree.as_ref().map(|inner| inner.as_deref());
        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::editor_prompt(None, Some("editor draft"), Some("editor draft"))]
    #[case::explicit_prompt(
        Some(Some("user prompt")),
        Some("prompt with paths"),
        Some("user prompt")
    )]
    #[case::no_prompt_override(Some(None), Some("prompt with paths"), None)]
    fn prompt_cache_source_prefers_override_and_falls_back_to_resolved_prompt(
        #[case] prompt_override: Option<Option<&str>>,
        #[case] resolved_prompt: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            prompt_cache_source(prompt_override, resolved_prompt),
            expected
        );
    }

    #[test]
    fn rejects_legacy_agent_flag() {
        assert_eq!(
            TestCli::try_parse_from(["a", "--agent"])
                .map(|_| ())
                .map_err(|error| error.kind()),
            Err(clap::error::ErrorKind::UnknownArgument)
        );
    }

    struct SessionOnlyRepoFixture {
        _repo: TestRepo,
        main_root: PathBuf,
        main_subdirectory: PathBuf,
        linked_worktree_root: PathBuf,
        linked_worktree_subdirectory: PathBuf,
    }

    #[fixture]
    fn session_only_repo() -> SessionOnlyRepoFixture {
        let repo = TestRepo::new();
        let main_root = repo.path();
        let main_subdirectory = main_root.join("subdirectory");
        std::fs::create_dir_all(&main_subdirectory).unwrap();

        repo.create_worktree("topic");
        let linked_worktree_root = repo.worktree_path("topic");
        let linked_worktree_subdirectory = linked_worktree_root.join("subdirectory");
        std::fs::create_dir_all(&linked_worktree_subdirectory).unwrap();

        SessionOnlyRepoFixture {
            _repo: repo,
            main_root,
            main_subdirectory,
            linked_worktree_root,
            linked_worktree_subdirectory,
        }
    }

    struct SessionOnlyRootFixture {
        _directory: tempfile::TempDir,
        cwd: String,
        config: Config,
    }

    impl SessionOnlyRootFixture {
        fn context(&self) -> SessionOnlyRunContext<'_> {
            SessionOnlyRunContext {
                repo: None,
                repo_root: &self.cwd,
                caller_repo_root: &self.cwd,
                current_dir: &self.cwd,
                config: &self.config,
            }
        }
    }

    #[fixture]
    fn session_only_root() -> SessionOnlyRootFixture {
        let directory = tempfile::tempdir().unwrap();
        let cwd = directory
            .path()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .to_string();

        SessionOnlyRootFixture {
            _directory: directory,
            cwd,
            config: Config::default(),
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum CapturedSessionOnlyLaunch {
        Split {
            cwd: String,
            engine: Engine,
            model: Option<String>,
            reasoning_effort: Option<ReasoningEffort>,
        },
        Window {
            repo_root: String,
            cwd: String,
            engine: Engine,
            model: Option<String>,
            reasoning_effort: Option<ReasoningEffort>,
        },
    }

    struct ExpectedProfileLaunch {
        engine: Engine,
        model: &'static str,
        reasoning_effort: ReasoningEffort,
        engine_source: &'static str,
        model_source: &'static str,
        reasoning_effort_source: &'static str,
    }

    fn capture_session_only_launch(
        args: &NewArgs,
        context: SessionOnlyRunContext<'_>,
        caller_pane: Option<&str>,
    ) -> Option<CapturedSessionOnlyLaunch> {
        let actual = RefCell::new(None);

        run_session_only_inner_with_launchers(
            args,
            context,
            || caller_pane.map(str::to_string),
            |spec| {
                actual.replace(Some(CapturedSessionOnlyLaunch::Split {
                    cwd: spec.cwd.to_string(),
                    engine: spec.engine,
                    model: spec.model.map(str::to_string),
                    reasoning_effort: spec.reasoning_effort,
                }));
                Ok(String::new())
            },
            |spec, _| {
                actual.replace(Some(CapturedSessionOnlyLaunch::Window {
                    repo_root: spec.repo_root.to_string(),
                    cwd: spec.cwd.to_string(),
                    engine: spec.engine,
                    model: spec.model.map(str::to_string),
                    reasoning_effort: spec.reasoning_effort,
                }));
                Ok(String::new())
            },
            |_, _| Ok(()),
        )
        .unwrap();

        actual.into_inner()
    }

    #[rstest]
    fn session_only_runs_pre_start_hook_with_absolute_cwd_before_launch(
        session_only_root: SessionOnlyRootFixture,
    ) {
        let args = TestCli::try_parse_from(["a"]).unwrap().args;
        let events = RefCell::new(Vec::new());

        let result = run_session_only_inner_with_launchers(
            &args,
            session_only_root.context(),
            || Some("%caller-pane".to_string()),
            |_| {
                events.borrow_mut().push("launch".to_string());
                Ok(String::new())
            },
            |_, _| {
                events.borrow_mut().push("launch".to_string());
                Ok(String::new())
            },
            |name, env_vars| {
                let env_vars = env_vars
                    .iter()
                    .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                    .collect::<Vec<_>>();
                events.borrow_mut().push(format!("{name}:{env_vars:?}"));
                Ok(())
            },
        );

        assert_eq!(
            (result.is_ok(), events.into_inner()),
            (
                true,
                vec![
                    format!(
                        "pre-session-start:[(\"{}\", \"{}\")]",
                        EnvVars::session_cwd_name(),
                        session_only_root.cwd
                    ),
                    "launch".to_string(),
                ],
            ),
        );
    }

    #[rstest]
    fn session_only_hook_failure_prevents_launch(session_only_root: SessionOnlyRootFixture) {
        let args = TestCli::try_parse_from(["a"]).unwrap().args;
        let launched = Cell::new(false);

        let result = run_session_only_inner_with_launchers(
            &args,
            session_only_root.context(),
            || Some("%caller-pane".to_string()),
            |_| {
                launched.set(true);
                Ok(String::new())
            },
            |_, _| {
                launched.set(true);
                Ok(String::new())
            },
            |_, _| anyhow::bail!("hook failed"),
        );

        assert_eq!(
            (result.err().map(|error| error.to_string()), launched.get()),
            (
                Some("Failed to run pre-session-start hook".to_string()),
                false
            ),
        );
    }

    #[rstest]
    fn skip_hooks_skips_pre_start_hook_without_worktree(session_only_root: SessionOnlyRootFixture) {
        let args = TestCli::try_parse_from(["a", "--skip-hooks"]).unwrap().args;
        let events = RefCell::new(Vec::new());

        let result = run_session_only_inner_with_launchers(
            &args,
            session_only_root.context(),
            || Some("%caller-pane".to_string()),
            |_| {
                events.borrow_mut().push("launch".to_string());
                Ok(String::new())
            },
            |_, _| {
                events.borrow_mut().push("launch".to_string());
                Ok(String::new())
            },
            |name, _| {
                events.borrow_mut().push(name.to_string());
                Ok(())
            },
        );

        assert_eq!(
            (result.is_ok(), events.into_inner()),
            (true, vec!["launch".to_string()]),
        );
    }

    #[rstest]
    fn skip_hooks_does_not_resolve_session_cwd(session_only_root: SessionOnlyRootFixture) {
        let args = TestCli::try_parse_from(["a", "--skip-hooks"]).unwrap().args;
        let missing_cwd = Path::new(&session_only_root.cwd)
            .join("missing")
            .to_string_lossy()
            .to_string();
        let context = SessionOnlyRunContext {
            repo: None,
            repo_root: &missing_cwd,
            caller_repo_root: &missing_cwd,
            current_dir: &missing_cwd,
            config: &session_only_root.config,
        };
        let events = RefCell::new(Vec::new());

        let result = run_session_only_inner_with_launchers(
            &args,
            context,
            || Some("%caller-pane".to_string()),
            |_| {
                events.borrow_mut().push("launch".to_string());
                Ok(String::new())
            },
            |_, _| {
                events.borrow_mut().push("launch".to_string());
                Ok(String::new())
            },
            |name, _| {
                events.borrow_mut().push(name.to_string());
                Ok(())
            },
        );

        assert_eq!(
            (result.is_ok(), events.into_inner()),
            (true, vec!["launch".to_string()]),
        );
    }

    #[rstest]
    #[case::main_checkout_window(false, None, ".worktrees", false)]
    #[case::linked_worktree_window(true, None, ".worktrees", false)]
    #[case::main_checkout_split(false, Some("%caller-pane"), ".worktrees", true)]
    #[case::linked_worktree_split_when_worktrees_dir_differs(
        true,
        Some("%caller-pane"),
        "configured-worktrees",
        true
    )]
    fn repo_argument_launches_from_containing_checkout(
        #[case] linked_worktree: bool,
        #[case] caller_pane: Option<&str>,
        #[case] worktrees_dir: &str,
        #[case] split: bool,
        session_only_repo: SessionOnlyRepoFixture,
    ) {
        let target_path = if linked_worktree {
            &session_only_repo.linked_worktree_subdirectory
        } else {
            &session_only_repo.main_subdirectory
        };
        let expected_cwd = if linked_worktree {
            session_only_repo
                .linked_worktree_root
                .to_string_lossy()
                .to_string()
        } else {
            session_only_repo.main_root.to_string_lossy().to_string()
        };
        let repo = open_repo_at(target_path).unwrap();
        let repo_root = repo.main_workdir_string().unwrap();
        let caller_repo_root = session_only_repo.main_root.to_string_lossy().to_string();
        let current_dir = caller_repo_root.clone();
        let mut config = Config::default();
        config.agent.worktree.dir = worktrees_dir.to_string();
        let cli = TestCli::try_parse_from(["a", "-R", target_path.to_str().unwrap()]).unwrap();

        let actual = capture_session_only_launch(
            &cli.args,
            SessionOnlyRunContext {
                repo: Some(&repo),
                repo_root: &repo_root,
                caller_repo_root: &caller_repo_root,
                current_dir: &current_dir,
                config: &config,
            },
            caller_pane,
        );

        let expected = if split {
            CapturedSessionOnlyLaunch::Split {
                cwd: expected_cwd,
                engine: Engine::Claude,
                model: None,
                reasoning_effort: None,
            }
        } else {
            CapturedSessionOnlyLaunch::Window {
                repo_root: session_only_repo.main_root.to_string_lossy().to_string(),
                cwd: expected_cwd,
                engine: Engine::Claude,
                model: None,
                reasoning_effort: None,
            }
        };

        assert_eq!(actual, Some(expected),);
    }

    #[rstest]
    #[case::profile_values(
        &["a", "--kind", "other-kind", "--type", "review-type"],
        ExpectedProfileLaunch {
            engine: Engine::Codex,
            model: "model-ember",
            reasoning_effort: ReasoningEffort::High,
            engine_source: "agent.profiles[\"sample-profile\"][\"review-type\"].engine",
            model_source: "agent.profiles[\"sample-profile\"][\"review-type\"].model",
            reasoning_effort_source: "agent.profiles[\"sample-profile\"][\"review-type\"].reasoning_effort",
        }
    )]
    #[case::model_and_effort_overrides(
        &["a", "--type", "review-type", "--model", "model-raven", "--reasoning-effort", "low"],
        ExpectedProfileLaunch {
            engine: Engine::Codex,
            model: "model-raven",
            reasoning_effort: ReasoningEffort::Low,
            engine_source: "agent.profiles[\"sample-profile\"][\"review-type\"].engine",
            model_source: "--model",
            reasoning_effort_source: "--reasoning-effort",
        }
    )]
    #[case::engine_and_model_overrides(
        &["a", "--type", "review-type", "--engine", "claude", "--model", "model-raven"],
        ExpectedProfileLaunch {
            engine: Engine::Claude,
            model: "model-raven",
            reasoning_effort: ReasoningEffort::High,
            engine_source: "--engine",
            model_source: "--model",
            reasoning_effort_source: "agent.profiles[\"sample-profile\"][\"review-type\"].reasoning_effort",
        }
    )]
    #[case::same_engine_override(
        &["a", "--type", "review-type", "--engine", "codex"],
        ExpectedProfileLaunch {
            engine: Engine::Codex,
            model: "model-ember",
            reasoning_effort: ReasoningEffort::High,
            engine_source: "--engine",
            model_source: "agent.profiles[\"sample-profile\"][\"review-type\"].model",
            reasoning_effort_source: "agent.profiles[\"sample-profile\"][\"review-type\"].reasoning_effort",
        }
    )]
    #[case::reasoning_effort_only_override(
        &["a", "--type", "review-type", "--reasoning-effort", "low"],
        ExpectedProfileLaunch {
            engine: Engine::Codex,
            model: "model-ember",
            reasoning_effort: ReasoningEffort::Low,
            engine_source: "agent.profiles[\"sample-profile\"][\"review-type\"].engine",
            model_source: "agent.profiles[\"sample-profile\"][\"review-type\"].model",
            reasoning_effort_source: "--reasoning-effort",
        }
    )]
    fn profile_type_settings_reach_launcher_and_dry_run_with_kind_ignored(
        #[case] argv: &[&str],
        #[case] expected: ExpectedProfileLaunch,
        session_only_root: SessionOnlyRootFixture,
    ) {
        let config: Config = serde_yaml::from_str(indoc::indoc! {
            "
            agent:
              active_profile: sample-profile
              codex:
                model: model-global
                reasoning_effort: max
              profiles:
                sample-profile:
                  review-type:
                    engine: codex
                    model: model-ember
                    reasoning_effort: high
            "
        })
        .unwrap();
        let args = TestCli::try_parse_from(argv).unwrap().args;
        let context = SessionOnlyRunContext {
            repo: None,
            repo_root: &session_only_root.cwd,
            caller_repo_root: &session_only_root.cwd,
            current_dir: &session_only_root.cwd,
            config: &config,
        };

        let launch = capture_session_only_launch(&args, context, Some("%caller-pane"));
        let resolved = config.agent.resolve_profile_type("review-type").unwrap();
        let launch_options =
            launch_options::resolve_profile_type_launch_options(&args.common, &resolved).unwrap();
        let dry_run = profile_type::format_dry_run(&args.common, &resolved, &launch_options);

        assert_eq!(
            (launch, dry_run),
            (
                Some(CapturedSessionOnlyLaunch::Split {
                    cwd: session_only_root.cwd,
                    engine: expected.engine,
                    model: Some(expected.model.to_string()),
                    reasoning_effort: Some(expected.reasoning_effort),
                }),
                indoc::formatdoc! {
                    "
                    Resolved agent launch settings:
                      profile: sample-profile
                      type: review-type
                      engine: {engine}
                        source: {engine_source}
                      model: {model}
                        source: {model_source}
                      reasoning effort: {reasoning_effort}
                        source: {reasoning_effort_source}
                    ",
                    engine = expected.engine.process_name(),
                    engine_source = expected.engine_source,
                    model = expected.model,
                    model_source = expected.model_source,
                    reasoning_effort = expected.reasoning_effort.as_str(),
                    reasoning_effort_source = expected.reasoning_effort_source,
                },
            ),
        );
    }

    #[test]
    fn omitting_type_keeps_kind_launch_profile_behavior() {
        let session_only_root = session_only_root();
        let config: Config = serde_yaml::from_str(indoc::indoc! {
            "
            agent:
              launch_profiles:
                build:
                  engine: codex
                  codex:
                    model: model-legacy
                    reasoning_effort: medium
            "
        })
        .unwrap();
        let args = TestCli::try_parse_from(["a", "--kind", "build"])
            .unwrap()
            .args;
        let context = SessionOnlyRunContext {
            repo: None,
            repo_root: &session_only_root.cwd,
            caller_repo_root: &session_only_root.cwd,
            current_dir: &session_only_root.cwd,
            config: &config,
        };

        let launch = capture_session_only_launch(&args, context, Some("%caller-pane"));

        assert_eq!(
            launch,
            Some(CapturedSessionOnlyLaunch::Split {
                cwd: session_only_root.cwd,
                engine: Engine::Codex,
                model: Some("model-legacy".to_string()),
                reasoning_effort: Some(ReasoningEffort::Medium),
            }),
        );
    }

    #[test]
    fn repo_help_describes_session_only_worktree_resolution() {
        let command = TestCli::command();
        let actual = command
            .get_arguments()
            .find(|arg| arg.get_id() == "repo")
            .map(|arg| {
                (
                    arg.get_short(),
                    arg.get_long(),
                    arg.get_help().map(ToString::to_string),
                )
            });

        assert_eq!(
            actual,
            Some((
                Some('R'),
                Some("repo"),
                Some(
                    "Path to the target repository or linked worktree. Without --worktree, the session runs from the root of the worktree containing this path. With --worktree, new worktrees are created from the main repository root".to_string(),
                ),
            )),
        );
    }

    #[rstest]
    #[case::without_vibe_flag(&["a"], Ok(false), Ok(()), Ok(()), false, false, true)]
    #[case::vibe_enabled(&["a", "--vibe"], Ok(true), Ok(()), Ok(()), true, true, true)]
    #[case::repo_not_allowed(
        &["a", "--vibe"],
        Ok(true),
        Err("repository is not allowed"),
        Err("repository is not allowed"),
        true,
        true,
        false
    )]
    #[case::vibe_disabled(
        &["a", "--vibe"],
        Ok(false),
        Ok(()),
        Err("Vibe mode must be enabled to use --vibe."),
        true,
        false,
        false
    )]
    #[case::vibe_check_fails(
        &["a", "--vibe"],
        Err("session lookup failed"),
        Ok(()),
        Err("session lookup failed"),
        true,
        false,
        false
    )]
    fn vibe_flag_gates_session_launch(
        #[case] argv: &[&str],
        #[case] vibe_check_result: std::result::Result<bool, &'static str>,
        #[case] repo_access_result: std::result::Result<(), &'static str>,
        #[case] expected_result: std::result::Result<(), &'static str>,
        #[case] expected_vibe_check: bool,
        #[case] expected_repo_check: bool,
        #[case] expected_launch: bool,
    ) {
        let args = TestCli::try_parse_from(argv).unwrap().args;
        let vibe_checked = Cell::new(false);
        let repo_checked = Cell::new(false);
        let launched = Cell::new(false);

        let result = run_with_vibe_access(
            &args,
            || {
                vibe_checked.set(true);
                vibe_check_result.map_err(anyhow::Error::msg)
            },
            |_| {
                repo_checked.set(true);
                repo_access_result.map_err(anyhow::Error::msg)
            },
            || {
                launched.set(true);
                Ok(())
            },
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                vibe_checked.get(),
                repo_checked.get(),
                launched.get(),
            ),
            (
                expected_result.map_err(str::to_owned),
                expected_vibe_check,
                expected_repo_check,
                expected_launch,
            ),
        );
    }

    #[test]
    fn vibe_flag_checks_the_explicit_target_repository_before_launch() {
        let args = TestCli::try_parse_from(["a", "--vibe", "-R", "/tmp/example-target"])
            .unwrap()
            .args;
        let selected_path = RefCell::new(None);
        let launched = Cell::new(false);
        let config: Config = serde_yaml::from_str(indoc::indoc! {
            "
            orgs:
              example-org:
                vibe: true
            repos:
              example-org/denied-repository:
                vibe: false
            "
        })
        .unwrap();

        let result = run_with_vibe_access(
            &args,
            || Ok(true),
            |args| {
                ensure_target_repo_vibe_access(
                    args,
                    |path| {
                        selected_path.replace(path.map(Path::to_path_buf));
                        Ok(("example-org".to_string(), "denied-repository".to_string()))
                    },
                    || Ok(config),
                )
            },
            || {
                launched.set(true);
                Ok(())
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, selected_path.into_inner(), launched.get()),
            (
                Err("Vibe mode is disabled by configuration for repository example-org/denied-repository.".to_string()),
                Some(PathBuf::from("/tmp/example-target")),
                false,
            ),
        );
    }

    #[rstest]
    #[case::omitted(&["a"], None)]
    #[case::explicit_codex(&["a", "--engine", "codex"], Some(Engine::Codex))]
    #[case::codex_with_worktree(&["a", "--worktree=my-branch", "--engine", "codex"], Some(Engine::Codex))]
    fn engine_value_parses(#[case] argv: &[&str], #[case] expected: Option<Engine>) {
        let cli = TestCli::try_parse_from(argv).unwrap();
        assert_eq!(cli.args.common.engine, expected);
    }

    #[rstest]
    #[case::omitted(&["a"], None)]
    #[case::xhigh(&["a", "--reasoning-effort", "xhigh"], Some(ReasoningEffort::XHigh))]
    #[case::with_worktree(&["a", "--worktree", "--reasoning-effort", "max"], Some(ReasoningEffort::Max))]
    #[case::max(&["a", "--reasoning-effort", "max"], Some(ReasoningEffort::Max))]
    fn reasoning_effort_value_parses(
        #[case] argv: &[&str],
        #[case] expected: Option<ReasoningEffort>,
    ) {
        let cli = TestCli::try_parse_from(argv).unwrap();
        assert_eq!(cli.args.common.reasoning_effort, expected);
    }

    #[rstest]
    #[case::omitted(&["a"], None)]
    #[case::explicit_kind(&["a", "--kind", "sample-skill"], Some("sample-skill"))]
    fn kind_value_parses(#[case] argv: &[&str], #[case] expected: Option<&str>) {
        let cli = TestCli::try_parse_from(argv).unwrap();
        assert_eq!(cli.args.common.kind.as_deref(), expected);
    }

    #[rstest]
    #[case::omitted(&["a"], None)]
    #[case::arbitrary_type(&["a", "--type", "review type"], Some("review type"))]
    fn type_value_parses(#[case] argv: &[&str], #[case] expected: Option<&str>) {
        let cli = TestCli::try_parse_from(argv).unwrap();
        assert_eq!(cli.args.common.type_name.as_deref(), expected);
    }

    #[test]
    fn dry_run_dispatch_skips_regular_launch_path() {
        let args = TestCli::try_parse_from([
            "a",
            "--type",
            "review type",
            "--dry-run",
            "--worktree=preview-branch",
        ])
        .unwrap()
        .args;
        let dry_run_called = Cell::new(false);
        let regular_called = Cell::new(false);

        let result = profile_type::dispatch(
            &args,
            |_| {
                dry_run_called.set(true);
                Ok(())
            },
            |_| {
                regular_called.set(true);
                Ok(())
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, dry_run_called.get(), regular_called.get()),
            (Ok(()), true, false),
        );
    }

    #[rstest]
    #[case::from_without_worktree(&["a", "--from", "origin/master"])]
    #[case::force_without_worktree(&["a", "--force"])]
    #[case::unknown_reasoning_effort(&["a", "--reasoning-effort", "maxx"])]
    #[case::dry_run_requires_type(&["a", "--dry-run"])]
    fn rejects_missing_or_misplaced_flags(#[case] argv: &[&str]) {
        assert!(TestCli::try_parse_from(argv).is_err());
    }

    #[test]
    fn skip_hooks_is_valid_without_worktree() {
        let cli = TestCli::try_parse_from(["a", "--skip-hooks"]).unwrap();

        assert_eq!((cli.args.worktree, cli.args.skip_hooks), (None, true));
    }

    #[rstest]
    #[case::success_deletes_cache(true, true, true, true)]
    #[case::failure_keeps_cache(false, true, true, false)]
    #[case::no_prompt_skips_save(true, false, false, false)]
    fn with_prompt_cache_recovery_saves_and_cleans_up(
        #[case] succeed: bool,
        #[case] has_prompt: bool,
        #[case] expect_save: bool,
        #[case] expect_delete: bool,
    ) {
        use std::cell::Cell;

        let saved = Cell::new(false);
        let deleted = Cell::new(false);

        let result = with_prompt_cache_recovery_with_deps(
            "repo",
            has_prompt.then_some("my prompt"),
            || {
                if succeed {
                    Ok(())
                } else {
                    anyhow::bail!("boom")
                }
            },
            |_repo, prompt| {
                saved.set(true);
                Ok(PathBuf::from(format!("/cache/{prompt}")))
            },
            |_path| deleted.set(true),
        );

        assert_eq!(
            (result.is_ok(), saved.get(), deleted.get()),
            (succeed, expect_save, expect_delete),
        );
    }

    #[rstest]
    #[case::forwards_when_set(Some("tq-session-1"), Some(("TQ_PARENT_SESSION_ID".to_string(), "tq-session-1".to_string())))]
    #[case::none_when_unset(None, None)]
    #[case::none_when_empty(Some(""), None)]
    fn tq_parent_session_env_var_cases(
        #[case] env_value: Option<&str>,
        #[case] expected: Option<(String, String)>,
    ) {
        temp_env::with_vars([("TQ_SESSION_ID", env_value)], || {
            assert_eq!(launch_inputs::tq_parent_session_env_var(), expected);
        });
    }

    #[rstest]
    #[case::omitted(
        None,
        None,
        false,
        vec![(EnvVars::session_child_launch_name().to_string(), "allow".to_string())]
    )]
    #[case::explicit_kind(
        Some("sample-skill"),
        None,
        false,
        vec![
            (EnvVars::session_work_type_name().to_string(), "sample-skill".to_string()),
            (EnvVars::session_child_launch_name().to_string(), "allow".to_string()),
        ]
    )]
    #[case::child_launch_denied(
        None,
        Some(ChildLaunchPermission::Deny),
        false,
        vec![(EnvVars::session_child_launch_name().to_string(), "deny".to_string())]
    )]
    #[case::vibe_launch(
        None,
        None,
        true,
        vec![
            (EnvVars::session_child_launch_name().to_string(), "allow".to_string()),
            (EnvVars::session_vibe_launch_name().to_string(), "1".to_string()),
        ]
    )]
    fn build_env_vars_passes_launch_metadata(
        #[case] kind: Option<&str>,
        #[case] child_launch: Option<ChildLaunchPermission>,
        #[case] vibe: bool,
        #[case] expected: Vec<(String, String)>,
    ) {
        temp_env::with_vars(
            [
                ("ARMYKNIFE_SESSION_ID", None::<&str>),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
                ("CODEX_SESSION_ID", None::<&str>),
                ("TQ_SESSION_ID", None::<&str>),
            ],
            || {
                let common = CommonNewArgs {
                    watch_web_launch_id: None,
                    watch_web_directory: None,
                    prompt: None,
                    child_launch,
                    label: None,
                    kind: kind.map(str::to_string),
                    type_name: None,
                    model: None,
                    parent_session_id: None,
                    repo: None,
                    engine: None,
                    reasoning_effort: None,
                };
                assert_eq!(
                    build_env_vars(&common, vibe, EnvVars::load().own_session_id()).unwrap(),
                    expected
                );
            },
        );
    }

    #[rstest]
    #[case::claude_code(
        &["a"],
        Some("1"),
        None,
        None,
        None,
        vec![(EnvVars::session_child_launch_name().to_string(), "allow".to_string())],
        true
    )]
    #[case::armyknife_session(
        &["a"],
        None,
        Some("caller"),
        None,
        None,
        vec![
            (EnvVars::session_child_launch_name().to_string(), "allow".to_string()),
            (EnvVars::ancestor_session_ids_name().to_string(), "caller".to_string()),
        ],
        true
    )]
    #[case::codex_session(
        &["a"],
        None,
        None,
        Some("caller"),
        None,
        vec![
            (EnvVars::session_child_launch_name().to_string(), "allow".to_string()),
            (EnvVars::ancestor_session_ids_name().to_string(), "caller".to_string()),
        ],
        true
    )]
    #[case::empty_session_id(
        &["a"], None, Some(""), Some(""), None,
        vec![(EnvVars::session_child_launch_name().to_string(), "allow".to_string())], false
    )]
    #[case::human_tmux_shell(
        &["a"], None, None, None, Some("fake-tmux"),
        vec![(EnvVars::session_child_launch_name().to_string(), "allow".to_string())], false
    )]
    #[case::explicit_child_launch_deny(
        &["a", "--child-launch", "deny"], None, None, None, None,
        vec![(EnvVars::session_child_launch_name().to_string(), "deny".to_string())], false
    )]
    #[case::explicit_child_launch_allow(
        &["a", "--child-launch", "allow"], None, None, None, None,
        vec![(EnvVars::session_child_launch_name().to_string(), "allow".to_string())], false
    )]
    #[case::codex_child_from_tmux_shell(
        &["a", "--engine", "codex"], None, None, None, Some("fake-tmux"),
        vec![(EnvVars::session_child_launch_name().to_string(), "allow".to_string())], false
    )]
    fn tmux_launch_inputs_only_background_agent_invocations(
        #[case] argv: &[&str],
        #[case] claudecode: Option<&str>,
        #[case] armyknife_session_id: Option<&str>,
        #[case] codex_session_id: Option<&str>,
        #[case] tmux: Option<&str>,
        #[case] expected_env_vars: Vec<(String, String)>,
        #[case] expected_background: bool,
    ) {
        let args = TestCli::try_parse_from(argv).unwrap().args;
        let actual = temp_env::with_vars(
            [
                ("CLAUDECODE", claudecode),
                ("ARMYKNIFE_SESSION_ID", armyknife_session_id),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
                ("CODEX_SESSION_ID", codex_session_id),
                ("TMUX", tmux),
                ("TMUX_PANE", tmux.map(|_| "%1")),
                ("TQ_SESSION_ID", None::<&str>),
            ],
            || tmux_launch_inputs(&args.common, args.vibe),
        )
        .unwrap();

        assert_eq!(actual, (expected_env_vars, expected_background));
    }

    #[test]
    fn watch_web_launches_run_in_the_background() {
        let mut common = TestCli::try_parse_from(["a"]).unwrap().args.common;
        common.watch_web_launch_id = Some("launch-fixture".to_string());
        let actual = temp_env::with_vars(
            [
                ("CLAUDECODE", None::<&str>),
                ("ARMYKNIFE_SESSION_ID", None::<&str>),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
                ("CODEX_SESSION_ID", None::<&str>),
                ("TMUX", None::<&str>),
                ("TMUX_PANE", None::<&str>),
                ("TQ_SESSION_ID", None::<&str>),
            ],
            || tmux_launch_inputs_with_vibe_check(&common, false, || Ok(false)),
        )
        .unwrap();

        assert_eq!(
            actual,
            (
                vec![
                    (
                        EnvVars::session_child_launch_name().to_string(),
                        "allow".to_string(),
                    ),
                    (
                        EnvVars::session_launch_id_name().to_string(),
                        "launch-fixture".to_string(),
                    ),
                    (
                        EnvVars::session_has_initial_prompt_name().to_string(),
                        "0".to_string(),
                    ),
                ],
                true,
            ),
        );
    }

    #[rstest]
    #[case::watch_web_split(Some("%caller-pane"), Some("launch-fixture"), false, true)]
    #[case::watch_web_vibe_split(Some("%caller-pane"), Some("launch-fixture"), true, true)]
    #[case::ordinary_split(Some("%caller-pane"), None, false, false)]
    #[case::watch_web_window(None, Some("launch-fixture"), false, true)]
    #[case::watch_web_vibe_window(None, Some("launch-fixture"), true, true)]
    #[case::ordinary_window(None, None, false, false)]
    fn session_only_launch_specs_preserve_watch_web_launch_state(
        #[case] caller_pane: Option<&str>,
        #[case] launch_id: Option<&str>,
        #[case] vibe: bool,
        #[case] expected_watch_web_launch: bool,
        session_only_root: SessionOnlyRootFixture,
    ) {
        let mut args =
            TestCli::try_parse_from(["a", "--skip-hooks", "--prompt", "Inspect the example."])
                .unwrap()
                .args;
        args.common.watch_web_launch_id = launch_id.map(str::to_string);
        args.watch_web_vibe = vibe;
        let captured_watch_web_launch = Cell::new(None);

        let result = run_session_only_inner_with_launchers(
            &args,
            session_only_root.context(),
            || caller_pane.map(str::to_string),
            |spec| {
                captured_watch_web_launch.set(Some((spec.watch_web_launch, spec.watch_web_vibe)));
                Ok(String::new())
            },
            |spec, _| {
                captured_watch_web_launch.set(Some((spec.watch_web_launch, spec.watch_web_vibe)));
                Ok(String::new())
            },
            |_, _| Ok(()),
        );

        assert_eq!(
            (result.is_ok(), captured_watch_web_launch.get()),
            (true, Some((expected_watch_web_launch, vibe))),
        );
    }

    #[rstest]
    fn new_child_and_grandchild_inherit_vibe_until_the_enabling_ancestor_turns_off(
        test_store: TestStore,
    ) {
        let root = session("root", &[], true);
        let mut caller = session("caller", &["root"], false);
        caller.launched_with_vibe = true;
        store::save_session_to(&test_store.sessions_dir, &root).expect("root should save");
        store::save_session_to(&test_store.sessions_dir, &caller).expect("caller should save");
        let cache_home = test_store
            .cache_home
            .to_str()
            .expect("cache path should be valid UTF-8");
        let common = CommonNewArgs {
            watch_web_launch_id: None,
            watch_web_directory: None,
            prompt: None,
            child_launch: None,
            label: None,
            kind: None,
            type_name: None,
            model: None,
            parent_session_id: None,
            repo: None,
            engine: None,
            reasoning_effort: None,
        };

        let caller_status = with_session_env(cache_home, "caller", || {
            vibe::run(&VibeCommands::Status).is_ok()
        });
        let child_launch = launch_inputs_for_session(cache_home, "caller", &common)
            .expect("child launch inputs should build");
        let mut child = session("child", &["root", "caller"], false);
        child.launched_with_vibe = has_vibe_launch_marker(&child_launch.0);
        store::save_session_to(&test_store.sessions_dir, &child).expect("child should save");
        let child_status = with_session_env(cache_home, "child", || {
            vibe::run(&VibeCommands::Status).is_ok()
        });

        let grandchild_launch = launch_inputs_for_session(cache_home, "child", &common)
            .expect("grandchild launch inputs should build");
        let mut grandchild = session("grandchild", &["root", "caller", "child"], false);
        grandchild.launched_with_vibe = has_vibe_launch_marker(&grandchild_launch.0);
        store::save_session_to(&test_store.sessions_dir, &grandchild)
            .expect("grandchild should save");
        let grandchild_status = with_session_env(cache_home, "grandchild", || {
            vibe::run(&VibeCommands::Status).is_ok()
        });

        let root_off =
            with_session_env(cache_home, "root", || vibe::run(&VibeCommands::Off).is_ok());
        let caller_status_after_off = with_session_env(cache_home, "caller", || {
            vibe::run(&VibeCommands::Status).is_ok()
        });
        let child_status_after_off = with_session_env(cache_home, "child", || {
            vibe::run(&VibeCommands::Status).is_ok()
        });
        let grandchild_status_after_off = with_session_env(cache_home, "grandchild", || {
            vibe::run(&VibeCommands::Status).is_ok()
        });
        let saved_vibe_flags = ["child", "grandchild"].map(|session_id| {
            store::load_session_from(&test_store.sessions_dir, session_id)
                .expect("session should load")
                .map(|saved| (saved.vibe_enabled, saved.launched_with_vibe))
        });

        let actual = (
            caller_status,
            child_launch,
            child_status,
            grandchild_launch,
            grandchild_status,
            root_off,
            caller_status_after_off,
            child_status_after_off,
            grandchild_status_after_off,
            saved_vibe_flags,
        );

        assert_eq!(
            actual,
            (
                true,
                expected_inherited_launch_inputs("root,caller"),
                true,
                expected_inherited_launch_inputs("root,caller,child"),
                true,
                true,
                false,
                false,
                false,
                [Some((false, true)), Some((false, true))],
            ),
        );
    }

    #[test]
    fn unavailable_vibe_state_does_not_block_an_ordinary_launch() {
        let common = CommonNewArgs {
            watch_web_launch_id: None,
            watch_web_directory: None,
            prompt: None,
            child_launch: None,
            label: None,
            kind: None,
            type_name: None,
            model: None,
            parent_session_id: None,
            repo: None,
            engine: None,
            reasoning_effort: None,
        };
        let actual = temp_env::with_vars(
            [
                ("ARMYKNIFE_SESSION_ID", None::<&str>),
                ("CLAUDE_CODE_SESSION_ID", None::<&str>),
                ("CODEX_SESSION_ID", None::<&str>),
                ("CLAUDECODE", None::<&str>),
                ("TQ_SESSION_ID", None::<&str>),
            ],
            || {
                tmux_launch_inputs_with_vibe_check(&common, false, || {
                    Err(anyhow::anyhow!("session state unavailable"))
                })
            },
        )
        .expect("ordinary launch should continue without vibe state");

        assert_eq!(
            actual,
            (
                vec![(
                    EnvVars::session_child_launch_name().to_string(),
                    "allow".to_string(),
                )],
                false,
            ),
        );
    }

    fn launch_inputs_for_session(
        cache_home: &str,
        session_id: &str,
        common: &CommonNewArgs,
    ) -> Result<(Vec<(String, String)>, bool)> {
        with_session_env(cache_home, session_id, || {
            temp_env::with_vars(
                [
                    ("TQ_SESSION_ID", None::<&str>),
                    ("CLAUDECODE", None::<&str>),
                ],
                || tmux_launch_inputs(common, false),
            )
        })
    }

    fn with_session_env<T>(cache_home: &str, session_id: &str, f: impl FnOnce() -> T) -> T {
        temp_env::with_vars(
            [
                ("XDG_CACHE_HOME", Some(cache_home)),
                ("ARMYKNIFE_SESSION_ID", Some(session_id)),
                ("CODEX_SESSION_ID", None::<&str>),
            ],
            f,
        )
    }

    fn has_vibe_launch_marker(env_vars: &[(String, String)]) -> bool {
        env_vars
            .iter()
            .any(|(name, value)| name == EnvVars::session_vibe_launch_name() && value == "1")
    }

    fn expected_inherited_launch_inputs(ancestors: &str) -> (Vec<(String, String)>, bool) {
        (
            vec![
                (
                    EnvVars::session_child_launch_name().to_string(),
                    "allow".to_string(),
                ),
                (
                    EnvVars::session_vibe_launch_name().to_string(),
                    "1".to_string(),
                ),
                (
                    EnvVars::ancestor_session_ids_name().to_string(),
                    ancestors.to_string(),
                ),
            ],
            true,
        )
    }
}
