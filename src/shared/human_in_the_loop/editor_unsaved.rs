//! Detects input that the review editor holds but has not written to its document.

use std::fs;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use super::path_with_suffix;

const QUERY_TIMEOUT: Duration = Duration::from_secs(2);

/// Buffers of other types, such as a plugin's scratch buffers, can be modified
/// without holding input that a write would keep.
const UNSAVED_BUFFER_COUNT: &str = "len(filter(getbufinfo({'bufmodified':1}), {_, b -> index(['','acwrite'], getbufvar(b.bufnr,'&buftype')) >= 0}))";

/// The file beside a document that records its editor's RPC address and executable.
pub(super) fn editor_address_path(document_path: &Path) -> PathBuf {
    path_with_suffix(document_path, ".nvim-server")
}

/// The Ex command that makes nvim write [`editor_address_path`].
pub(super) fn record_editor_address_command(document_path: &Path) -> String {
    let path = editor_address_path(document_path);
    // Absolute, because the user's config can change nvim's working directory.
    let path = std::path::absolute(&path).unwrap_or(path);
    let quoted = path.display().to_string().replace('\'', "''");
    format!("call writefile([v:servername, v:progpath], '{quoted}')")
}

/// Whether the review editor of `document_path` holds input that ending the
/// review would discard. An editor that was never recorded or has already
/// exited holds none; one that is reachable but does not answer is assumed to.
pub(crate) fn editor_has_unsaved_input(document_path: &Path) -> bool {
    has_unsaved_input_with(
        document_path,
        |command| crate::infra::process::run_with_timeout(command, QUERY_TIMEOUT),
        |address| UnixStream::connect(address).map(drop),
    )
}

fn has_unsaved_input_with(
    document_path: &Path,
    run: impl FnOnce(Command) -> io::Result<Output>,
    connect: impl FnOnce(&str) -> io::Result<()>,
) -> bool {
    let recorded = match fs::read_to_string(editor_address_path(document_path)) {
        Ok(recorded) => recorded,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
        Err(error) => {
            tracing::warn!(%error, "failed to read the review editor address; assuming unsaved input");
            return true;
        }
    };
    let mut lines = recorded.lines();
    // nvim may still be writing the file.
    let (Some(address), Some(program)) = (lines.next(), lines.next()) else {
        return false;
    };
    let mut command = crate::infra::process::new_command(program);
    command.args(["--server", address, "--remote-expr", UNSAVED_BUFFER_COUNT]);
    let failure = match run(command) {
        Ok(output) => {
            let answer = String::from_utf8_lossy(&output.stdout);
            match answer.trim().parse::<u32>() {
                Ok(count) if output.status.success() => return count > 0,
                _ => format!(
                    "{}, stdout {answer:?}, stderr {:?}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr),
                ),
            }
        }
        Err(error) => error.to_string(),
    };
    // nvim exits with the same status when it is gone and when the evaluation
    // fails, so only the socket tells them apart.
    let editor_is_gone = connect(address).is_err_and(|error| {
        matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
        )
    });
    if editor_is_gone {
        return false;
    }
    tracing::warn!(
        failure,
        "the review editor did not report its modified buffers; assuming unsaved input"
    );
    true
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;

    const RECORDED_EDITOR: &str = indoc! {"
        /run/nvim.sock
        /opt/nvim/bin/nvim
    "};

    struct Draft {
        _directory: TempDir,
        path: PathBuf,
    }

    impl Draft {
        fn record_editor(&self, recorded: &str) {
            fs::write(editor_address_path(&self.path), recorded)
                .expect("editor address should be written");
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

    fn exit_with(code: i32, stdout: &str) -> io::Result<Output> {
        Ok(Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }

    #[rstest]
    #[case::nothing_modified(exit_with(0, "0"), Ok(()), false)]
    #[case::modified_buffers(exit_with(0, "2"), Ok(()), true)]
    #[case::no_answer_in_time(Err(io::ErrorKind::TimedOut.into()), Ok(()), true)]
    #[case::query_cannot_run(Err(io::ErrorKind::NotFound.into()), Ok(()), true)]
    #[case::answer_is_not_a_number(exit_with(0, "E15"), Ok(()), true)]
    #[case::evaluation_failed(exit_with(2, ""), Ok(()), true)]
    #[case::socket_removed(exit_with(2, ""), Err(io::ErrorKind::NotFound.into()), false)]
    #[case::nothing_listening(exit_with(2, ""), Err(io::ErrorKind::ConnectionRefused.into()), false)]
    #[case::socket_state_unknown(exit_with(2, ""), Err(io::ErrorKind::PermissionDenied.into()), true)]
    fn judges_unsaved_input_from_the_editor_answer(
        draft: Draft,
        #[case] query: io::Result<Output>,
        #[case] connection: io::Result<()>,
        #[case] expected: bool,
    ) {
        draft.record_editor(RECORDED_EDITOR);

        assert_eq!(
            has_unsaved_input_with(&draft.path, |_| query, |_| connection),
            expected
        );
    }

    #[rstest]
    #[case::no_address_file(None)]
    #[case::address_file_being_written(Some("/run/nvim.sock\n"))]
    fn finds_nothing_unsaved_without_a_recorded_editor(
        draft: Draft,
        #[case] recorded: Option<&str>,
    ) {
        if let Some(recorded) = recorded {
            draft.record_editor(recorded);
        }

        assert!(!has_unsaved_input_with(
            &draft.path,
            |_| panic!("no editor should be queried"),
            |_| panic!("no socket should be opened"),
        ));
    }

    #[rstest]
    fn assumes_unsaved_input_when_the_address_cannot_be_read(draft: Draft) {
        fs::create_dir(editor_address_path(&draft.path))
            .expect("fixture directory should be created");

        assert!(has_unsaved_input_with(
            &draft.path,
            |_| panic!("no editor should be queried"),
            |_| panic!("no socket should be opened"),
        ));
    }

    #[rstest]
    fn asks_the_recorded_editor_for_its_modified_file_buffers(draft: Draft) {
        draft.record_editor(RECORDED_EDITOR);
        let mut queried = Vec::new();

        has_unsaved_input_with(
            &draft.path,
            |command| {
                queried = std::iter::once(command.get_program())
                    .chain(command.get_args())
                    .map(OsStr::to_owned)
                    .collect();
                exit_with(0, "0")
            },
            |_| Ok(()),
        );

        assert_eq!(
            queried,
            [
                "/opt/nvim/bin/nvim",
                "--server",
                "/run/nvim.sock",
                "--remote-expr",
                UNSAVED_BUFFER_COUNT,
            ]
            .map(OsString::from)
        );
    }

    #[rstest]
    fn quotes_the_address_path_for_nvim() {
        assert_eq!(
            record_editor_address_command(Path::new("/tmp/it's/draft.md")),
            "call writefile([v:servername, v:progpath], '/tmp/it''s/draft.md.nvim-server')"
        );
    }
}
