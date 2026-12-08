use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use notify::{RecommendedWatcher, Watcher};

use super::{ReceiptState, read_state, write_state};
use crate::shared::file_watch::register_files_and_directories;

pub(super) fn should_process_receipt_event(event: &notify::Result<notify::Event>) -> bool {
    match event {
        Ok(event) => !event.kind.is_access(),
        Err(_) => true,
    }
}

pub(super) fn event_forces_transcript_read(
    event: &notify::Event,
    transcript_path: Option<&Path>,
) -> bool {
    event.need_rescan()
        || event
            .paths
            .iter()
            .any(|event_path| transcript_path == Some(event_path.as_path()))
}

pub(super) fn transcript_needs_read(
    force_read: bool,
    previous_snapshot: Option<TranscriptSnapshot>,
    current_snapshot: Option<TranscriptSnapshot>,
) -> bool {
    force_read || previous_snapshot != current_snapshot
}

/// Identifies transcript changes behind unnamed events from the parent directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TranscriptSnapshot {
    device: u64,
    inode: u64,
    length: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
}

impl TranscriptSnapshot {
    pub(super) fn read(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        metadata.is_file().then_some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified_seconds: metadata.mtime(),
            modified_nanoseconds: metadata.mtime_nsec(),
        })
    }
}

pub(super) fn receipt_watch_files(
    directory: &Path,
    transcript_path: Option<&Path>,
) -> Vec<PathBuf> {
    let mut files = vec![directory.join("state.json"), directory.join("pending")];
    if let Some(transcript_path) = transcript_path {
        files.push(transcript_path.to_path_buf());
    }
    files
}

pub(super) fn receipt_watch_directories(directory: &Path) -> Vec<PathBuf> {
    [Some(directory), directory.parent()]
        .into_iter()
        .flatten()
        .map(Path::to_path_buf)
        .collect()
}

pub(super) fn register_receipt_watches(
    directory: &Path,
    transcript_path: Option<&Path>,
    watcher: &mut RecommendedWatcher,
) -> notify::Result<()> {
    register_files_and_directories(
        &receipt_watch_files(directory, transcript_path),
        &receipt_watch_directories(directory),
        |path, mode| watcher.watch(path, mode),
    )
}

pub(super) fn write_state_if_changed(directory: &Path, state: &ReceiptState) -> Result<bool> {
    if read_state(directory).as_ref() == Some(state) {
        return Ok(false);
    }
    write_state(directory, state)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use notify::event::{AccessKind, AccessMode, DataChange, Flag, ModifyKind};
    use notify::{Event, EventKind};
    use rstest::{fixture, rstest};

    use super::{
        TranscriptSnapshot, event_forces_transcript_read, receipt_watch_directories,
        receipt_watch_files, should_process_receipt_event, transcript_needs_read,
        write_state_if_changed,
    };
    use crate::commands::agent::bg::receipt::{ReceiptState, write_state};

    struct ReceiptFixture {
        _temporary: tempfile::TempDir,
        directory: PathBuf,
        transcript: PathBuf,
    }

    #[fixture]
    fn receipt_fixture() -> ReceiptFixture {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("receipts");
        let directory = root.join("session-fixture").join("tool-fixture");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("pending"), "").unwrap();
        let transcript_directory = temporary.path().join("transcripts");
        fs::create_dir(&transcript_directory).unwrap();
        let transcript = transcript_directory.join("rollout.jsonl");
        fs::write(&transcript, "fixture transcript").unwrap();
        ReceiptFixture {
            _temporary: temporary,
            directory,
            transcript,
        }
    }

    #[rstest]
    fn receipt_monitor_selects_only_the_state_pending_and_transcript_files(
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;

        assert_eq!(
            (
                receipt_watch_files(&fixture.directory, Some(&fixture.transcript)),
                receipt_watch_directories(&fixture.directory),
            ),
            (
                vec![
                    fixture.directory.join("state.json"),
                    fixture.directory.join("pending"),
                    fixture.transcript,
                ],
                vec![
                    fixture.directory.clone(),
                    fixture.directory.parent().unwrap().to_path_buf(),
                ],
            ),
        );
    }

    #[rstest]
    #[case::transcript_file("transcript", true)]
    #[case::state_file("state", false)]
    #[case::receipt_directory("receipt-directory", false)]
    #[case::transcript_parent("transcript-parent", false)]
    #[case::unrelated_path("unrelated", false)]
    fn transcript_file_events_request_a_read(
        #[case] target: &str,
        #[case] expected: bool,
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        let path = match target {
            "state" => fixture.directory.join("state.json"),
            "transcript" => fixture.transcript.clone(),
            "receipt-directory" => fixture.directory.clone(),
            "transcript-parent" => fixture.transcript.parent().unwrap().to_path_buf(),
            "unrelated" => fixture.directory.join("notes.md"),
            _ => unreachable!("case target must be recognized"),
        };
        let event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any))).add_path(path);

        assert_eq!(
            event_forces_transcript_read(&event, Some(&fixture.transcript)),
            expected,
        );
    }

    #[rstest]
    #[case::unchanged(false)]
    #[case::same_size_replacement(true)]
    fn transcript_metadata_detects_replacement_without_size_change(
        #[case] replace: bool,
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        let original = TranscriptSnapshot::read(&fixture.transcript).unwrap();
        if replace {
            let replacement = fixture.transcript.with_file_name("replacement.jsonl");
            fs::write(&replacement, "changed transcript").unwrap();
            fs::rename(replacement, &fixture.transcript).unwrap();
        }
        let current = TranscriptSnapshot::read(&fixture.transcript);

        assert_eq!(
            transcript_needs_read(false, Some(original), current),
            replace
        );
    }

    #[test]
    fn rescan_events_request_a_transcript_read() {
        let event = Event::new(EventKind::Other).set_flag(Flag::Rescan);

        assert_eq!(event_forces_transcript_read(&event, None), true);
    }

    #[rstest]
    #[case::open(AccessKind::Open(AccessMode::Read))]
    #[case::close(AccessKind::Close(AccessMode::Read))]
    fn receipt_access_events_do_not_reenter_the_wait_loop(#[case] access_kind: AccessKind) {
        assert_eq!(
            should_process_receipt_event(&Ok(Event::new(EventKind::Access(access_kind)))),
            false,
        );
    }

    #[rstest]
    fn unchanged_receipt_state_is_not_written_after_its_own_event(receipt_fixture: ReceiptFixture) {
        let fixture = receipt_fixture;
        let state = ReceiptState::Deferred {
            transcript_path: fixture.transcript,
            turn_id: "turn-fixture".to_owned(),
            transcript_size: Some(18),
        };
        write_state(&fixture.directory, &state).unwrap();
        let before = fs::read(fixture.directory.join("state.json")).unwrap();

        let wrote = write_state_if_changed(&fixture.directory, &state).unwrap();

        assert_eq!(
            (
                wrote,
                fs::read(fixture.directory.join("state.json")).unwrap()
            ),
            (false, before)
        );
    }
}
