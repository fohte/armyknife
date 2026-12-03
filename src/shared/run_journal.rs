use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[cfg(unix)]
use futures_util::{StreamExt, stream};
#[cfg(unix)]
use std::sync::atomic::{AtomicU8, Ordering};

use anyhow::Error;
use lazy_regex::{Lazy, Regex, lazy_regex};
use serde::Serialize;

const MAX_FINGERPRINT_SIZE: usize = 1024;
const PANIC_EXIT_CODE: i32 = 101;

mod storage;

static ACTIVE_RUN: OnceLock<Mutex<Option<RunMetadata>>> = OnceLock::new();
#[cfg(unix)]
static WATCH_WEB_SIGNAL_READINESS: AtomicU8 = AtomicU8::new(0);
#[cfg(unix)]
const TERMINATION_SIGNALS: [TerminationSignal; 3] = [
    TerminationSignal::Interrupt,
    TerminationSignal::Terminate,
    TerminationSignal::Hangup,
];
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
    Signal,
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum TerminationSignal {
    Interrupt,
    Terminate,
    Hangup,
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum SignalDisposition {
    Ignored,
    Other,
}

#[cfg(unix)]
impl TerminationSignal {
    const fn number(self) -> i32 {
        match self {
            Self::Interrupt => signal_hook::consts::SIGINT,
            Self::Terminate => signal_hook::consts::SIGTERM,
            Self::Hangup => signal_hook::consts::SIGHUP,
        }
    }

    fn kind(self) -> tokio::signal::unix::SignalKind {
        match self {
            Self::Interrupt => tokio::signal::unix::SignalKind::interrupt(),
            Self::Terminate => tokio::signal::unix::SignalKind::terminate(),
            Self::Hangup => tokio::signal::unix::SignalKind::hangup(),
        }
    }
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

/// Records termination signals without replacing inherited ignore dispositions.
pub fn install_signal_handlers(watch_web: bool) {
    #[cfg(unix)]
    install_unix_signal_handlers(watch_web);

    #[cfg(not(unix))]
    let _ = watch_web;
}

/// Restores registered dispositions before Tokio waits for remaining blocking tasks during shutdown.
pub fn restore_default_signal_handlers() {
    #[cfg(unix)]
    restore_default_signal_handlers_with(read_signal_disposition, |signal, handler| {
        // SAFETY: SIG_DFL is the OS default action for these supported signals.
        unsafe { libc::signal(signal, handler) }
    });
}

#[cfg(unix)]
fn restore_default_signal_handlers_with(
    mut get_disposition: impl FnMut(i32) -> std::io::Result<SignalDisposition>,
    mut restore_default: impl FnMut(i32, libc::sighandler_t) -> libc::sighandler_t,
) {
    for signal in TERMINATION_SIGNALS {
        let signal_number = signal.number();
        if !should_register_signal_handler_with(signal_number, &mut get_disposition) {
            continue;
        }
        if restore_default(signal_number, libc::SIG_DFL) == libc::SIG_ERR {
            tracing::warn!(
                signal = signal_number,
                error = %std::io::Error::last_os_error(),
                "failed to restore default signal handler"
            );
        }
    }
}

#[cfg(unix)]
fn for_each_non_ignored_termination_signal(
    mut get_disposition: impl FnMut(i32) -> std::io::Result<SignalDisposition>,
    mut register: impl FnMut(TerminationSignal),
) {
    for signal in TERMINATION_SIGNALS {
        if should_register_signal_handler_with(signal.number(), &mut get_disposition) {
            register(signal);
        }
    }
}

#[cfg(unix)]
fn should_register_signal_handler_with(
    signal: i32,
    mut get_disposition: impl FnMut(i32) -> std::io::Result<SignalDisposition>,
) -> bool {
    match get_disposition(signal) {
        Ok(SignalDisposition::Ignored) => false,
        Ok(SignalDisposition::Other) => true,
        Err(error) => {
            tracing::warn!(signal, %error, "failed to inspect signal disposition");
            false
        }
    }
}

#[cfg(unix)]
fn read_signal_disposition(signal: i32) -> std::io::Result<SignalDisposition> {
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: A null `act` requests a read-only query, and `action` is a valid output pointer.
    let result = unsafe { libc::sigaction(signal, std::ptr::null(), action.as_mut_ptr()) };
    if result != 0 {
        return Err(std::io::Error::last_os_error());
    }

    // SAFETY: Successful `sigaction` initializes the old action output.
    let action = unsafe { action.assume_init() };
    Ok(if action.sa_sigaction == libc::SIG_IGN {
        SignalDisposition::Ignored
    } else {
        SignalDisposition::Other
    })
}

/// Avoids replacing an inherited ignore disposition in Watch Web's signal listener.
#[cfg(unix)]
pub(crate) fn should_register_unix_signal_handler(signal: i32) -> bool {
    should_register_signal_handler_with(signal, read_signal_disposition)
}

#[cfg(unix)]
fn install_unix_signal_handlers(watch_web: bool) {
    if !crate::shared::dirs::is_release_build() {
        return;
    }

    if watch_web {
        WATCH_WEB_SIGNAL_READINESS.store(0, Ordering::Release);
    }

    let mut signal_streams = Vec::new();
    for_each_non_ignored_termination_signal(read_signal_disposition, |termination_signal| {
        let Ok(signal_stream) = tokio::signal::unix::signal(termination_signal.kind()) else {
            return;
        };
        signal_streams.push(
            stream::unfold(signal_stream, move |mut signal_stream| async move {
                signal_stream
                    .recv()
                    .await
                    .map(|()| (termination_signal.number(), signal_stream))
            })
            .boxed(),
        );
    });
    if signal_streams.is_empty() {
        return;
    }

    let mut signals = stream::select_all(signal_streams);
    let _signal_task = tokio::spawn(async move {
        while let Some(signal) = signals.next().await {
            let readiness = WATCH_WEB_SIGNAL_READINESS.load(Ordering::Acquire);
            if should_reraise_signal(watch_web, readiness, signal) {
                finish_signal(signal);
                if signal_hook::low_level::emulate_default_handler(signal).is_err() {
                    std::process::exit(128_i32.saturating_add(signal));
                }
                return;
            }
        }
    });
}

#[cfg(unix)]
fn should_reraise_signal(watch_web: bool, readiness: u8, signal: i32) -> bool {
    if !watch_web {
        return true;
    }

    match signal {
        signal_hook::consts::SIGINT => readiness & 1 == 0,
        signal_hook::consts::SIGTERM => readiness & 2 == 0,
        _ => true,
    }
}

/// Lets the global recorder defer a signal to Watch Web's graceful-shutdown stream.
pub fn mark_watch_web_signal_handler_ready(signal: i32) {
    #[cfg(unix)]
    {
        let readiness_bit = match signal {
            signal_hook::consts::SIGINT => 1,
            signal_hook::consts::SIGTERM => 2,
            _ => 0,
        };
        WATCH_WEB_SIGNAL_READINESS.fetch_or(readiness_bit, Ordering::AcqRel);
    }

    #[cfg(not(unix))]
    let _ = signal;
}

/// Lets the global recorder handle signals while Watch Web rebuilds its server task.
pub fn clear_watch_web_signal_handlers_ready() {
    #[cfg(unix)]
    WATCH_WEB_SIGNAL_READINESS.store(0, Ordering::Release);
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
        &storage::entry(&metadata, JournalEvent::Start, None, None, None, None, None),
    ) {
        *active_run = Some(metadata);
    }
}

/// Records a successful command exit if a release run was started.
pub fn finish_success() {
    finish_with_active(JournalResult::Ok, None, false, 0);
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

fn finish_error_with_state(active_run: &Mutex<Option<RunMetadata>>, error: &Error, exit_code: i32) {
    finish_with_state(
        active_run,
        JournalResult::Error,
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
    storage::append_entry(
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
    );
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
    if matches!(result, JournalResult::Signal) {
        storage::append_signal_entry(&metadata.journal_path, &entry);
    } else {
        storage::append_entry(&metadata.journal_path, &entry);
    }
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
        PANIC_EXIT_CODE, RunMetadata, SignalDisposition, TerminationSignal, error_fingerprint,
        finish_error_with_state, finish_exit_code_with_active, finish_panic_with_state,
        finish_signal_with_state, finish_usage_with_active,
        for_each_non_ignored_termination_signal, is_network_error, record_exec_handoff_with_state,
        restore_default_signal_handlers_with, should_reraise_signal, start_with_config,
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

    #[fixture]
    fn started_run(tempdir: TempDir) -> StartedRun {
        let state_dir = tempdir.path().to_path_buf();
        let active_run = Mutex::new(None);
        start_with_config(&active_run, "sample inspect", true, Some(state_dir.clone()));
        StartedRun {
            _tempdir: tempdir,
            state_dir,
            active_run,
        }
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
    fn appends_start_and_finish_as_jsonl_entries(started_run: StartedRun) {
        let error = anyhow::anyhow!("request failed 404 at /example/cache");
        finish_error_with_state(&started_run.active_run, &error, 1);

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
                }),
            ],
        );
    }

    #[rstest]
    fn records_ansi_heavy_errors_with_a_bounded_fingerprint(started_run: StartedRun) {
        let message = format!("failure {}", "\u{1b}[m".repeat(800));
        let error = anyhow::anyhow!(message);
        finish_error_with_state(&started_run.active_run, &error, 1);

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
                    "signal": null,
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
                }),
            ],
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::watch_web_startup_uses_default(true, libc::SIGTERM, 0, true)]
    #[case::watch_web_interrupt_is_graceful(true, libc::SIGINT, 1, false)]
    #[case::watch_web_termination_is_graceful(true, libc::SIGTERM, 2, false)]
    #[case::watch_web_hangup_uses_default(true, libc::SIGHUP, 3, true)]
    #[case::other_commands_use_default(false, libc::SIGINT, 3, true)]
    fn preserves_default_signals_until_watch_web_handlers_are_ready(
        #[case] watch_web: bool,
        #[case] signal: i32,
        #[case] readiness: u8,
        #[case] expected: bool,
    ) {
        assert_eq!(
            should_reraise_signal(watch_web, readiness, signal),
            expected
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::ignored_interrupt(
        libc::SIGINT,
        vec![libc::SIGTERM, libc::SIGHUP]
    )]
    #[case::ignored_termination(
        libc::SIGTERM,
        vec![libc::SIGINT, libc::SIGHUP]
    )]
    #[case::ignored_hangup(
        libc::SIGHUP,
        vec![libc::SIGINT, libc::SIGTERM]
    )]
    fn preserves_ignored_signal_dispositions(
        #[case] ignored_signal: i32,
        #[case] expected_signals: Vec<i32>,
    ) {
        let mut installed = Vec::new();
        for_each_non_ignored_termination_signal(
            |signal| {
                Ok(if signal == ignored_signal {
                    SignalDisposition::Ignored
                } else {
                    SignalDisposition::Other
                })
            },
            |signal| installed.push(signal.number()),
        );
        let mut actual = Vec::new();
        restore_default_signal_handlers_with(
            |signal| {
                Ok(if signal == ignored_signal {
                    SignalDisposition::Ignored
                } else {
                    SignalDisposition::Other
                })
            },
            |signal, handler| {
                actual.push((signal, handler));
                libc::SIG_DFL
            },
        );
        let expected_restored = expected_signals
            .iter()
            .map(|signal| (*signal, libc::SIG_DFL))
            .collect::<Vec<_>>();

        assert_eq!((installed, actual), (expected_signals, expected_restored));
    }
}
