use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::super::RunJournalEntry;
use super::{JournalLock, MAX_LINE_SIZE};

/// Reads active-version records from the tracking window, parsing only the rows
/// appended since the previous refresh.
pub struct RollbackJournalReader {
    path: PathBuf,
    active_version: String,
    after_timestamp_ms: u128,
    // Held open so a replacement journal cannot reuse this inode number.
    file: Option<File>,
    offset: u64,
    line_number: usize,
    entries: Vec<RunJournalEntry>,
}

impl RollbackJournalReader {
    pub fn new(
        path: impl Into<PathBuf>,
        active_version: impl Into<String>,
        after_timestamp_ms: u128,
    ) -> Self {
        Self {
            path: path.into(),
            active_version: active_version.into(),
            after_timestamp_ms,
            file: None,
            offset: 0,
            line_number: 0,
            entries: Vec::new(),
        }
    }

    /// Returns the matching records of the journal currently at the path.
    pub fn refresh(&mut self) -> Result<&[RunJournalEntry]> {
        match fs::metadata(&self.path) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.reset();
                return Ok(&self.entries);
            }
            Err(error) => return Err(error).context("failed to inspect run journal"),
        }

        let lock_path = self.path.with_extension("jsonl.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_path)
            .context("failed to open run journal lock")?;
        let _shared_lock = JournalLock::acquire_shared(&lock_file)
            .context("failed to acquire run journal lock")?;

        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.reset();
                return Ok(&self.entries);
            }
            Err(error) => return Err(error).context("failed to open run journal"),
        };
        let metadata = file.metadata().context("failed to inspect run journal")?;
        let appended_only = match &self.file {
            Some(previous) => {
                let previous = previous
                    .metadata()
                    .context("failed to inspect run journal")?;
                previous.dev() == metadata.dev()
                    && previous.ino() == metadata.ino()
                    && metadata.len() >= self.offset
            }
            None => false,
        };
        if !appended_only {
            self.reset();
        }
        file.seek(SeekFrom::Start(self.offset))
            .context("failed to seek in run journal")?;
        self.read_complete_rows(&mut BufReader::new(&file))?;
        self.file = Some(file);
        Ok(&self.entries)
    }

    /// Records as of the last refresh.
    pub fn entries(&self) -> &[RunJournalEntry] {
        &self.entries
    }

    fn reset(&mut self) {
        self.file = None;
        self.offset = 0;
        self.line_number = 0;
        self.entries.clear();
    }

    fn read_complete_rows(&mut self, reader: &mut impl BufRead) -> Result<()> {
        let mut line = Vec::new();
        loop {
            let oversized =
                match read_journal_row(reader, &mut line).context("failed to read run journal")? {
                    JournalRow::EndOfFile | JournalRow::Incomplete => return Ok(()),
                    JournalRow::Complete { oversized, length } => {
                        self.offset += length;
                        oversized
                    }
                };
            line.pop();
            self.line_number += 1;
            let line_number = self.line_number;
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
            if header.version != self.active_version
                || header.timestamp_ms < self.after_timestamp_ms
            {
                continue;
            }

            let entry: RunJournalEntry = match serde_json::from_slice(&line) {
                Ok(entry) => entry,
                Err(error) => {
                    tracing::warn!(line_number, %error, "skipping unreadable run journal row");
                    continue;
                }
            };
            self.entries.push(entry);
        }
    }
}

enum JournalRow {
    EndOfFile,
    Incomplete,
    Complete { oversized: bool, length: u64 },
}

fn read_journal_row(reader: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<JournalRow> {
    line.clear();
    let mut consumed = 0;
    let mut oversized = false;
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(if consumed > 0 {
                JournalRow::Incomplete
            } else {
                JournalRow::EndOfFile
            });
        }

        let newline = buffer.iter().position(|byte| *byte == b'\n');
        let length = newline.map_or(buffer.len(), |index| index + 1);
        consumed += length as u64;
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
            return Ok(JournalRow::Complete {
                oversized,
                length: consumed,
            });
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
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::Path;

    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::shared::run_journal::{JournalEvent, JournalResult, RunJournalEntry};

    use super::super::MAX_LINE_SIZE;
    use super::RollbackJournalReader;

    #[fixture]
    fn tempdir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    fn read_all(
        path: &Path,
        active_version: &str,
        after_timestamp_ms: u128,
    ) -> anyhow::Result<Vec<RunJournalEntry>> {
        let mut reader = RollbackJournalReader::new(path, active_version, after_timestamp_ms);
        Ok(reader.refresh()?.to_vec())
    }

    fn row(pid: u32) -> String {
        format!(
            r#"{{"schema_version":1,"event":"start","pid":{pid},"version":"9.8.7","command":"fixture command","timestamp_ms":123,"result":null,"exit_code":null,"error_fingerprint":null,"is_network_error":null,"signal":null}}"#
        ) + "\n"
    }

    fn pids(reader: &mut RollbackJournalReader) -> Vec<u32> {
        reader
            .refresh()
            .expect("journal should be read")
            .iter()
            .map(|entry| entry.pid)
            .collect()
    }

    fn append(path: &Path, contents: &str) {
        OpenOptions::new()
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(contents.as_bytes()))
            .expect("journal should be appended");
    }

    #[rstest]
    fn reads_only_rows_appended_since_the_previous_refresh(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        fs::write(&path, row(1)).expect("journal should be written");
        let mut reader = RollbackJournalReader::new(&path, "9.8.7", 0);
        let first = pids(&mut reader);
        // Overwriting the consumed row in place reveals whether it is parsed again.
        OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|mut file| file.write_all(row(9).as_bytes()))
            .expect("consumed row should be overwritten");
        append(&path, &row(2));

        assert_eq!((first, pids(&mut reader)), (vec![1], vec![1, 2]));
    }

    #[rstest]
    fn reads_a_partial_row_once_it_is_completed(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let second = row(2);
        let (head, tail) = second.split_at(20);
        fs::write(&path, row(1) + head).expect("journal should be written");
        let mut reader = RollbackJournalReader::new(&path, "9.8.7", 0);
        let partial = pids(&mut reader);
        append(&path, tail);

        assert_eq!((partial, pids(&mut reader)), (vec![1], vec![1, 2]));
    }

    #[rstest]
    #[case::replaced_by_a_longer_file(true, vec![3, 4, 5])]
    #[case::replaced_by_a_file_of_the_same_length(true, vec![3, 4])]
    #[case::shortened_in_place(false, vec![3])]
    fn rereads_from_the_start_after_the_journal_is_rewritten(
        tempdir: TempDir,
        #[case] replace: bool,
        #[case] expected: Vec<u32>,
    ) {
        let path = tempdir.path().join("run-journal.jsonl");
        fs::write(&path, row(1) + &row(2)).expect("journal should be written");
        let mut reader = RollbackJournalReader::new(&path, "9.8.7", 0);
        let first = pids(&mut reader);
        let contents = expected.iter().copied().map(row).collect::<String>();
        if replace {
            let replacement = tempdir.path().join("run-journal.jsonl.tmp");
            fs::write(&replacement, contents).expect("replacement should be written");
            fs::rename(replacement, &path).expect("journal should be replaced");
        } else {
            fs::write(&path, contents).expect("journal should be truncated and rewritten");
        }

        assert_eq!((first, pids(&mut reader)), (vec![1, 2], expected));
    }

    #[rstest]
    fn drops_records_while_the_journal_is_missing(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let mut reader = RollbackJournalReader::new(&path, "9.8.7", 0);
        let before_creation = pids(&mut reader);
        fs::write(&path, row(1)).expect("journal should be created");
        let created = pids(&mut reader);
        fs::remove_file(&path).expect("journal should be removed");
        let removed = pids(&mut reader);
        fs::write(&path, row(2)).expect("journal should be recreated");

        assert_eq!(
            (before_creation, created, removed, pids(&mut reader)),
            (vec![], vec![1], vec![], vec![2]),
        );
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
            read_all(&path, "9.8.7", 0).expect("complete rows should be read"),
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
            {"schema_version":1,"event":"finish","pid":42,"version":"9.8.7","command":"fixture inspect","timestamp_ms":123,"result":"usage","exit_code":1,"error_fingerprint":"caller target missing","is_network_error":false,"signal":null}
        "#};
        fs::write(&path, contents).expect("usage result should be written");

        assert_eq!(
            read_all(&path, "9.8.7", 0).expect("usage result should be readable"),
            vec![RunJournalEntry {
                schema_version: 1,
                event: JournalEvent::Finish,
                pid: 42,
                version: "9.8.7".to_owned(),
                command: "fixture inspect".to_owned(),
                timestamp_ms: 123,
                result: Some(JournalResult::Usage),
                exit_code: Some(1),
                error_fingerprint: Some("caller target missing".to_owned()),
                is_network_error: Some(false),
                signal: None,
                process_start_time: None,
            }],
        );
    }

    #[rstest]
    fn rollback_reader_keeps_only_active_version_rows_after_activation(tempdir: TempDir) {
        let path = tempdir.path().join("run-journal.jsonl");
        let contents = indoc! {r#"
            {"schema_version":1,"event":"finish","pid":42,"version":"previous-version","command":"fixture command","timestamp_ms":124,"result":"error","exit_code":1,"error_fingerprint":"old version","is_network_error":false,"signal":null}
            {"schema_version":1,"event":"finish","pid":43,"version":"candidate-version","command":"fixture command","timestamp_ms":123,"result":"error","exit_code":1,"error_fingerprint":"before activation","is_network_error":false,"signal":null}
            {"schema_version":1,"event":"finish","pid":44,"version":"candidate-version","command":"fixture command","timestamp_ms":125,"result":"error","exit_code":1,"error_fingerprint":"after activation","is_network_error":false,"signal":null}
        "#};
        fs::write(&path, contents).expect("journal rows should be written");

        assert_eq!(
            read_all(&path, "candidate-version", 124).expect("rollback rows should be read"),
            vec![RunJournalEntry {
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
            read_all(&path, "9.8.7", 0).expect("large journal should be read"),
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
            read_all(&path, "9.8.7", 0).expect("journal should be read"),
            [],
        );
    }
}
