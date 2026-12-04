use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::{JournalEvent, JournalResult, RunJournalEntry, RunMetadata};

const MAX_JOURNAL_SIZE: usize = 1024 * 1024;
const MAX_LINE_SIZE: usize = 4096;

pub(super) fn read_entries(path: &Path, version: &str) -> Result<Vec<RunJournalEntry>> {
    read_matching_entries(path, JournalFilter::Version(version))
}

pub(super) fn read_entries_for_pid(
    path: &Path,
    version: &str,
    pid: u32,
) -> Result<Vec<RunJournalEntry>> {
    read_matching_entries(path, JournalFilter::Process { version, pid })
}

pub(super) fn read_rollback_entries(
    path: &Path,
    active_version: &str,
    previous_version: &str,
    after_timestamp_ms: u128,
) -> Result<Vec<RunJournalEntry>> {
    read_matching_entries(
        path,
        JournalFilter::Rollback {
            active_version,
            previous_version,
            after_timestamp_ms,
        },
    )
}

fn read_matching_entries(path: &Path, filter: JournalFilter<'_>) -> Result<Vec<RunJournalEntry>> {
    match fs::metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("failed to inspect run journal"),
    }

    let lock_path = path.with_extension("jsonl.lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)
        .context("failed to open run journal lock")?;
    let _shared_lock =
        JournalLock::acquire_shared(&lock_file).context("failed to acquire run journal lock")?;

    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("failed to open run journal"),
    };
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut line_number = 0;
    let mut entries = Vec::new();
    loop {
        let oversized =
            match read_journal_row(&mut reader, &mut line).context("failed to read run journal")? {
                JournalRow::EndOfFile | JournalRow::Incomplete => break,
                JournalRow::Complete { oversized } => oversized,
            };
        line.pop();
        line_number += 1;
        if oversized {
            tracing::warn!(line_number, "skipping oversized run journal row");
            continue;
        }
        if line.is_empty() {
            continue;
        }

        let header: JournalHeader<'_> = match serde_json::from_slice(&line) {
            Ok(header) => header,
            Err(error) => {
                tracing::warn!(line_number, %error, "skipping unreadable run journal row");
                continue;
            }
        };
        if header.schema_version != 1 {
            tracing::warn!(
                line_number,
                schema_version = header.schema_version,
                "skipping run journal row with an unknown schema"
            );
            continue;
        }
        if !filter.matches(&header) {
            continue;
        }

        let entry: RunJournalEntry = match serde_json::from_slice(&line) {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(line_number, %error, "skipping unreadable run journal row");
                continue;
            }
        };
        entries.push(entry);
    }
    Ok(entries)
}

enum JournalRow {
    EndOfFile,
    Incomplete,
    Complete { oversized: bool },
}

fn read_journal_row(reader: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<JournalRow> {
    line.clear();
    let mut read_any = false;
    let mut oversized = false;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(if read_any {
                JournalRow::Incomplete
            } else {
                JournalRow::EndOfFile
            });
        }

        let newline = buffer.iter().position(|byte| *byte == b'\n');
        let length = newline.map_or(buffer.len(), |index| index + 1);
        read_any = true;
        if !oversized {
            if line.len().saturating_add(length) >= MAX_LINE_SIZE {
                oversized = true;
                line.clear();
            } else {
                line.extend_from_slice(&buffer[..length]);
            }
        }
        reader.consume(length);
        if newline.is_some() {
            return Ok(JournalRow::Complete { oversized });
        }
    }
}

#[derive(Deserialize)]
struct JournalHeader<'a> {
    schema_version: u8,
    #[serde(borrow)]
    version: &'a str,
    pid: u32,
    timestamp_ms: u128,
}

enum JournalFilter<'a> {
    Version(&'a str),
    Process {
        version: &'a str,
        pid: u32,
    },
    Rollback {
        active_version: &'a str,
        previous_version: &'a str,
        after_timestamp_ms: u128,
    },
}

impl JournalFilter<'_> {
    fn matches(&self, header: &JournalHeader<'_>) -> bool {
        match self {
            Self::Version(version) => header.version == *version,
            Self::Process { version, pid } => header.version == *version && header.pid == *pid,
            Self::Rollback {
                active_version,
                previous_version,
                after_timestamp_ms,
            } => {
                (header.version == *active_version || header.version == *previous_version)
                    && header.timestamp_ms >= *after_timestamp_ms
            }
        }
    }
}

#[derive(Clone, Serialize)]
pub(super) struct JournalEntry<'a> {
    schema_version: u8,
    /// A handoff is terminal when another binary replaces `a`.
    /// A failed exec or signal before replacement adds `finish`.
    /// Successful replacement by `a` adds a same-PID `start`.
    event: JournalEvent,
    pid: u32,
    version: &'a str,
    command: &'a str,
    timestamp_ms: u128,
    result: Option<JournalResult>,
    exit_code: Option<i32>,
    error_fingerprint: Option<String>,
    is_network_error: Option<bool>,
    signal: Option<i32>,
}

pub(super) fn entry(
    metadata: &RunMetadata,
    event: JournalEvent,
    result: Option<JournalResult>,
    exit_code: Option<i32>,
    error_fingerprint: Option<String>,
    is_network_error: Option<bool>,
    signal: Option<i32>,
) -> JournalEntry<'_> {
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
        signal,
    }
}

pub(super) fn append_entry(path: &Path, entry: &JournalEntry<'_>) -> bool {
    append_entry_with_limit(path, entry, MAX_JOURNAL_SIZE)
}

pub(super) fn append_signal_entry(path: &Path, entry: &JournalEntry<'_>) -> bool {
    let Some(line) = serialize_entry_with_limit(entry, MAX_JOURNAL_SIZE) else {
        return false;
    };
    let Some(parent) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let lock_path = path.with_extension("jsonl.lock");
    let Ok(lock_file) = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path)
    else {
        return false;
    };
    let Some(shared_lock) = JournalLock::try_acquire_shared(&lock_file) else {
        return false;
    };
    let mut shared_lock = Some(shared_lock);
    let Ok((needs_repair, needs_rotation)) =
        journal_needs_maintenance(path, &line, MAX_JOURNAL_SIZE)
    else {
        return false;
    };
    if needs_repair || needs_rotation {
        drop(shared_lock.take());
        let Some(exclusive_lock) = JournalLock::try_acquire_exclusive(&lock_file) else {
            return false;
        };
        if repair_incomplete_tail(path).is_err()
            || rotate_if_needed(path, &line, MAX_JOURNAL_SIZE).is_err()
        {
            return false;
        }
        drop(exclusive_lock);
        shared_lock = JournalLock::try_acquire_shared(&lock_file);
    }

    let Some(_shared_lock) = shared_lock else {
        return false;
    };
    let Ok((needs_repair, needs_rotation)) =
        journal_needs_maintenance(path, &line, MAX_JOURNAL_SIZE)
    else {
        return false;
    };
    if needs_repair || needs_rotation {
        return false;
    }
    let Ok(mut journal) = OpenOptions::new().create(true).append(true).open(path) else {
        return false;
    };
    matches!(journal.write(&line), Ok(written) if written == line.len())
}

fn append_entry_with_limit(path: &Path, entry: &JournalEntry<'_>, max_size: usize) -> bool {
    let Some(line) = serialize_entry_with_limit(entry, max_size) else {
        return false;
    };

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
    let Some(shared_lock) = JournalLock::acquire_shared(&lock_file) else {
        return false;
    };

    let Ok((needs_repair, needs_rotation)) = journal_needs_maintenance(path, &line, max_size)
    else {
        return false;
    };
    let mut shared_lock = Some(shared_lock);
    if needs_repair || needs_rotation {
        drop(shared_lock.take());
        if let Some(_exclusive_lock) = JournalLock::try_acquire_exclusive(&lock_file) {
            if repair_incomplete_tail(path).is_err()
                || rotate_if_needed(path, &line, max_size).is_err()
            {
                return false;
            }
        } else if needs_repair {
            let Some(lock) = JournalLock::acquire_shared(&lock_file) else {
                return false;
            };
            if journal_has_incomplete_tail(path).unwrap_or(true) {
                return false;
            }
            shared_lock = Some(lock);
        }
    }

    let Some(_shared_lock) = shared_lock.or_else(|| JournalLock::acquire_shared(&lock_file)) else {
        return false;
    };
    let Ok(mut journal) = OpenOptions::new().create(true).append(true).open(path) else {
        return false;
    };
    // Truncating after a short write under LOCK_SH could erase another writer's row.
    matches!(journal.write(&line), Ok(written) if written == line.len())
}

fn serialize_entry_with_limit(entry: &JournalEntry<'_>, max_size: usize) -> Option<Vec<u8>> {
    let mut entry = entry.clone();
    loop {
        let mut line = serde_json::to_vec(&entry).ok()?;
        line.push(b'\n');
        if line.len() < MAX_LINE_SIZE && line.len() <= max_size {
            return Some(line);
        }

        let fingerprint = entry.error_fingerprint.as_mut()?;
        if fingerprint.is_empty() {
            return None;
        }
        *fingerprint = truncate_utf8(fingerprint, fingerprint.len() / 2);
    }
}

fn journal_needs_maintenance(
    path: &Path,
    new_line: &[u8],
    max_size: usize,
) -> std::io::Result<(bool, bool)> {
    let needs_repair = journal_has_incomplete_tail(path)?;
    let existing_size = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    let needs_rotation = existing_size.saturating_add(new_line.len() as u64) > max_size as u64;
    Ok((needs_repair, needs_rotation))
}

fn journal_has_incomplete_tail(path: &Path) -> std::io::Result<bool> {
    use std::io::{Seek, SeekFrom};

    let mut journal = match File::open(path) {
        Ok(journal) => journal,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let size = journal.metadata()?.len();
    if size == 0 {
        return Ok(false);
    }

    let mut last_byte = [0];
    journal.seek(SeekFrom::Start(size - 1))?;
    journal.read_exact(&mut last_byte)?;
    Ok(last_byte[0] != b'\n')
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
    let mut retained_size: usize = 0;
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

struct JournalLock<'a>(&'a File);

impl<'a> JournalLock<'a> {
    fn acquire_shared(file: &'a File) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: `file` remains open for the lifetime of the lock.
            loop {
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH) } == 0 {
                    return Some(Self(file));
                }
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::Interrupted {
                    return None;
                }
            }
        }
        #[cfg(not(unix))]
        Some(Self(file))
    }

    fn try_acquire_exclusive(file: &'a File) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: `file` remains open for the lifetime of the lock.
            loop {
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                    return Some(Self(file));
                }
                if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                    return None;
                }
            }
        }
        #[cfg(not(unix))]
        Some(Self(file))
    }

    fn try_acquire_shared(file: &'a File) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: `file` remains open for the lifetime of the lock.
            loop {
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } == 0 {
                    return Some(Self(file));
                }
                if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                    return None;
                }
            }
        }
        #[cfg(not(unix))]
        Some(Self(file))
    }
}

impl Drop for JournalLock<'_> {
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
    use std::fs::{self, OpenOptions};

    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::super::{JournalEvent, JournalResult, RunJournalEntry, RunMetadata};
    use super::{
        JournalLock, MAX_LINE_SIZE, append_entry_with_limit, append_signal_entry, entry,
        read_entries,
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

    #[rstest]
    fn reads_complete_entries_and_ignores_an_incomplete_tail(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let contents = indoc! {r#"
            {"schema_version":1,"event":"finish","pid":42,"version":"9.8.7","command":"fixture command","timestamp_ms":123,"result":"error","exit_code":1,"error_fingerprint":"synthetic failure","is_network_error":false,"signal":null}
            {"schema_version":1,"event":"finish","pid":46,"version":"9.8.6","command":"fixture command","timestamp_ms":127,"result":"error","exit_code":1,"error_fingerprint":"other version","is_network_error":false,"signal":null}
            {"schema_version":2,"event":"finish","pid":43,"version":"9.8.7","command":"fixture command","timestamp_ms":124,"result":"error","exit_code":1,"error_fingerprint":"future schema","is_network_error":false,"signal":null}
            {"schema_version":1,"event":"finish","pid":44,"version":"9.8.7","command":"fixture command","timestamp_ms":125,"result":"future result","exit_code":1,"error_fingerprint":null,"is_network_error":false,"signal":null}
            {"schema_version":1,"event":"future event","pid":45,"version":"9.8.7","command":"fixture command","timestamp_ms":126,"result":"error","exit_code":1,"error_fingerprint":null,"is_network_error":false,"signal":null}
            {"schema_version":1,
            {"schema_version":"#};
        fs::write(&path, contents).expect("journal rows should be written");

        assert_eq!(
            read_entries(&path, "9.8.7").expect("complete rows should be read"),
            vec![RunJournalEntry {
                schema_version: 1,
                event: JournalEvent::Finish,
                pid: 42,
                version: "9.8.7".to_owned(),
                command: "fixture command".to_owned(),
                timestamp_ms: 123,
                result: Some(JournalResult::Error),
                exit_code: Some(1),
                error_fingerprint: Some("synthetic failure".to_owned()),
                is_network_error: Some(false),
                signal: None,
            }],
        );
    }

    #[rstest]
    fn reads_journals_larger_than_the_writer_rotation_limit(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let history_row = br#"{"schema_version":1,"event":"finish","pid":42,"version":"9.8.6","command":"fixture command","timestamp_ms":123,"result":"error","exit_code":1,"error_fingerprint":"synthetic failure","is_network_error":false,"signal":null}"#;
        let active_row = br#"{"schema_version":1,"event":"finish","pid":42,"version":"9.8.7","command":"fixture command","timestamp_ms":124,"result":"error","exit_code":1,"error_fingerprint":"current failure","is_network_error":false,"signal":null}"#;
        let count = 10 * 1024 * 1024 / (history_row.len() + 1) + 1;
        let mut contents =
            Vec::with_capacity(count * (history_row.len() + 1) + active_row.len() + 1);
        for _ in 0..count {
            contents.extend_from_slice(history_row);
            contents.push(b'\n');
        }
        contents.extend_from_slice(active_row);
        contents.push(b'\n');
        fs::write(&path, contents).expect("large journal should be written");

        assert_eq!(
            read_entries(&path, "9.8.7").expect("large journal should be read"),
            vec![RunJournalEntry {
                schema_version: 1,
                event: JournalEvent::Finish,
                pid: 42,
                version: "9.8.7".to_owned(),
                command: "fixture command".to_owned(),
                timestamp_ms: 124,
                result: Some(JournalResult::Error),
                exit_code: Some(1),
                error_fingerprint: Some("current failure".to_owned()),
                is_network_error: Some(false),
                signal: None,
            }],
        );
    }

    #[rstest]
    fn skips_oversized_rows(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let mut contents = vec![b'x'; MAX_LINE_SIZE];
        contents.push(b'\n');
        fs::write(&path, contents).expect("oversized row should be written");

        assert_eq!(
            read_entries(&path, "9.8.7").expect("journal should be read"),
            [],
        );
    }

    #[cfg(unix)]
    #[rstest]
    fn defers_rotation_but_appends_when_another_writer_holds_a_shared_lock(tempdir: TempDir) {
        let old = metadata(&tempdir, "sample old");
        let history_rows = (0..5)
            .map(|index| {
                let history = metadata(&tempdir, &format!("sample row {index}"));
                [
                    serde_json::to_vec(&entry(
                        &history,
                        JournalEvent::Start,
                        None,
                        None,
                        None,
                        None,
                        None,
                    ))
                    .expect("history row should serialize"),
                    vec![b'\n'],
                ]
                .concat()
            })
            .collect::<Vec<_>>();
        let current = metadata(&tempdir, "sample row 5");
        let current_entry = entry(&current, JournalEvent::Start, None, None, None, None, None);
        let current_line = [
            serde_json::to_vec(&current_entry).expect("new row should serialize"),
            vec![b'\n'],
        ]
        .concat();
        fs::write(&old.journal_path, history_rows.concat()).expect("old rows should be written");
        let max_size = current_line.len() * 4;
        let lock_path = old.journal_path.with_extension("jsonl.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path)
            .expect("lock file should open");
        let shared_lock =
            JournalLock::acquire_shared(&lock_file).expect("shared lock should be acquired");
        let append_result = append_entry_with_limit(&old.journal_path, &current_entry, max_size);
        drop(shared_lock);

        let next = metadata(&tempdir, "sample row 6");
        let next_entry = entry(&next, JournalEvent::Start, None, None, None, None, None);
        let next_line = [
            serde_json::to_vec(&next_entry).expect("next row should serialize"),
            vec![b'\n'],
        ]
        .concat();
        let next_append_result = append_entry_with_limit(&old.journal_path, &next_entry, max_size);

        assert_eq!(
            (
                append_result,
                next_append_result,
                fs::read(&old.journal_path).expect("journal should be readable"),
            ),
            (true, true, [current_line, next_line].concat(),),
        );
    }

    #[rstest]
    fn rotates_old_rows_and_keeps_the_recent_valid_row(tempdir: TempDir) {
        let old = metadata(&tempdir, "sample old");
        let history_rows = (0..5)
            .map(|index| {
                let history = metadata(&tempdir, &format!("sample row {index}"));
                [
                    serde_json::to_vec(&entry(
                        &history,
                        JournalEvent::Start,
                        None,
                        None,
                        None,
                        None,
                        None,
                    ))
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
        let current_entry = entry(&current, JournalEvent::Start, None, None, None, None, None);
        let current_line = [
            serde_json::to_vec(&current_entry).expect("new row should serialize"),
            vec![b'\n'],
        ]
        .concat();
        fs::write(&old.journal_path, history_rows.concat()).expect("old rows should be written");
        let max_size = recent_line.len() * 4;

        assert_eq!(
            (
                append_entry_with_limit(&old.journal_path, &current_entry, max_size),
                append_entry_with_limit(&old.journal_path, &current_entry, max_size),
                fs::read(&old.journal_path).expect("journal should be readable"),
            ),
            (
                true,
                true,
                [recent_line, current_line.clone(), current_line].concat(),
            ),
        );
    }

    #[rstest]
    fn removes_an_incomplete_tail_before_appending(tempdir: TempDir) {
        let previous = metadata(&tempdir, "sample previous");
        let current = metadata(&tempdir, "sample current");
        let previous_line = [
            serde_json::to_vec(&entry(
                &previous,
                JournalEvent::Start,
                None,
                None,
                None,
                None,
                None,
            ))
            .expect("previous row should serialize"),
            vec![b'\n'],
        ]
        .concat();
        let current_entry = entry(
            &current,
            JournalEvent::Finish,
            Some(JournalResult::Error),
            Some(1),
            Some("interrupted".to_owned()),
            Some(false),
            None,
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

        assert_eq!(
            (
                append_entry_with_limit(
                    &previous.journal_path,
                    &current_entry,
                    previous_line.len() + current_line.len(),
                ),
                fs::read(&previous.journal_path).expect("journal should be readable"),
            ),
            (true, [previous_line, current_line].concat()),
        );
    }

    #[cfg(unix)]
    #[rstest]
    fn skips_signal_record_when_exclusive_lock_is_held(tempdir: TempDir) {
        let current = metadata(&tempdir, "sample signal");
        let signal_entry = entry(
            &current,
            JournalEvent::Finish,
            Some(JournalResult::Signal),
            Some(143),
            None,
            Some(false),
            Some(libc::SIGTERM),
        );
        let lock_path = current.journal_path.with_extension("jsonl.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path)
            .expect("lock file should open");
        let _exclusive_lock = JournalLock::try_acquire_exclusive(&lock_file)
            .expect("exclusive lock should be acquired");

        assert_eq!(
            (
                append_signal_entry(&current.journal_path, &signal_entry),
                current.journal_path.exists(),
            ),
            (false, false),
        );
    }
}
