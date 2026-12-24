//! Ends a review whose editor does not answer, discarding what it holds.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeDelta, Utc};

use crate::infra::process::ProcessStartInfo;

use super::editor_unsaved::editor_address_path;
use super::path_with_suffix;

/// The record of an editor moved aside so that the review process ends the
/// review without asking the editor. Dropping it puts the record back, because
/// a missing record reads as no unsaved input.
pub(crate) struct DiscardedEditor {
    record: PathBuf,
    hidden: PathBuf,
}

impl DiscardedEditor {
    /// Returns `None` when there is no record to move.
    pub(crate) fn discard(document_path: &Path) -> io::Result<Option<Self>> {
        let record = editor_address_path(document_path);
        let hidden = path_with_suffix(&record, ".discarded");
        // Renaming keeps the modification time, which `kill` compares with.
        match fs::rename(&record, &hidden) {
            Ok(()) => Ok(Some(Self { record, hidden })),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Kills `nvim --embed`, which outlives the TUI that the review process
    /// kills. Call only once the review has ended: the TUI would otherwise exit
    /// by itself, as if the user had closed it.
    pub(crate) fn kill(self) {
        self.kill_with(
            crate::infra::process::process_start_info,
            crate::infra::process::send_signal_to_process,
        );
    }

    fn kill_with(
        self,
        start_info: impl FnOnce(u32) -> Option<ProcessStartInfo>,
        send_signal: impl FnOnce(u32, &str, i32) -> io::Result<bool>,
    ) {
        let recorded = fs::read_to_string(&self.hidden)
            .and_then(|recorded| Ok((recorded, fs::metadata(&self.hidden)?.modified()?)));
        // Removed here so that dropping does not put it back.
        if let Err(error) = fs::remove_file(&self.hidden) {
            tracing::warn!(%error, "failed to remove the discarded editor record");
        }
        let (recorded, recorded_at) = match recorded {
            Ok(recorded) => recorded,
            Err(error) => {
                tracing::warn!(%error, "failed to read the discarded editor record; leaving nvim running");
                return;
            }
        };
        let Some(pid) = recorded.lines().nth(2).and_then(|line| line.parse().ok()) else {
            tracing::warn!("no editor process ID is recorded; leaving nvim running");
            return;
        };
        // Already gone.
        let Some(process) = start_info(pid) else {
            return;
        };
        // A process that started after the record was written reuses the ID.
        let resolution =
            TimeDelta::milliseconds(1).max(crate::infra::process::process_start_time_resolution());
        if process
            .started_at
            .signed_duration_since(DateTime::<Utc>::from(recorded_at))
            > resolution
        {
            tracing::warn!(
                pid,
                "the recorded editor process ID was reused; not killing it"
            );
            return;
        }
        if let Err(error) = send_signal(pid, &process.token, libc::SIGKILL) {
            tracing::warn!(%error, pid, "failed to kill the unresponsive editor");
        }
    }
}

impl Drop for DiscardedEditor {
    fn drop(&mut self) {
        match fs::rename(&self.hidden, &self.record) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, "failed to restore the review editor record");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;

    const RECORDED_PROCESS: &str = indoc! {"
        /run/nvim.sock
        /opt/nvim/bin/nvim
        4242
    "};

    const RECORDED_WITHOUT_PROCESS: &str = indoc! {"
        /run/nvim.sock
        /opt/nvim/bin/nvim
    "};

    struct Draft {
        _directory: TempDir,
        path: PathBuf,
    }

    /// What happened to a discarded record and which signals were sent.
    #[derive(Debug, PartialEq)]
    struct Outcome {
        record: Option<String>,
        hidden: bool,
        signals: Vec<(u32, String, i32)>,
    }

    impl Draft {
        fn record_editor(&self, recorded: &str) {
            fs::write(editor_address_path(&self.path), recorded)
                .expect("editor address should be written");
        }

        fn outcome(&self, signals: Vec<(u32, String, i32)>) -> Outcome {
            let record = editor_address_path(&self.path);
            Outcome {
                hidden: path_with_suffix(&record, ".discarded").exists(),
                record: fs::read_to_string(record).ok(),
                signals,
            }
        }
    }

    #[fixture]
    fn draft() -> Draft {
        let directory = TempDir::new().expect("fixture directory should be created");
        let path = directory.path().join("draft.md");
        Draft {
            _directory: directory,
            path,
        }
    }

    #[rstest]
    fn puts_the_record_back_unless_the_editor_is_killed(draft: Draft) {
        draft.record_editor(RECORDED_PROCESS);
        let discarded =
            DiscardedEditor::discard(&draft.path).expect("record should be moved aside");
        let while_discarded = draft.outcome(Vec::new());

        drop(discarded);

        assert_eq!(
            (while_discarded, draft.outcome(Vec::new())),
            (
                Outcome {
                    record: None,
                    hidden: true,
                    signals: Vec::new(),
                },
                Outcome {
                    record: Some(RECORDED_PROCESS.to_owned()),
                    hidden: false,
                    signals: Vec::new(),
                },
            )
        );
    }

    #[rstest]
    fn discards_nothing_without_a_record(draft: Draft) {
        let discarded =
            DiscardedEditor::discard(&draft.path).expect("a missing record should be accepted");

        assert!(discarded.is_none());
    }

    #[rstest]
    #[case::started_before_the_record(
        RECORDED_PROCESS,
        Some(-60),
        vec![(4242, "token".to_owned(), libc::SIGKILL)]
    )]
    #[case::reused_process_id(RECORDED_PROCESS, Some(60), Vec::new())]
    #[case::already_exited(RECORDED_PROCESS, None, Vec::new())]
    #[case::no_process_id(RECORDED_WITHOUT_PROCESS, Some(-60), Vec::new())]
    fn kills_only_the_recorded_editor_process(
        draft: Draft,
        #[case] recorded: &str,
        #[case] started_seconds_after_record: Option<i64>,
        #[case] expected: Vec<(u32, String, i32)>,
    ) {
        draft.record_editor(recorded);
        let recorded_at = DateTime::<Utc>::from(
            fs::metadata(editor_address_path(&draft.path))
                .and_then(|metadata| metadata.modified())
                .expect("record should have a modification time"),
        );
        let mut signals = Vec::new();

        DiscardedEditor::discard(&draft.path)
            .expect("record should be moved aside")
            .expect("record should exist")
            .kill_with(
                |_| {
                    started_seconds_after_record.map(|seconds| ProcessStartInfo {
                        token: "token".to_owned(),
                        started_at: recorded_at + TimeDelta::seconds(seconds),
                    })
                },
                |pid, token, signal| {
                    signals.push((pid, token.to_owned(), signal));
                    Ok(true)
                },
            );

        assert_eq!(
            draft.outcome(signals),
            Outcome {
                record: None,
                hidden: false,
                signals: expected,
            }
        );
    }
}
