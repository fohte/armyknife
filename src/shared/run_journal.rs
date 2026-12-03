use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Error;
use lazy_regex::{Lazy, Regex, lazy_regex};
use serde::Serialize;

const MAX_JOURNAL_SIZE: usize = 1024 * 1024;
const MAX_LINE_SIZE: usize = 4096;
const MAX_FINGERPRINT_SIZE: usize = 2048;
#[cfg(unix)]
const JOURNAL_LOCK_ATTEMPTS: usize = 5;

static ACTIVE_RUN: OnceLock<Mutex<Option<RunMetadata>>> = OnceLock::new();
static DOUBLE_QUOTED_RE: Lazy<Regex> = lazy_regex!(r#""(?:\\.|[^"\\])*""#);
static SINGLE_QUOTED_RE: Lazy<Regex> = lazy_regex!(r#"'[^']*'"#);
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

#[derive(Serialize)]
struct JournalEntry<'a> {
    schema_version: u8,
    event: &'static str,
    pid: u32,
    version: &'a str,
    command: &'a str,
    timestamp_ms: u128,
    result: Option<&'static str>,
    exit_code: Option<i32>,
    error_fingerprint: Option<String>,
    is_network_error: Option<bool>,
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

    if append_entry(
        &metadata.journal_path,
        &entry(&metadata, "start", None, None, None, None),
    ) {
        *active_run = Some(metadata);
    }
}

/// Records a successful command exit if a release run was started.
pub fn finish_success() {
    finish_with_active("ok", None, false, None, true);
}

/// Records an error command exit if a release run was started.
pub fn finish_error(error: &Error) {
    finish_with_error(error, None);
}

/// Preserves a dedicated process exit code alongside its error details.
pub fn finish_error_with_exit_code(error: &Error, code: i32) {
    finish_with_error(error, Some(code));
}

/// Records a panic command exit if a release run was started.
pub fn finish_panic(message: &str) {
    finish_with_active("panic", Some(message.to_owned()), false, None, true);
}

/// Records an immediate exit (success for `0`, error otherwise) before `std::process::exit` skips destructors.
pub fn finish_exit_code(code: i32) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_exit_code_with_active(active_run, code);
}

/// Records a handoff result because exec replaces the process before main can record completion.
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

fn finish_with_error(error: &Error, exit_code: Option<i32>) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_error_with_state(active_run, error, exit_code);
}

fn finish_with_active(
    result: &'static str,
    error: Option<String>,
    is_network_error: bool,
    exit_code: Option<i32>,
    consume: bool,
) {
    let Some(active_run) = ACTIVE_RUN.get() else {
        return;
    };
    finish_with_state(
        active_run,
        "finish",
        result,
        error,
        is_network_error,
        exit_code,
        consume,
    );
}

fn finish_error_with_state(
    active_run: &Mutex<Option<RunMetadata>>,
    error: &Error,
    exit_code: Option<i32>,
) {
    finish_with_state(
        active_run,
        "finish",
        "error",
        Some(error.to_string()),
        is_network_error(error),
        exit_code,
        true,
    );
}

fn finish_exit_code_with_active(active_run: &Mutex<Option<RunMetadata>>, code: i32) {
    let result = if code == 0 { "ok" } else { "error" };
    finish_with_state(active_run, "finish", result, None, false, Some(code), true);
}

fn finish_usage_with_active(active_run: &Mutex<Option<RunMetadata>>, exit_code: i32) {
    finish_with_state(
        active_run,
        "finish",
        "usage",
        None,
        false,
        Some(exit_code),
        true,
    );
}

fn record_exec_handoff_with_state(active_run: &Mutex<Option<RunMetadata>>) {
    finish_with_state(active_run, "finish", "handoff", None, false, None, false);
}

fn finish_with_state(
    active_run: &Mutex<Option<RunMetadata>>,
    event: &'static str,
    result: &'static str,
    error: Option<String>,
    is_network_error: bool,
    exit_code: Option<i32>,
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
    append_entry(
        &metadata.journal_path,
        &entry(
            &metadata,
            event,
            Some(result),
            exit_code,
            fingerprint,
            Some(is_network_error),
        ),
    );
}

fn entry<'a>(
    metadata: &'a RunMetadata,
    event: &'static str,
    result: Option<&'static str>,
    exit_code: Option<i32>,
    error_fingerprint: Option<String>,
    is_network_error: Option<bool>,
) -> JournalEntry<'a> {
    JournalEntry {
        schema_version: 1,
        event,
        pid: std::process::id(),
        version: &metadata.version,
        command: &metadata.command,
        timestamp_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis()),
        result,
        exit_code,
        error_fingerprint,
        is_network_error,
    }
}

fn append_entry(path: &Path, entry: &JournalEntry<'_>) -> bool {
    append_entry_with_limit(path, entry, MAX_JOURNAL_SIZE)
}

fn append_entry_with_limit(path: &Path, entry: &JournalEntry<'_>, max_size: usize) -> bool {
    let Ok(mut line) = serde_json::to_vec(entry) else {
        return false;
    };
    line.push(b'\n');
    if line.len() >= MAX_LINE_SIZE || line.len() > max_size {
        return false;
    }

    let Some(parent) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    // Rotation replaces the journal inode, so all processes lock a stable sidecar.
    let lock_path = path.with_extension("jsonl.lock");
    let Ok(lock_file) = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)
    else {
        return false;
    };
    let Some(_lock) = JournalLock::acquire(lock_file) else {
        return false;
    };

    if repair_incomplete_tail(path).is_err() || rotate_if_needed(path, &line, max_size).is_err() {
        return false;
    }

    let Ok(mut journal) = OpenOptions::new().create(true).append(true).open(path) else {
        return false;
    };
    let Ok(original_len) = journal.metadata().map(|metadata| metadata.len()) else {
        return false;
    };
    if matches!(journal.write(&line), Ok(written) if written == line.len()) {
        true
    } else {
        let _ = journal.set_len(original_len);
        false
    }
}

fn repair_incomplete_tail(path: &Path) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom};

    let mut journal = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(journal) => journal,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let size = journal.metadata()?.len();
    if size == 0 {
        return Ok(());
    }

    let mut last_byte = [0];
    journal.seek(SeekFrom::Start(size - 1))?;
    journal.read_exact(&mut last_byte)?;
    if last_byte[0] == b'\n' {
        return Ok(());
    }

    let mut buffer = [0; 4096];
    let mut end = size;
    while end > 0 {
        let start = end.saturating_sub(buffer.len() as u64);
        let length = (end - start) as usize;
        journal.seek(SeekFrom::Start(start))?;
        journal.read_exact(&mut buffer[..length])?;
        if let Some(last_newline) = buffer[..length].iter().rposition(|byte| *byte == b'\n') {
            journal.set_len(start + last_newline as u64 + 1)?;
            return Ok(());
        }
        end = start;
    }
    journal.set_len(0)
}

fn rotate_if_needed(path: &Path, new_line: &[u8], max_size: usize) -> std::io::Result<()> {
    let existing_size = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if existing_size.saturating_add(new_line.len() as u64) <= max_size as u64 {
        return Ok(());
    }

    let mut existing = Vec::new();
    File::open(path)?.read_to_end(&mut existing)?;
    let retained = retain_recent_rows(&existing, new_line.len(), max_size);

    let temporary_path = path.with_extension("jsonl.tmp");
    let mut temporary = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temporary_path)?;
    temporary.write_all(&retained)?;
    drop(temporary);
    fs::rename(temporary_path, path)
}

fn retain_recent_rows(existing: &[u8], new_line_len: usize, max_size: usize) -> Vec<u8> {
    let budget = (max_size / 2).saturating_sub(new_line_len);
    let mut retained_lines = Vec::new();
    let mut retained_size = 0;
    for line in existing.split_inclusive(|byte| *byte == b'\n').rev() {
        if retained_size.saturating_add(line.len()) > budget {
            break;
        }
        retained_lines.push(line);
        retained_size += line.len();
    }
    let mut retained = Vec::with_capacity(retained_size);
    for line in retained_lines.into_iter().rev() {
        retained.extend_from_slice(line);
    }
    retained
}

fn error_fingerprint(message: &str) -> String {
    let normalized = DOUBLE_QUOTED_RE.replace_all(message, "<quoted>");
    let normalized = SINGLE_QUOTED_RE.replace_all(&normalized, "<quoted>");
    let normalized = URL_RE.replace_all(&normalized, "<url>");
    let normalized = UUID_RE.replace_all(&normalized, "<uuid>");
    let normalized = UNIX_PATH_RE.replace_all(&normalized, "$1<path>");
    let normalized = WINDOWS_PATH_RE.replace_all(&normalized, "$1<path>");
    let normalized = NUMBER_RE.replace_all(&normalized, "<number>");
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

struct JournalLock(File);

impl JournalLock {
    fn acquire(file: File) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: `file` remains open for the lifetime of the lock.
            for attempt in 0..JOURNAL_LOCK_ATTEMPTS {
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                    return Some(Self(file));
                }
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::WouldBlock
                    || attempt + 1 == JOURNAL_LOCK_ATTEMPTS
                {
                    return None;
                }
                std::thread::yield_now();
            }
        }
        Some(Self(file))
    }
}

impl Drop for JournalLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: the descriptor belongs to `self.0` and is still open.
            unsafe {
                libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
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
        JournalLock, RunMetadata, append_entry_with_limit, entry, error_fingerprint,
        finish_error_with_state, finish_usage_with_active, is_network_error,
        record_exec_handoff_with_state, start_with_config,
    };

    #[fixture]
    fn tempdir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    fn metadata(state_dir: &TempDir, command: &str) -> RunMetadata {
        RunMetadata {
            command: command.to_owned(),
            version: "0.0.0".to_owned(),
            journal_path: state_dir.path().join("run-journal.jsonl"),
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
        finish_error_with_state(&active_run, &error, Some(2));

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
                    "exit_code": 2,
                    "error_fingerprint": "request failed <number> at <path>",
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
        finish_error_with_state(&active_run, &error, Some(1));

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
                    "result": "handoff",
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

    #[cfg(unix)]
    #[rstest]
    fn skips_an_append_when_the_lock_is_contended(tempdir: TempDir) {
        use std::fs::OpenOptions;

        let metadata = metadata(&tempdir, "sample inspect");
        let lock_path = metadata.journal_path.with_extension("jsonl.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path)
            .expect("lock file should open");
        let _lock = JournalLock::acquire(lock_file).expect("first lock should be acquired");
        let entry = entry(&metadata, "start", None, None, None, None);

        assert_eq!(
            (
                append_entry_with_limit(&metadata.journal_path, &entry, 4096),
                metadata.journal_path.exists(),
            ),
            (false, false),
        );
    }

    #[rstest]
    fn rotates_old_rows_and_keeps_the_recent_valid_row(tempdir: TempDir) {
        let old = metadata(&tempdir, "sample old");
        let history_rows = (0..5)
            .map(|index| {
                let history = metadata(&tempdir, &format!("sample row {index}"));
                [
                    serde_json::to_vec(&entry(&history, "start", None, None, None, None))
                        .expect("history row should serialize"),
                    vec![b'\n'],
                ]
                .concat()
            })
            .collect::<Vec<_>>();
        let recent_line = history_rows
            .last()
            .cloned()
            .expect("history should have a recent row");
        let current = metadata(&tempdir, "sample row 5");
        let current_entry = entry(&current, "start", None, None, None, None);
        let current_line = [
            serde_json::to_vec(&current_entry).expect("new row should serialize"),
            vec![b'\n'],
        ]
        .concat();
        let existing = history_rows.concat();
        fs::write(&old.journal_path, existing).expect("old rows should be written");
        let max_size = recent_line.len() * 4;

        assert!(append_entry_with_limit(
            &old.journal_path,
            &current_entry,
            max_size,
        ));
        assert!(append_entry_with_limit(
            &old.journal_path,
            &current_entry,
            max_size,
        ));

        assert_eq!(
            fs::read(&old.journal_path).expect("journal should be readable"),
            [recent_line, current_line.clone(), current_line].concat(),
        );
    }

    #[rstest]
    fn removes_an_incomplete_tail_before_appending(tempdir: TempDir) {
        let previous = metadata(&tempdir, "sample previous");
        let current = metadata(&tempdir, "sample current");
        let previous_line = [
            serde_json::to_vec(&entry(&previous, "start", None, None, None, None))
                .expect("previous row should serialize"),
            vec![b'\n'],
        ]
        .concat();
        let current_entry = entry(
            &current,
            "finish",
            Some("error"),
            None,
            Some("interrupted".to_owned()),
            Some(false),
        );
        let current_line = [
            serde_json::to_vec(&current_entry).expect("new row should serialize"),
            vec![b'\n'],
        ]
        .concat();
        fs::write(
            &previous.journal_path,
            [previous_line.clone(), b"{\"partial\"".to_vec()].concat(),
        )
        .expect("incomplete journal tail should be written");

        assert!(append_entry_with_limit(
            &previous.journal_path,
            &current_entry,
            previous_line.len() + current_line.len(),
        ));

        assert_eq!(
            fs::read(&previous.journal_path).expect("journal should be readable"),
            [previous_line, current_line].concat(),
        );
    }
}
