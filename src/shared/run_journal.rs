use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::Error;
use lazy_regex::{Lazy, Regex, lazy_regex};
use serde::{Deserialize, Serialize};

const MAX_FINGERPRINT_SIZE: usize = 1024;
const PANIC_EXIT_CODE: i32 = 101;

mod signals;
mod storage;

#[cfg(unix)]
pub(crate) use signals::should_register_unix_signal_handler;
pub use signals::{
    clear_watch_web_signal_handlers_ready, install_signal_handlers,
    mark_watch_web_signal_handler_ready, restore_default_signal_handlers,
};

static ACTIVE_RUN: OnceLock<Mutex<Option<RunMetadata>>> = OnceLock::new();
static DOUBLE_QUOTED_RE: Lazy<Regex> = lazy_regex!(r#""(?:\\.|[^"\\])*""#);
static SINGLE_QUOTED_RE: Lazy<Regex> = lazy_regex!(r#"'[^']*'"#);
static ANSI_COLOR_RE: Lazy<Regex> = lazy_regex!(r"\x1b\[[0-9;]*m");
static URL_RE: Lazy<Regex> = lazy_regex!(r"(?i)https?://[^\s,;()<>]+");
static UUID_RE: Lazy<Regex> =
    lazy_regex!(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b");
static UNIX_PATH_RE: Lazy<Regex> = lazy_regex!(r"(^|[\s(=:])/(?:[^/\s,;:()]+/)*[^/\s,;:()]*");
static WINDOWS_PATH_RE: Lazy<Regex> = lazy_regex!(r"(^|[\s(=:])[A-Za-z]:\\[^\s,;:()]+");
static NUMBER_RE: Lazy<Regex> = lazy_regex!(r"\b\d+\b");

#[derive(Clone)]
struct RunMetadata {
    command: String,
    version: String,
    journal_path: PathBuf,
    process_start_time: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalEvent {
    Start,
    Finish,
    Handoff,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JournalResult {
    Ok,
    Error,
    Panic,
    Usage,
    Exit,
    Signal,
}

/// Returns whether a command is watched for hangs and its errors can roll back an update.
pub fn is_short_lived_command(command: &str) -> bool {
    matches!(
        command,
        "agent attribution commit-msg"
            | "agent attribution pre-tool-use"
            | "agent attribution prepare-commit-msg"
            | "agent attribution reference-transaction"
            | "agent bg reminder-hook"
            | "agent current"
            | "agent hook"
            | "completions"
    )
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RunJournalEntry {
    pub schema_version: u8,
    pub event: JournalEvent,
    pub pid: u32,
    pub version: String,
    pub command: String,
    pub timestamp_ms: u128,
    pub result: Option<JournalResult>,
    pub exit_code: Option<i32>,
    pub error_fingerprint: Option<String>,
    pub is_network_error: Option<bool>,
    pub signal: Option<i32>,
    #[serde(default)]
    pub process_start_time: Option<String>,
}

/// Reads supported records written by one armyknife version.
pub(crate) fn read_version(
    path: impl AsRef<std::path::Path>,
    version: &str,
) -> anyhow::Result<Vec<RunJournalEntry>> {
    storage::read_entries(path.as_ref(), version)
}

/// Reads active-version records and late previous-version records needed for rollback judgment.
pub(crate) fn read_rollback_entries(
    path: impl AsRef<std::path::Path>,
    active_version: &str,
    previous_version: &str,
    after_timestamp_ms: u128,
) -> anyhow::Result<Vec<RunJournalEntry>> {
    storage::read_rollback_entries(
        path.as_ref(),
        active_version,
        previous_version,
        after_timestamp_ms,
    )
}

/// Starts recording a release build's command run. Journal failures never affect the command.
pub fn start(command: &str) {
    let active_run = ACTIVE_RUN.get_or_init(|| Mutex::new(None));
    start_with_config(
        active_run,
        command,
        crate::shared::dirs::is_release_build(),
        crate::shared::dirs::armyknife_state_dir(),
    );
}

fn start_with_config(
    active_run: &Mutex<Option<RunMetadata>>,
    command: &str,
    release_build: bool,
    state_dir: Option<PathBuf>,
) {
    if !release_build {
        return;
    }

    let Some(state_dir) = state_dir else {
        return;
    };
    let journal_path = state_dir.join("run-journal.jsonl");
    let metadata = RunMetadata {
        command: command.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        journal_path,
        process_start_time: crate::infra::process::process_start_time(std::process::id()),
    };

    let Ok(mut active_run) = active_run.lock() else {
        return;
    };
    if active_run.is_some() {
        return;
    }

    if storage::append_entry(
        &metadata.journal_path,
        &storage::entry(&metadata, JournalEvent::Start, None, None, None, None, None),
    ) {
        *active_run = Some(metadata);
    } else {
        warn_failed_append(&metadata.journal_path, JournalEvent::Start);
    }
}

/// Records a successful command exit if a release run was started.
pub fn finish_success() {
    finish_with_active(JournalResult::Ok, None, false, 0);
}

/// Records a command error according to whether the command can roll back an update.
pub fn finish_command_error(command: &str, error: &Error) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_command_error_with_state(active_run, command, error);
}

/// Records an error with its dedicated exit code using the active command's classification.
pub fn finish_error_with_exit_code(error: &Error, code: i32) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    let command = active_run
        .lock()
        .ok()
        .and_then(|active_run| active_run.as_ref().map(|run| run.command.clone()));
    let Some(command) = command else {
        return;
    };
    finish_command_error_with_exit_code_with_state(active_run, &command, error, code);
}

/// Records a panic command exit if a release run was started.
pub fn finish_panic(message: &str) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_panic_with_state(active_run, message);
}

/// Records an intentional process exit before `std::process::exit` skips destructors.
pub fn finish_exit_code(code: i32) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_exit_code_with_active(active_run, code);
}

/// Records an exec handoff because exec replaces the process before main can record completion.
pub fn record_exec_handoff() {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    record_exec_handoff_with_state(active_run);
}

/// Keeps invalid CLI input separate from command failures during rollback analysis.
pub fn finish_usage(exit_code: i32) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_usage_with_active(active_run, exit_code);
}

/// Records a signal that restores the default process termination action.
pub fn finish_signal(signal: i32) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_signal_with_state(active_run, signal, false);
}

/// Records a signal handled by an existing graceful-shutdown path.
pub fn finish_graceful_signal(signal: i32) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_signal_with_state(active_run, signal, true);
}

fn finish_command_error_with_state(
    active_run: &Mutex<Option<RunMetadata>>,
    command: &str,
    error: &Error,
) {
    finish_command_error_with_exit_code_with_state(active_run, command, error, 1);
}

fn finish_command_error_with_exit_code_with_state(
    active_run: &Mutex<Option<RunMetadata>>,
    command: &str,
    error: &Error,
    exit_code: i32,
) {
    let result = if is_short_lived_command(command) {
        JournalResult::Error
    } else {
        JournalResult::Exit
    };
    finish_error_result_with_state(active_run, error, exit_code, result);
}

fn finish_with_active(
    result: JournalResult,
    error: Option<String>,
    is_network_error: bool,
    exit_code: i32,
) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_with_state(active_run, result, error, is_network_error, exit_code, None);
}

fn finish_panic_with_state(active_run: &Mutex<Option<RunMetadata>>, message: &str) {
    finish_with_state(
        active_run,
        JournalResult::Panic,
        Some(message.to_owned()),
        false,
        PANIC_EXIT_CODE,
        None,
    );
}

fn finish_error_result_with_state(
    active_run: &Mutex<Option<RunMetadata>>,
    error: &Error,
    exit_code: i32,
    result: JournalResult,
) {
    finish_with_state(
        active_run,
        result,
        Some(error.to_string()),
        is_network_error(error),
        exit_code,
        None,
    );
}

fn finish_exit_code_with_active(active_run: &Mutex<Option<RunMetadata>>, code: i32) {
    let result = if code == 0 {
        JournalResult::Ok
    } else {
        JournalResult::Exit
    };
    finish_with_state(active_run, result, None, false, code, None);
}

fn finish_usage_with_active(active_run: &Mutex<Option<RunMetadata>>, exit_code: i32) {
    finish_with_state(
        active_run,
        JournalResult::Usage,
        None,
        false,
        exit_code,
        None,
    );
}

fn record_exec_handoff_with_state(active_run: &Mutex<Option<RunMetadata>>) {
    let Ok(active_run) = active_run.lock() else {
        return;
    };
    let Some(metadata) = active_run.as_ref() else {
        return;
    };
    if !storage::append_entry(
        &metadata.journal_path,
        &storage::entry(
            metadata,
            JournalEvent::Handoff,
            None,
            None,
            None,
            Some(false),
            None,
        ),
    ) {
        warn_failed_append(&metadata.journal_path, JournalEvent::Handoff);
    }
}

fn finish_signal_with_state(active_run: &Mutex<Option<RunMetadata>>, signal: i32, graceful: bool) {
    let exit_code = if graceful {
        0
    } else {
        128_i32.saturating_add(signal)
    };
    finish_with_state(
        active_run,
        JournalResult::Signal,
        None,
        false,
        exit_code,
        Some(signal),
    );
}

fn finish_with_state(
    active_run: &Mutex<Option<RunMetadata>>,
    result: JournalResult,
    error: Option<String>,
    is_network_error: bool,
    exit_code: i32,
    signal: Option<i32>,
) {
    let Ok(mut active_run) = active_run.lock() else {
        return;
    };
    let metadata = active_run.take();
    let Some(metadata) = metadata else {
        return;
    };

    let fingerprint = error.map(|message| error_fingerprint(&message));
    let entry = storage::entry(
        &metadata,
        JournalEvent::Finish,
        Some(result),
        Some(exit_code),
        fingerprint,
        Some(is_network_error),
        signal,
    );
    let appended = if matches!(result, JournalResult::Signal) {
        storage::append_signal_entry(&metadata.journal_path, &entry)
    } else {
        storage::append_entry(&metadata.journal_path, &entry)
    };
    if !appended {
        warn_failed_append(&metadata.journal_path, JournalEvent::Finish);
    }
}

fn warn_failed_append(path: &Path, event: JournalEvent) {
    tracing::warn!(
        path = %path.display(),
        ?event,
        "failed to append run journal entry"
    );
}

fn error_fingerprint(message: &str) -> String {
    let normalized = ANSI_COLOR_RE.replace_all(message, "");
    let normalized = DOUBLE_QUOTED_RE.replace_all(&normalized, "<quoted>");
    let normalized = SINGLE_QUOTED_RE.replace_all(&normalized, "<quoted>");
    let normalized = URL_RE.replace_all(&normalized, "<url>");
    let normalized = UUID_RE.replace_all(&normalized, "<uuid>");
    let normalized = UNIX_PATH_RE.replace_all(&normalized, "$1<path>");
    let normalized = WINDOWS_PATH_RE.replace_all(&normalized, "$1<path>");
    let normalized = NUMBER_RE.replace_all(&normalized, "<number>");
    let normalized = normalized
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    truncate_utf8(&normalized, MAX_FINGERPRINT_SIZE)
}

fn truncate_utf8(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_owned();
    }
    let mut boundary = max_bytes;
    while !value.is_char_boundary(boundary) {
        boundary -= 1;
    }
    value[..boundary].to_owned()
}

fn is_network_error(error: &Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<reqwest::Error>()
            .is_some_and(|error| error.is_connect() || error.is_timeout() || error.is_dns())
            || cause
                .downcast_ref::<std::io::Error>()
                .is_some_and(is_network_io_error)
    })
}

fn is_network_io_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::ConnectionRefused
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::NotConnected
            | std::io::ErrorKind::AddrInUse
            | std::io::ErrorKind::AddrNotAvailable
            | std::io::ErrorKind::TimedOut
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Mutex;

    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::{
        JournalResult, PANIC_EXIT_CODE, RunMetadata, error_fingerprint,
        finish_command_error_with_exit_code_with_state, finish_command_error_with_state,
        finish_error_result_with_state, finish_exit_code_with_active, finish_panic_with_state,
        finish_signal_with_state, finish_usage_with_active, is_network_error,
        is_short_lived_command, read_version, record_exec_handoff_with_state, start_with_config,
    };
    use crate::shared::update::{
        FailureReason, PreviousVersionErrors, RollbackJudgment, RollbackTrigger, judge_rollback,
    };

    #[fixture]
    fn tempdir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    struct StartedRun {
        _tempdir: TempDir,
        state_dir: PathBuf,
        active_run: Mutex<Option<RunMetadata>>,
    }

    fn start_run(tempdir: TempDir, command: &str) -> StartedRun {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, command, true, Some(state_dir.clone()));
        StartedRun {
            _tempdir: tempdir,
            state_dir,
            active_run,
        }
    }

    #[fixture]
    fn started_run(tempdir: TempDir) -> StartedRun {
        start_run(tempdir, "sample inspect")
    }

    #[rstest]
    #[case::hook("agent hook", true)]
    #[case::reminder_hook("agent bg reminder-hook", true)]
    #[case::current_session("agent current", true)]
    #[case::attribution_pre_tool_use("agent attribution pre-tool-use", true)]
    #[case::attribution_commit_msg("agent attribution commit-msg", true)]
    #[case::attribution_prepare_commit_msg("agent attribution prepare-commit-msg", true)]
    #[case::attribution_reference_transaction("agent attribution reference-transaction", true)]
    #[case::completions("completions", true)]
    #[case::attribution_group("agent attribution", false)]
    #[case::agent_close("agent close", false)]
    #[case::config_get("config get", false)]
    #[case::codex_session("agent codex", false)]
    #[case::interactive_review("ai pr-draft review", false)]
    #[case::issue_review("gh issue-agent review", false)]
    #[case::pull_request_merge("gh pr-merge", false)]
    #[case::update("update", false)]
    #[case::resident_watch("agent watch", false)]
    #[case::unknown_command("unknown command", false)]
    fn classifies_commands_that_can_trigger_error_rollbacks(
        #[case] command: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(is_short_lived_command(command), expected);
    }

    fn journal_entries(state_dir: &std::path::Path) -> Vec<Value> {
        let mut entries = fs::read_to_string(state_dir.join("run-journal.jsonl"))
            .expect("journal should be readable")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("each row should be JSON"))
            .collect::<Vec<_>>();
        for entry in &mut entries {
            let entry = entry
                .as_object_mut()
                .expect("journal row should be an object");
            entry.insert("pid".to_owned(), json!(0));
            entry.insert("timestamp_ms".to_owned(), json!(0));
            entry.insert("version".to_owned(), json!("<version>"));
            if entry
                .get("process_start_time")
                .is_some_and(Value::is_string)
            {
                entry.insert(
                    "process_start_time".to_owned(),
                    json!("<process-start-time>"),
                );
            }
        }
        entries
    }

    #[rstest]
    #[case::numbers(
        "request failed with status 404",
        "request failed with status <number>"
    )]
    #[case::quoted_text("could not parse \"sample value\"", "could not parse <quoted>")]
    #[case::absolute_path("failed to open /example/cache/run.json", "failed to open <path>")]
    #[case::ansi_color("\u{1b}[31mrequest failed\u{1b}[0m", "request failed")]
    #[case::url(
        "failed to fetch https://api.example.test/repos/sample/project",
        "failed to fetch <url>"
    )]
    #[case::uuid("record 123e4567-e89b-12d3-a456-426614174000", "record <uuid>")]
    fn fingerprints_redact_volatile_error_details(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(error_fingerprint(input), expected);
    }

    #[test]
    fn fingerprints_match_messages_that_differ_only_by_volatile_details() {
        assert_eq!(
            error_fingerprint("failed for request 123 at /example/one"),
            error_fingerprint("failed for request 456 at /example/two"),
        );
    }

    #[test]
    fn fingerprints_match_urls_with_different_destinations() {
        assert_eq!(
            error_fingerprint("request failed at https://api.example.test/repos/alpha/tool"),
            error_fingerprint("request failed at https://mirror.example.test/repos/beta/cli"),
        );
    }

    #[rstest]
    #[case::connection_refused(std::io::ErrorKind::ConnectionRefused, true)]
    #[case::timeout(std::io::ErrorKind::TimedOut, true)]
    #[case::not_found(std::io::ErrorKind::NotFound, false)]
    fn classifies_network_errors_in_the_cause_chain(
        #[case] kind: std::io::ErrorKind,
        #[case] expected: bool,
    ) {
        let error = anyhow::anyhow!(std::io::Error::from(kind)).context("request failed");

        assert_eq!(is_network_error(&error), expected);
    }

    #[rstest]
    fn appends_start_and_finish_as_jsonl_entries(started_run: StartedRun) {
        let error = anyhow::anyhow!("request failed 404 at /example/cache");
        finish_error_result_with_state(&started_run.active_run, &error, 1, JournalResult::Error);

        let actual = journal_entries(&started_run.state_dir);

        assert_eq!(
            actual,
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": "error",
                    "exit_code": 1,
                    "error_fingerprint": "request failed <number> at <path>",
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[rstest]
    #[case::hook_error("agent hook", "error")]
    #[case::non_hook_error("agent close", "exit")]
    fn records_command_errors_with_their_rollback_classification(
        tempdir: TempDir,
        #[case] command: &str,
        #[case] expected_result: &str,
    ) {
        let started_run = start_run(tempdir, command);
        let error = anyhow::anyhow!("synthetic command failure");
        finish_command_error_with_state(&started_run.active_run, command, &error);

        assert_eq!(
            journal_entries(&started_run.state_dir),
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": command,
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": command,
                    "timestamp_ms": 0,
                    "result": expected_result,
                    "exit_code": 1,
                    "error_fingerprint": "synthetic command failure",
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[rstest]
    fn records_dedicated_exit_code_errors_with_the_command_classification(tempdir: TempDir) {
        let command = "fixture review";
        let started_run = start_run(tempdir, command);
        let error = anyhow::anyhow!("synthetic command failure");
        finish_command_error_with_exit_code_with_state(&started_run.active_run, command, &error, 7);

        assert_eq!(
            journal_entries(&started_run.state_dir),
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": command,
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": command,
                    "timestamp_ms": 0,
                    "result": "exit",
                    "exit_code": 7,
                    "error_fingerprint": "synthetic command failure",
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[rstest]
    #[case::non_hook_command("agent close", None)]
    #[case::hook_command("agent hook", Some(FailureReason::NewError))]
    fn judges_three_command_errors_through_the_journal_classification(
        tempdir: TempDir,
        #[case] command: &str,
        #[case] trigger_reason: Option<FailureReason>,
    ) {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        let error = anyhow::anyhow!("synthetic command failure");
        for _ in 0..3 {
            start_with_config(&active_run, command, true, Some(state_dir.clone()));
            finish_command_error_with_state(&active_run, command, &error);
        }

        let entries = read_version(
            state_dir.join("run-journal.jsonl"),
            env!("CARGO_PKG_VERSION"),
        )
        .expect("journal entries should be readable");
        let judgment = judge_rollback(
            env!("CARGO_PKG_VERSION"),
            &PreviousVersionErrors::default(),
            &entries,
            &[],
        );
        let expected = match trigger_reason {
            Some(reason) => RollbackJudgment {
                consecutive_failures: std::collections::BTreeMap::from([(command.to_owned(), 3)]),
                trigger: Some(RollbackTrigger {
                    command: command.to_owned(),
                    consecutive_failures: 3,
                    reason,
                    error_fingerprint: Some("synthetic command failure".to_owned()),
                }),
            },
            None => RollbackJudgment::default(),
        };

        assert_eq!(judgment, expected);
    }

    #[rstest]
    fn records_ansi_heavy_errors_with_a_bounded_fingerprint(started_run: StartedRun) {
        let message = format!("failure {}", "\u{1b}[m".repeat(800));
        let error = anyhow::anyhow!(message);
        finish_error_result_with_state(&started_run.active_run, &error, 1, JournalResult::Error);

        assert_eq!(
            journal_entries(&started_run.state_dir),
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": "error",
                    "exit_code": 1,
                    "error_fingerprint": "failure ",
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[rstest]
    #[case::success(0, "ok")]
    #[case::intentional_nonzero_exit(2, "exit")]
    fn records_process_exit_codes_separately_from_errors(
        tempdir: TempDir,
        #[case] exit_code: i32,
        #[case] expected_result: &str,
    ) {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, "sample exec", true, Some(state_dir.clone()));
        finish_exit_code_with_active(&active_run, exit_code);

        assert_eq!(
            journal_entries(&state_dir),
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample exec",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample exec",
                    "timestamp_ms": 0,
                    "result": expected_result,
                    "exit_code": exit_code,
                    "error_fingerprint": null,
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[rstest]
    fn records_panics_with_their_process_exit_code(started_run: StartedRun) {
        finish_panic_with_state(&started_run.active_run, "sample panic");

        assert_eq!(
            journal_entries(&started_run.state_dir),
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": "panic",
                    "exit_code": PANIC_EXIT_CODE,
                    "error_fingerprint": "sample panic",
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[rstest]
    fn records_exec_handoff_and_failed_exec_outcomes(tempdir: TempDir) {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, "sample exec", true, Some(state_dir.clone()));
        record_exec_handoff_with_state(&active_run);
        let error = anyhow::anyhow!("exec failed for /example/tool");
        finish_error_result_with_state(&active_run, &error, 1, JournalResult::Error);

        assert_eq!(
            journal_entries(&state_dir),
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample exec",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "handoff",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample exec",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample exec",
                    "timestamp_ms": 0,
                    "result": "error",
                    "exit_code": 1,
                    "error_fingerprint": "exec failed for <path>",
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[rstest]
    fn records_cli_usage_separately_from_command_errors(tempdir: TempDir) {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, "cli-parse", true, Some(state_dir.clone()));
        finish_usage_with_active(&active_run, 2);

        let actual = journal_entries(&state_dir);

        assert_eq!(
            actual,
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": "cli-parse",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": "cli-parse",
                    "timestamp_ms": 0,
                    "result": "usage",
                    "exit_code": 2,
                    "error_fingerprint": null,
                    "is_network_error": false,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::default_interrupt(libc::SIGINT, false, 128 + libc::SIGINT)]
    #[case::default_hangup(libc::SIGHUP, false, 128 + libc::SIGHUP)]
    #[case::default_termination(libc::SIGTERM, false, 128 + libc::SIGTERM)]
    #[case::graceful_shutdown(libc::SIGINT, true, 0)]
    fn records_signal_number_and_process_status(
        started_run: StartedRun,
        #[case] signal: i32,
        #[case] graceful: bool,
        #[case] exit_code: i32,
    ) {
        finish_signal_with_state(&started_run.active_run, signal, graceful);

        assert_eq!(
            journal_entries(&started_run.state_dir),
            vec![
                json!({
                    "schema_version": 1,
                    "event": "start",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": null,
                    "exit_code": null,
                    "error_fingerprint": null,
                    "is_network_error": null,
                    "signal": null,
                    "process_start_time": "<process-start-time>",
                }),
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 0,
                    "version": "<version>",
                    "command": "sample inspect",
                    "timestamp_ms": 0,
                    "result": "signal",
                    "exit_code": exit_code,
                    "error_fingerprint": null,
                    "is_network_error": false,
                    "signal": signal,
                    "process_start_time": "<process-start-time>",
                }),
            ],
        );
    }
}
