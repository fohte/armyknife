use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use anyhow::Error;
use lazy_regex::{Lazy, Regex, lazy_regex};
use serde::Serialize;

const MAX_FINGERPRINT_SIZE: usize = 1024;
const PANIC_EXIT_CODE: i32 = 101;

mod storage;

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
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum JournalEvent {
    Start,
    Finish,
    Handoff,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum JournalResult {
    Ok,
    Error,
    Panic,
    Usage,
    Exit,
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
    };

    let Ok(mut active_run) = active_run.lock() else {
        return;
    };
    if active_run.is_some() {
        return;
    }

    if storage::append_entry(
        &metadata.journal_path,
        &storage::entry(&metadata, JournalEvent::Start, None, None, None, None),
    ) {
        *active_run = Some(metadata);
    }
}

/// Records a successful command exit if a release run was started.
pub fn finish_success() {
    finish_with_active(JournalResult::Ok, None, false, 0, true);
}

/// Records an error command exit if a release run was started.
pub fn finish_error(error: &Error) {
    finish_with_error(error, 1);
}

/// Preserves a dedicated process exit code alongside its error details.
pub fn finish_error_with_exit_code(error: &Error, code: i32) {
    finish_with_error(error, code);
}

/// Records a panic command exit if a release run was started.
pub fn finish_panic(message: &str) {
    finish_with_active(
        JournalResult::Panic,
        Some(message.to_owned()),
        false,
        PANIC_EXIT_CODE,
        true,
    );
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

fn finish_with_error(error: &Error, exit_code: i32) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_error_with_state(active_run, error, exit_code);
}

fn finish_with_active(
    result: JournalResult,
    error: Option<String>,
    is_network_error: bool,
    exit_code: i32,
    consume: bool,
) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_with_state(
        active_run,
        result,
        error,
        is_network_error,
        exit_code,
        consume,
    );
}

fn finish_error_with_state(active_run: &Mutex<Option<RunMetadata>>, error: &Error, exit_code: i32) {
    finish_with_state(
        active_run,
        JournalResult::Error,
        Some(error.to_string()),
        is_network_error(error),
        exit_code,
        true,
    );
}

fn finish_exit_code_with_active(active_run: &Mutex<Option<RunMetadata>>, code: i32) {
    let result = if code == 0 {
        JournalResult::Ok
    } else {
        JournalResult::Exit
    };
    finish_with_state(active_run, result, None, false, code, true);
}

fn finish_usage_with_active(active_run: &Mutex<Option<RunMetadata>>, exit_code: i32) {
    finish_with_state(
        active_run,
        JournalResult::Usage,
        None,
        false,
        exit_code,
        true,
    );
}

fn record_exec_handoff_with_state(active_run: &Mutex<Option<RunMetadata>>) {
    let Ok(active_run) = active_run.lock() else {
        return;
    };
    let Some(metadata) = active_run.as_ref() else {
        return;
    };
    storage::append_entry(
        &metadata.journal_path,
        &storage::entry(
            &metadata,
            JournalEvent::Handoff,
            None,
            None,
            None,
            Some(false),
        ),
    );
}

fn finish_with_state(
    active_run: &Mutex<Option<RunMetadata>>,
    result: JournalResult,
    error: Option<String>,
    is_network_error: bool,
    exit_code: i32,
    consume: bool,
) {
    let Ok(mut active_run) = active_run.lock() else {
        return;
    };
    let metadata = if consume {
        active_run.take()
    } else {
        active_run.as_ref().cloned()
    };
    let Some(metadata) = metadata else {
        return;
    };

    let fingerprint = error.map(|message| error_fingerprint(&message));
    storage::append_entry(
        &metadata.journal_path,
        &storage::entry(
            &metadata,
            JournalEvent::Finish,
            Some(result),
            Some(exit_code),
            fingerprint,
            Some(is_network_error),
        ),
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
    use std::sync::Mutex;

    use anyhow::Context;
    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::{
        JournalResult, PANIC_EXIT_CODE, error_fingerprint, finish_error_with_state,
        finish_exit_code_with_active, finish_usage_with_active, finish_with_state,
        is_network_error, record_exec_handoff_with_state, start_with_config,
    };

    #[fixture]
    fn tempdir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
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
    fn appends_start_and_finish_as_jsonl_entries(tempdir: TempDir) {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, "sample inspect", true, Some(state_dir.clone()));
        let error = anyhow::anyhow!("request failed 404 at /example/cache");
        finish_error_with_state(&active_run, &error, 1);

        let actual = journal_entries(&state_dir);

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
                }),
            ],
        );
    }

    #[rstest]
    fn records_ansi_heavy_errors_with_a_bounded_fingerprint(tempdir: TempDir) {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, "sample inspect", true, Some(state_dir.clone()));
        let message = format!("failure {}", "\u{1b}[m".repeat(800));
        let error = anyhow::anyhow!(message);
        finish_error_with_state(&active_run, &error, 1);

        assert_eq!(
            journal_entries(&state_dir),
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
                }),
            ],
        );
    }

    #[rstest]
    fn records_panics_with_their_process_exit_code(tempdir: TempDir) {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, "sample inspect", true, Some(state_dir.clone()));
        finish_with_state(
            &active_run,
            JournalResult::Panic,
            Some("sample panic".to_owned()),
            false,
            PANIC_EXIT_CODE,
            true,
        );

        assert_eq!(
            journal_entries(&state_dir),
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
        finish_error_with_state(&active_run, &error, 1);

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
                }),
            ],
        );
    }
}
