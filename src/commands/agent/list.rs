use std::io::{self, Write};

use anyhow::Result;
use chrono::Utc;
use clap::Args;

use super::session_status;
use super::session_title::title_display_name_or_dash as get_title_display_name;
use super::store;
#[cfg(test)]
use super::types::Engine;
use super::types::{DisplayStatus, Session, StatusColor};
use super::user_turn::next_user_turn;
use crate::infra::tmux::escape_format_value;
use crate::shared::config::{self, AgentConfig};
use crate::shared::table::{color, pad_or_truncate};

/// Column widths for fixed-width columns
const SESSION_WIDTH: usize = 16;
const WINDOW_WIDTH: usize = 12;
/// STATUS column: symbol (1-2) + space (1) + name (8) + space (1) = 11
const STATUS_WIDTH: usize = 11;
/// UPDATED column: "just now" (8) or "XXXd ago" (8) = 8
const UPDATED_WIDTH: usize = 8;
/// Minimum width for TITLE column
const MIN_TITLE_WIDTH: usize = 20;
/// Spaces between columns
const COLUMN_SPACES: usize = 5;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ListArgs {
    /// Output short status for tmux status bar
    #[arg(long)]
    pub tmux: bool,
}

/// Runs the list command.
/// Displays all Claude Code sessions in a formatted table.
pub fn run(args: &ListArgs) -> Result<()> {
    // Clean up stale sessions first
    store::cleanup_stale_sessions()?;

    let agent_config = config::load_config_or_default().agent;

    // Load all sessions
    let sessions = session_status::list_sessions_with_bg_run_status()?;

    if args.tmux {
        let mut stdout = io::stdout().lock();
        render_tmux_status(&mut stdout, &sessions, &agent_config)?;
        return Ok(());
    }

    let mut stdout = io::stdout().lock();
    let term_width = get_terminal_width();
    render_sessions(&mut stdout, &sessions, Utc::now(), term_width)?;

    Ok(())
}

/// Gets the terminal width, defaulting to 80 if unavailable.
fn get_terminal_width() -> usize {
    crossterm::terminal::size()
        .map(|(w, _)| w as usize)
        .unwrap_or(80)
}

/// Calculates the title column width based on terminal width.
fn calculate_title_width(term_width: usize) -> usize {
    let fixed_width = SESSION_WIDTH + WINDOW_WIDTH + STATUS_WIDTH + UPDATED_WIDTH + COLUMN_SPACES;
    if term_width > fixed_width + MIN_TITLE_WIDTH {
        term_width - fixed_width
    } else {
        MIN_TITLE_WIDTH
    }
}

/// Renders the highest-priority user action for the tmux status bar.
fn render_tmux_status<W: Write>(
    writer: &mut W,
    sessions: &[Session],
    agent_config: &AgentConfig,
) -> Result<()> {
    let Some(turn) = next_user_turn(sessions, agent_config) else {
        return Ok(());
    };

    write!(writer, "{}", turn.kind.symbol())?;
    if let Some(label) = turn.label {
        write!(
            writer,
            " #[fg=colour15,bg=colour1]{}#[default]",
            escape_tmux_status_text(label)
        )?;
    }
    if let Some(note) = turn.note {
        write!(writer, " {}", escape_tmux_status_text(note))?;
    }
    write!(
        writer,
        " ({})",
        escape_tmux_status_text(&get_session_display_name(turn.session))
    )?;

    Ok(())
}

fn escape_tmux_status_text(value: &str) -> String {
    escape_format_value(&value.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Renders sessions to the given writer.
/// Separated from run() to enable testing.
fn render_sessions<W: Write>(
    writer: &mut W,
    sessions: &[Session],
    now: chrono::DateTime<Utc>,
    term_width: usize,
) -> Result<()> {
    if sessions.is_empty() {
        writeln!(writer, "No active Claude Code sessions.")?;
        return Ok(());
    }

    let title_width = calculate_title_width(term_width);

    // Print header
    writeln!(
        writer,
        "{} {} {} {:<10} UPDATED",
        pad_or_truncate("TITLE", title_width),
        pad_or_truncate("SESSION", SESSION_WIDTH),
        pad_or_truncate("WINDOW", WINDOW_WIDTH),
        "STATUS"
    )?;

    // Print each session
    for session in sessions {
        render_session_row(writer, session, now, title_width)?;
    }

    Ok(())
}

/// Renders a single session row to the given writer.
fn render_session_row<W: Write>(
    writer: &mut W,
    session: &Session,
    now: chrono::DateTime<Utc>,
    title_width: usize,
) -> Result<()> {
    let title = get_title_display_name(session);
    let session_name = get_session_display_name(session);
    let window_name = get_window_display_name(session);
    let display_status = session.display_status();
    let status_display = format_status(display_status);
    let updated_display = format_relative_time(session.updated_at, now);

    writeln!(
        writer,
        "{} {} {} {} {} {}",
        pad_or_truncate(&title, title_width),
        pad_or_truncate(&session_name, SESSION_WIDTH),
        pad_or_truncate(&window_name, WINDOW_WIDTH),
        display_status.display_symbol(),
        status_display,
        updated_display
    )?;

    Ok(())
}

/// Gets the display name for a session.
/// Uses tmux session name if available, otherwise the last component of cwd.
fn get_session_display_name(session: &Session) -> String {
    if let Some(ref tmux_info) = session.tmux_info {
        return tmux_info.session_name.clone();
    }

    // Extract last component of cwd path
    session
        .cwd
        .file_name()
        .and_then(|n| n.to_str())
        .map(String::from)
        .unwrap_or_else(|| session.cwd.display().to_string())
}

/// Gets the display name for the window.
/// Uses tmux window name if available, otherwise "-".
fn get_window_display_name(session: &Session) -> String {
    session
        .tmux_info
        .as_ref()
        .map(|info| info.window_name.clone())
        .unwrap_or_else(|| "-".to_string())
}

/// Formats the status with color codes.
/// Padding is applied inside color codes to ensure correct column alignment.
fn format_status(status: DisplayStatus) -> String {
    let name = status.display_name();

    // Apply padding inside ANSI codes to avoid column misalignment
    let col = match status.color() {
        StatusColor::Green => color::GREEN,
        StatusColor::Yellow => color::YELLOW,
        StatusColor::Cyan => color::CYAN,
        StatusColor::Red => color::RED,
        StatusColor::Gray => color::GRAY,
        StatusColor::Dim => color::DIM,
    };
    format!("{col}{name:<8}{}", color::RESET)
}

/// Formats a datetime as a relative time string from a given reference time.
fn format_relative_time(dt: chrono::DateTime<Utc>, now: chrono::DateTime<Utc>) -> String {
    let duration = now.signed_duration_since(dt);

    let seconds = duration.num_seconds();
    if seconds < 0 {
        return "just now".to_string();
    }

    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;

    if seconds < 60 {
        "just now".to_string()
    } else if minutes < 60 {
        format!("{minutes}m ago")
    } else if hours < 24 {
        format!("{hours}h ago")
    } else {
        format!("{days}d ago")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{AgentStatus, SessionStatus, TmuxInfo};
    use crate::shared::config::test_support::agent_config;
    use chrono::Duration;
    use indoc::indoc;
    use rstest::rstest;
    use std::path::PathBuf;

    fn create_test_session() -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "test-123".to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/home/user/projects/myproject"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Running,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: std::collections::BTreeSet::new(),
            pending_agent_task_ids: std::collections::BTreeSet::new(),
            pending_permission_agent_ids: std::collections::BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            agent_status: None,
            agent_status_clear_pending: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[test]
    fn test_get_session_display_name_without_tmux() {
        let session = create_test_session();
        assert_eq!(get_session_display_name(&session), "myproject");
    }

    #[test]
    fn test_get_session_display_name_with_tmux() {
        let mut session = create_test_session();
        session.tmux_info = Some(TmuxInfo {
            session_name: "work".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%0".to_string(),
            socket_path: None,
        });
        assert_eq!(get_session_display_name(&session), "work");
    }

    #[test]
    fn test_get_window_display_name_without_tmux() {
        let session = create_test_session();
        assert_eq!(get_window_display_name(&session), "-");
    }

    #[test]
    fn test_get_window_display_name_with_tmux() {
        let mut session = create_test_session();
        session.tmux_info = Some(TmuxInfo {
            session_name: "work".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%0".to_string(),
            socket_path: None,
        });
        assert_eq!(get_window_display_name(&session), "editor");
    }

    #[rstest]
    #[case::just_now(0, "just now")]
    #[case::seconds(30, "just now")]
    #[case::one_minute(60, "1m ago")]
    #[case::minutes(120, "2m ago")]
    #[case::one_hour(3600, "1h ago")]
    #[case::hours(7200, "2h ago")]
    #[case::one_day(86400, "1d ago")]
    #[case::days(172800, "2d ago")]
    fn test_format_relative_time(#[case] seconds_ago: i64, #[case] expected: &str) {
        let now = Utc::now();
        let dt = now - Duration::seconds(seconds_ago);
        assert_eq!(format_relative_time(dt, now), expected);
    }

    #[rstest]
    #[case::running(DisplayStatus::Running, "●")]
    #[case::waiting_input(DisplayStatus::WaitingInput, "◐")]
    #[case::stopped(DisplayStatus::Stopped, "○")]
    #[case::failed(DisplayStatus::Failed, "✗")]
    fn test_status_display_symbol(#[case] status: DisplayStatus, #[case] expected: &str) {
        assert_eq!(status.display_symbol(), expected);
    }

    #[rstest]
    #[case::running(SessionStatus::Running, "running")]
    #[case::waiting_input(SessionStatus::WaitingInput, "waiting")]
    #[case::stopped(SessionStatus::Stopped, "stopped")]
    #[case::failed(SessionStatus::Failed, "failed")]
    fn test_status_display_name(#[case] status: SessionStatus, #[case] expected: &str) {
        assert_eq!(status.display_name(), expected);
    }

    /// Test terminal width that results in TITLE width of 30
    const TEST_TERM_WIDTH: usize = 82;

    #[test]
    fn test_render_sessions_empty() {
        let mut output = Vec::new();
        render_sessions(&mut output, &[], Utc::now(), TEST_TERM_WIDTH)
            .expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        assert_eq!(result, "No active Claude Code sessions.\n");
    }

    #[test]
    fn test_render_sessions_single_without_tmux() {
        let now = Utc::now();
        let mut session = create_test_session();
        session.updated_at = now;

        let mut output = Vec::new();
        render_sessions(&mut output, &[session], now, TEST_TERM_WIDTH)
            .expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        assert_eq!(
            result,
            indoc! {"
                TITLE                          SESSION          WINDOW       STATUS     UPDATED
                -                              myproject        -            ● \x1b[32mrunning \x1b[0m just now
            "}
        );
    }

    #[test]
    fn test_render_sessions_single_with_tmux() {
        let now = Utc::now();
        let mut session = create_test_session();
        session.updated_at = now;
        session.tmux_info = Some(TmuxInfo {
            session_name: "dev".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%0".to_string(),
            socket_path: None,
        });

        let mut output = Vec::new();
        render_sessions(&mut output, &[session], now, TEST_TERM_WIDTH)
            .expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        assert_eq!(
            result,
            indoc! {"
                TITLE                          SESSION          WINDOW       STATUS     UPDATED
                -                              dev              editor       ● \x1b[32mrunning \x1b[0m just now
            "}
        );
    }

    #[test]
    fn test_render_sessions_multiple_statuses() {
        let now = Utc::now();
        let sessions = vec![
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "s1".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/project/running"),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status: SessionStatus::Running,
                created_at: now,
                updated_at: now,
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::new(),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            },
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "s2".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/project/waiting"),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status: SessionStatus::WaitingInput,
                created_at: now,
                updated_at: now,
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::new(),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            },
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "s3".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/project/stopped"),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status: SessionStatus::Stopped,
                created_at: now,
                updated_at: now,
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::new(),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            },
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "s4".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/project/background"),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status: SessionStatus::Stopped,
                created_at: now,
                updated_at: now,
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::from(["bg-1".to_string()]),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            },
        ];

        let mut output = Vec::new();
        render_sessions(&mut output, &sessions, now, TEST_TERM_WIDTH)
            .expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        // Title is fetched from Claude Code's .jsonl, returns "-" for test paths
        assert_eq!(
            result,
            indoc! {"
                TITLE                          SESSION          WINDOW       STATUS     UPDATED
                -                              running          -            ● \x1b[32mrunning \x1b[0m just now
                -                              waiting          -            ◐ \x1b[33mwaiting \x1b[0m just now
                -                              stopped          -            ✱ \x1b[90mstopped \x1b[0m just now
                -                              background       -            ◎ \x1b[36mbg      \x1b[0m just now
            "}
        );
    }

    #[test]
    fn test_render_sessions_truncates_long_names() {
        let now = Utc::now();
        let mut session = create_test_session();
        session.updated_at = now;
        session.tmux_info = Some(TmuxInfo {
            session_name: "this-is-a-very-long-session-name".to_string(),
            window_name: "also-a-very-long-window-name".to_string(),
            window_index: 0,
            pane_id: "%0".to_string(),
            socket_path: None,
        });

        let mut output = Vec::new();
        render_sessions(&mut output, &[session], now, TEST_TERM_WIDTH)
            .expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        // Title returns "-" (no .jsonl), session/window names are truncated
        assert_eq!(
            result,
            indoc! {"
                TITLE                          SESSION          WINDOW       STATUS     UPDATED
                -                              this-is-a-ver... also-a-ve... ● \x1b[32mrunning \x1b[0m just now
            "}
        );
    }

    #[test]
    fn test_render_sessions_relative_time() {
        let now = Utc::now();
        let mut session = create_test_session();
        session.updated_at = now - Duration::hours(2);

        let mut output = Vec::new();
        render_sessions(&mut output, &[session], now, TEST_TERM_WIDTH)
            .expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        assert_eq!(
            result,
            indoc! {"
                TITLE                          SESSION          WINDOW       STATUS     UPDATED
                -                              myproject        -            ● \x1b[32mrunning \x1b[0m 2h ago
            "}
        );
    }

    #[test]
    fn test_get_title_display_name_without_sessions_index() {
        // When .jsonl doesn't exist, returns "-"
        let session = create_test_session();
        assert_eq!(get_title_display_name(&session), "-");
    }

    // =========================================================================
    // tmux status output tests
    // =========================================================================

    #[test]
    fn test_render_tmux_status_empty() {
        let mut output = Vec::new();
        render_tmux_status(&mut output, &[], &AgentConfig::default())
            .expect("render should succeed");
        assert_eq!(String::from_utf8(output).expect("valid utf8"), "");
    }

    fn render_tmux_status_to_string(sessions: &[Session], agent_config: &AgentConfig) -> String {
        let mut output = Vec::new();
        render_tmux_status(&mut output, sessions, agent_config).expect("render should succeed");
        String::from_utf8(output).expect("valid utf8")
    }

    #[rstest]
    fn test_render_tmux_status_empty_when_no_action_is_available(agent_config: AgentConfig) {
        let mut waiting_without_reason = create_test_session();
        waiting_without_reason.status = SessionStatus::WaitingInput;
        let mut waiting_for_other_work = create_test_session();
        waiting_for_other_work.agent_status = Some(AgentStatus {
            kind: "awaiting_build".to_string(),
            note: "waiting for a build".to_string(),
            set_at: None,
            wait: None,
        });
        let mut done = create_test_session();
        done.agent_status = Some(AgentStatus {
            kind: "finished_work".to_string(),
            note: "work is complete".to_string(),
            set_at: None,
            wait: None,
        });

        assert_eq!(
            render_tmux_status_to_string(
                &[
                    Session {
                        status: SessionStatus::Running,
                        ..create_test_session()
                    },
                    waiting_without_reason,
                    waiting_for_other_work,
                    done,
                    create_test_session(),
                ],
                &agent_config
            ),
            ""
        );
    }

    #[rstest]
    fn test_render_tmux_status_escapes_configured_name_and_note(mut agent_config: AgentConfig) {
        let kind = "needs#[fg=red]";
        agent_config.statuses.insert(
            kind.to_string(),
            crate::shared::config::AgentStatusConfig {
                state: crate::shared::config::AgentStatusState::User,
            },
        );
        let mut session = create_test_session();
        session.status = SessionStatus::Stopped;
        session.agent_status = Some(AgentStatus {
            kind: kind.to_string(),
            note: indoc! {"
                #[fg=red]
                choose a direction"
            }
            .to_string(),
            set_at: None,
            wait: None,
        });

        assert_eq!(
            render_tmux_status_to_string(&[session], &agent_config),
            "◐ #[fg=colour15,bg=colour1]needs##[fg=red]#[default] ##[fg=red] choose a direction (myproject)"
        );
    }

    #[rstest]
    fn test_render_tmux_status_labels_automatic_waits(agent_config: AgentConfig) {
        let mut body = create_test_session();
        body.status = SessionStatus::Stopped;
        body.pending_bg_task_ids.insert("review-task".to_string());
        body.pending_human_review_ids.insert(format!(
            "{}review-marker",
            crate::shared::human_in_the_loop::PR_DRAFT_REVIEW_MARKER
        ));
        let mut permission = create_test_session();
        permission.status = SessionStatus::WaitingInput;
        permission
            .pending_permission_agent_ids
            .insert("agent".to_string());
        permission.current_tool = Some("Bash(run review)".to_string());
        let mut ask = create_test_session();
        ask.status = SessionStatus::Running;
        ask.current_tool = Some("AskUserQuestion".to_string());
        ask.current_tool_name = Some("AskUserQuestion".to_string());

        assert_eq!(
            [body, permission, ask]
                .iter()
                .map(|session| {
                    render_tmux_status_to_string(std::slice::from_ref(session), &agent_config)
                })
                .collect::<Vec<_>>(),
            vec![
                "◐ #[fg=colour15,bg=colour1]body#[default] (myproject)",
                "◐ #[fg=colour15,bg=colour1]allow#[default] Bash(run review) (myproject)",
                "◐ #[fg=colour15,bg=colour1]ask#[default] (myproject)",
            ]
        );
    }

    #[rstest]
    fn test_render_tmux_status_does_not_show_done(agent_config: AgentConfig) {
        let mut done = create_test_session();
        done.status = SessionStatus::Stopped;
        done.agent_status = Some(AgentStatus {
            kind: "finished_work".to_string(),
            note: "work is complete".to_string(),
            set_at: None,
            wait: None,
        });

        assert_eq!(render_tmux_status_to_string(&[done], &agent_config), "");
    }

    // =========================================================================
    // Integration tests for terminal width adaptation
    // =========================================================================

    #[test]
    fn test_calculate_title_width_wide_terminal() {
        // Wide terminal (120 chars) should give more space to TITLE
        // fixed_width = 16 + 12 + 11 + 8 + 5 = 52
        // title_width = 120 - 52 = 68
        assert_eq!(calculate_title_width(120), 68);
    }

    #[test]
    fn test_calculate_title_width_narrow_terminal() {
        // Narrow terminal should use minimum TITLE width
        // fixed_width = 52, min_title = 20
        // If term_width <= 72, use minimum
        assert_eq!(calculate_title_width(60), MIN_TITLE_WIDTH);
        assert_eq!(calculate_title_width(72), MIN_TITLE_WIDTH);
    }

    #[test]
    fn test_render_sessions_wide_terminal() {
        // Wide terminal (100 chars) - TITLE width = 100 - 52 = 48
        let now = Utc::now();
        let mut session = create_test_session();
        session.updated_at = now;
        session.tmux_info = Some(TmuxInfo {
            session_name: "dev".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%0".to_string(),
            socket_path: None,
        });

        let mut output = Vec::new();
        render_sessions(&mut output, &[session], now, 100).expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        // TITLE width = 48, SESSION = 16, WINDOW = 12
        assert_eq!(
            result,
            indoc! {"
                TITLE                                            SESSION          WINDOW       STATUS     UPDATED
                -                                                dev              editor       ● \x1b[32mrunning \x1b[0m just now
            "}
        );
    }

    #[test]
    fn test_render_sessions_narrow_terminal() {
        // Narrow terminal (60 chars) - uses MIN_TITLE_WIDTH (20)
        let now = Utc::now();
        let mut session = create_test_session();
        session.updated_at = now;
        session.tmux_info = Some(TmuxInfo {
            session_name: "dev".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%0".to_string(),
            socket_path: None,
        });

        let mut output = Vec::new();
        render_sessions(&mut output, &[session], now, 60).expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        // TITLE width = 20 (minimum)
        assert_eq!(
            result,
            indoc! {"
                TITLE                SESSION          WINDOW       STATUS     UPDATED
                -                    dev              editor       ● \x1b[32mrunning \x1b[0m just now
            "}
        );
    }

    #[test]
    fn test_render_sessions_full_output_with_all_statuses() {
        let now = Utc::now();
        let sessions = vec![
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "s1".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/home/user/webapp"),
                transcript_path: None,
                tty: None,
                tmux_info: Some(TmuxInfo {
                    session_name: "webapp".to_string(),
                    window_name: "dev".to_string(),
                    window_index: 0,
                    pane_id: "%0".to_string(),
                    socket_path: None,
                }),
                status: SessionStatus::Running,
                created_at: now,
                updated_at: now,
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::new(),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            },
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "s2".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/home/user/api"),
                transcript_path: None,
                tty: None,
                tmux_info: Some(TmuxInfo {
                    session_name: "api".to_string(),
                    window_name: "test".to_string(),
                    window_index: 1,
                    pane_id: "%1".to_string(),
                    socket_path: None,
                }),
                status: SessionStatus::WaitingInput,
                created_at: now,
                updated_at: now - Duration::minutes(5),
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::new(),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            },
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "s3".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/home/user/docs"),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status: SessionStatus::Stopped,
                created_at: now,
                updated_at: now - Duration::hours(1),
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::new(),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            },
        ];

        let mut output = Vec::new();
        render_sessions(&mut output, &sessions, now, TEST_TERM_WIDTH)
            .expect("render should succeed");

        let result = String::from_utf8(output).expect("valid utf8");
        assert_eq!(
            result,
            indoc! {"
                TITLE                          SESSION          WINDOW       STATUS     UPDATED
                -                              webapp           dev          ● \x1b[32mrunning \x1b[0m just now
                -                              api              test         ◐ \x1b[33mwaiting \x1b[0m 5m ago
                -                              docs             -            ✱ \x1b[90mstopped \x1b[0m 1h ago
            "}
        );
    }
}
