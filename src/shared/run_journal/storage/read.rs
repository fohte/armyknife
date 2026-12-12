use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::super::RunJournalEntry;
use super::{JournalLock, MAX_LINE_SIZE};

pub(in crate::shared::run_journal) fn read_entries(
    path: &Path,
    version: &str,
) -> Result<Vec<RunJournalEntry>> {
    read_matching_entries(path, &[version], 0)
}

pub(in crate::shared::run_journal) fn read_rollback_entries(
    path: &Path,
    active_version: &str,
    previous_version: &str,
    after_timestamp_ms: u128,
) -> Result<Vec<RunJournalEntry>> {
    read_matching_entries(
        path,
        &[active_version, previous_version],
        after_timestamp_ms,
    )
}

fn read_matching_entries(
    path: &Path,
    versions: &[&str],
    after_timestamp_ms: u128,
) -> Result<Vec<RunJournalEntry>> {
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
        if !versions.contains(&header.version) || header.timestamp_ms < after_timestamp_ms {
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
    timestamp_ms: u128,
}

#[cfg(test)]
mod tests {
    use std::fs;

    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::shared::run_journal::{JournalEvent, JournalResult, RunJournalEntry};

    use super::super::MAX_LINE_SIZE;
    use super::{read_entries, read_rollback_entries};

    #[fixture]
    fn tempdir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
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
            {"schema_version":1,"event":"finish","pid":47,"version":"9.8.7","command":"fixture command","timestamp_ms":128,"result":"error","exit_code":1,"error_fingerprint":"incomplete row","is_network_error":false,"signal":null
        "#};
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
                process_start_time: None,
            }],
        );
    }

    #[rstest]
    fn reads_usage_results_with_error_details(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let contents = indoc! {r#"
            {"schema_version":1,"event":"finish","pid":42,"version":"9.8.7","command":"fixture inspect","timestamp_ms":123,"result":"usage","exit_code":1,"error_fingerprint":"sample command rejected","is_network_error":false,"signal":null}
        "#};
        fs::write(&path, contents).expect("usage result should be written");

        assert_eq!(
            read_entries(&path, "9.8.7").expect("usage result should be readable"),
            vec![RunJournalEntry {
                schema_version: 1,
                event: JournalEvent::Finish,
                pid: 42,
                version: "9.8.7".to_owned(),
                command: "fixture inspect".to_owned(),
                timestamp_ms: 123,
                result: Some(JournalResult::Usage),
                exit_code: Some(1),
                error_fingerprint: Some("sample command rejected".to_owned()),
                is_network_error: Some(false),
                signal: None,
                process_start_time: None,
            }],
        );
    }

    #[rstest]
    fn rollback_reader_keeps_active_and_late_previous_version_rows(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let contents = indoc! {r#"
            {"schema_version":1,"event":"finish","pid":42,"version":"previous-version","command":"fixture command","timestamp_ms":124,"result":"error","exit_code":1,"error_fingerprint":"old version","is_network_error":false,"signal":null}
            {"schema_version":1,"event":"finish","pid":43,"version":"candidate-version","command":"fixture command","timestamp_ms":123,"result":"error","exit_code":1,"error_fingerprint":"before activation","is_network_error":false,"signal":null}
            {"schema_version":1,"event":"finish","pid":44,"version":"candidate-version","command":"fixture command","timestamp_ms":125,"result":"error","exit_code":1,"error_fingerprint":"after activation","is_network_error":false,"signal":null}
        "#};
        fs::write(&path, contents).expect("journal rows should be written");

        assert_eq!(
            read_rollback_entries(&path, "candidate-version", "previous-version", 124)
                .expect("rollback rows should be read"),
            vec![
                RunJournalEntry {
                    schema_version: 1,
                    event: JournalEvent::Finish,
                    pid: 42,
                    version: "previous-version".to_owned(),
                    command: "fixture command".to_owned(),
                    timestamp_ms: 124,
                    result: Some(JournalResult::Error),
                    exit_code: Some(1),
                    error_fingerprint: Some("old version".to_owned()),
                    is_network_error: Some(false),
                    signal: None,
                    process_start_time: None,
                },
                RunJournalEntry {
                    schema_version: 1,
                    event: JournalEvent::Finish,
                    pid: 44,
                    version: "candidate-version".to_owned(),
                    command: "fixture command".to_owned(),
                    timestamp_ms: 125,
                    result: Some(JournalResult::Error),
                    exit_code: Some(1),
                    error_fingerprint: Some("after activation".to_owned()),
                    is_network_error: Some(false),
                    signal: None,
                    process_start_time: None,
                },
            ],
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
                process_start_time: None,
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
}
