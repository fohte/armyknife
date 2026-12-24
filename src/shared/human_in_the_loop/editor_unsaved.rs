//! Detects input that the review editor holds but has not written to its document.

use std::fs;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use super::path_with_suffix;
use super::review_finish::FINISH_ACK_TIMEOUT;

const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
// A blocked editor is queried twice before the review process can acknowledge.
const _: () = assert!(2 * QUERY_TIMEOUT.as_millis() < FINISH_ACK_TIMEOUT.as_millis());

/// The msgpack-RPC notification `nvim_input("<Esc>")`, which nvim handles even
/// while a prompt blocks `--remote-expr`. `<CR>` would accept a dialog's default.
const CANCEL_PROMPT: &[u8] = b"\x93\x02\xaanvim_input\x91\xa5<Esc>";

/// Buffers of other types, such as a plugin's scratch buffers, can be modified
/// without holding input that a write would keep.
const UNSAVED_BUFFER_COUNT: &str = "len(filter(getbufinfo({'bufmodified':1}), {_, b -> index(['','acwrite'], getbufvar(b.bufnr,'&buftype')) >= 0}))";

/// The file beside a document that records its editor's RPC address, executable,
/// and process ID.
pub(super) fn editor_address_path(document_path: &Path) -> PathBuf {
    path_with_suffix(document_path, ".nvim-server")
}

/// The Ex command that makes nvim write [`editor_address_path`].
pub(super) fn record_editor_address_command(document_path: &Path) -> String {
    let path = editor_address_path(document_path);
    // Absolute, because the user's config can change nvim's working directory.
    let path = std::path::absolute(&path).unwrap_or(path);
    let quoted = path.display().to_string().replace('\'', "''");
    format!("call writefile([v:servername, v:progpath, getpid()], '{quoted}')")
}

/// What the review editor says about input that ending the review would discard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnsavedInput {
    None,
    Present,
    /// The editor did not answer, so it may hold input.
    Unresponsive,
}

/// Asks the review editor of `document_path`. An editor that was never recorded
/// or has already exited holds no input. An editor that times out is sent
/// `<Esc>` and asked once more.
pub(crate) fn editor_unsaved_input(document_path: &Path) -> UnsavedInput {
    unsaved_input_with(
        document_path,
        |command| crate::infra::process::run_with_timeout(command, QUERY_TIMEOUT),
        |address| UnixStream::connect(address),
        crate::infra::process::is_process_alive,
    )
}

fn unsaved_input_with<S: Write>(
    document_path: &Path,
    mut run: impl FnMut(Command) -> io::Result<Output>,
    mut connect: impl FnMut(&str) -> io::Result<S>,
    is_alive: impl FnOnce(u32) -> bool,
) -> UnsavedInput {
    let recorded = match fs::read_to_string(editor_address_path(document_path)) {
        Ok(recorded) => recorded,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return UnsavedInput::None,
        Err(error) => {
            tracing::warn!(%error, "failed to read the review editor address");
            return UnsavedInput::Unresponsive;
        }
    };
    let mut lines = recorded.lines();
    // nvim may still be writing the file.
    let (Some(address), Some(program)) = (lines.next(), lines.next()) else {
        return UnsavedInput::None;
    };
    let pid = lines.next().and_then(|line| line.parse::<u32>().ok());
    let mut query = || -> io::Result<u32> {
        let mut command = crate::infra::process::new_command(program);
        command.args(["--server", address, "--remote-expr", UNSAVED_BUFFER_COUNT]);
        let output = run(command)?;
        let answer = String::from_utf8_lossy(&output.stdout);
        match answer.trim().parse::<u32>() {
            Ok(count) if output.status.success() => Ok(count),
            _ => Err(io::Error::other(format!(
                "{}, stdout {answer:?}, stderr {:?}",
                output.status,
                String::from_utf8_lossy(&output.stderr),
            ))),
        }
    };
    let answer = match query() {
        // nvim does not evaluate the query while a prompt waits for a key.
        Err(timeout) if timeout.kind() == io::ErrorKind::TimedOut => {
            match connect(address).and_then(|mut editor| editor.write_all(CANCEL_PROMPT)) {
                Ok(()) => query(),
                Err(error) => Err(io::Error::other(format!(
                    "{timeout}; failed to send <Esc>: {error}"
                ))),
            }
        }
        answer => answer,
    };
    let failure = match answer {
        Ok(0) => return UnsavedInput::None,
        Ok(_) => return UnsavedInput::Present,
        Err(error) => error,
    };
    // nvim exits with the same status when it is gone and when the evaluation
    // fails. A refused connection does not prove it is gone either: macOS also
    // refuses once the backlog of a hung nvim is full.
    let editor_is_gone = connect(address).is_err_and(|error| {
        matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
        )
    }) && !pid.is_some_and(is_alive);
    if editor_is_gone {
        return UnsavedInput::None;
    }
    tracing::warn!(%failure, "the review editor did not report its modified buffers");
    UnsavedInput::Unresponsive
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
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

    fn timed_out() -> io::Result<Output> {
        Err(io::ErrorKind::TimedOut.into())
    }

    #[derive(Clone, Copy)]
    enum Socket {
        Listening,
        ConnectFails(io::ErrorKind),
        WriteFails(io::ErrorKind),
    }

    struct Connection<'a> {
        sent: &'a RefCell<Vec<u8>>,
        socket: Socket,
    }

    impl Write for Connection<'_> {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            if let Socket::WriteFails(kind) = self.socket {
                return Err(kind.into());
            }
            self.sent.borrow_mut().extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[derive(Debug, PartialEq)]
    struct Judgement {
        unsaved: UnsavedInput,
        unused_answers: usize,
        sent: Vec<u8>,
    }

    const NOTHING: &[u8] = b"";
    const ESC: &[u8] = b"\x93\x02\xaanvim_input\x91\xa5<Esc>";

    use UnsavedInput::{None as Clean, Present, Unresponsive};

    #[rstest]
    #[case::nothing_modified(vec![exit_with(0, "0")], Socket::Listening, Clean, NOTHING)]
    #[case::modified_buffers(vec![exit_with(0, "2")], Socket::Listening, Present, NOTHING)]
    #[case::prompt_cancelled_unmodified(vec![timed_out(), exit_with(0, "0")], Socket::Listening, Clean, ESC)]
    #[case::prompt_cancelled_modified(vec![timed_out(), exit_with(0, "1")], Socket::Listening, Present, ESC)]
    #[case::still_no_answer(vec![timed_out(), timed_out()], Socket::Listening, Unresponsive, ESC)]
    #[case::esc_cannot_be_sent(vec![timed_out()], Socket::WriteFails(io::ErrorKind::BrokenPipe), Unresponsive, NOTHING)]
    #[case::timed_out_and_gone(vec![timed_out()], Socket::ConnectFails(io::ErrorKind::ConnectionRefused), Clean, NOTHING)]
    #[case::query_cannot_run(vec![Err(io::ErrorKind::NotFound.into())], Socket::Listening, Unresponsive, NOTHING)]
    #[case::answer_is_not_a_number(vec![exit_with(0, "E15")], Socket::Listening, Unresponsive, NOTHING)]
    #[case::evaluation_failed(vec![exit_with(2, "")], Socket::Listening, Unresponsive, NOTHING)]
    #[case::socket_removed(vec![exit_with(2, "")], Socket::ConnectFails(io::ErrorKind::NotFound), Clean, NOTHING)]
    #[case::nothing_listening(vec![exit_with(2, "")], Socket::ConnectFails(io::ErrorKind::ConnectionRefused), Clean, NOTHING)]
    #[case::socket_state_unknown(vec![exit_with(2, "")], Socket::ConnectFails(io::ErrorKind::PermissionDenied), Unresponsive, NOTHING)]
    fn judges_unsaved_input_from_the_editor_answer(
        draft: Draft,
        #[case] answers: Vec<io::Result<Output>>,
        #[case] socket: Socket,
        #[case] unsaved: UnsavedInput,
        #[case] sent: &[u8],
    ) {
        draft.record_editor(RECORDED_EDITOR);
        let mut answers = answers.into_iter();
        let written = RefCell::new(Vec::new());

        let judged = unsaved_input_with(
            &draft.path,
            |_| answers.next().expect("no further query should be made"),
            |_| match socket {
                Socket::ConnectFails(kind) => Err(kind.into()),
                _ => Ok(Connection {
                    sent: &written,
                    socket,
                }),
            },
            |_| panic!("no process ID is recorded"),
        );

        assert_eq!(
            Judgement {
                unsaved: judged,
                unused_answers: answers.len(),
                sent: written.into_inner(),
            },
            Judgement {
                unsaved,
                unused_answers: 0,
                sent: sent.to_vec(),
            }
        );
    }

    #[rstest]
    #[case::hung_and_refusing(timed_out(), io::ErrorKind::ConnectionRefused, true, Unresponsive)]
    #[case::running_without_a_socket(exit_with(2, ""), io::ErrorKind::NotFound, true, Unresponsive)]
    #[case::exited(exit_with(2, ""), io::ErrorKind::ConnectionRefused, false, Clean)]
    fn treats_a_refusing_editor_as_gone_only_after_its_process_exits(
        draft: Draft,
        #[case] answer: io::Result<Output>,
        #[case] refusal: io::ErrorKind,
        #[case] alive: bool,
        #[case] expected: UnsavedInput,
    ) {
        draft.record_editor(indoc! {"
            /run/nvim.sock
            /opt/nvim/bin/nvim
            4242
        "});
        let mut answer = Some(answer);
        let mut checked = None;

        let unsaved = unsaved_input_with(
            &draft.path,
            |_| answer.take().expect("no further query should be made"),
            |_| -> io::Result<io::Sink> { Err(refusal.into()) },
            |pid| {
                checked = Some(pid);
                alive
            },
        );

        assert_eq!((unsaved, checked), (expected, Some(4242)));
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

        assert_eq!(
            unsaved_input_with(
                &draft.path,
                |_| panic!("no editor should be queried"),
                |_| -> io::Result<io::Sink> { panic!("no socket should be opened") },
                |_| panic!("no process should be checked"),
            ),
            Clean
        );
    }

    #[rstest]
    fn treats_an_unreadable_address_as_unresponsive(draft: Draft) {
        fs::create_dir(editor_address_path(&draft.path))
            .expect("fixture directory should be created");

        assert_eq!(
            unsaved_input_with(
                &draft.path,
                |_| panic!("no editor should be queried"),
                |_| -> io::Result<io::Sink> { panic!("no socket should be opened") },
                |_| panic!("no process should be checked"),
            ),
            Unresponsive
        );
    }

    #[rstest]
    fn asks_the_recorded_editor_for_its_modified_file_buffers(draft: Draft) {
        draft.record_editor(RECORDED_EDITOR);
        let mut queried = Vec::new();

        unsaved_input_with(
            &draft.path,
            |command| {
                queried = std::iter::once(command.get_program())
                    .chain(command.get_args())
                    .map(OsStr::to_owned)
                    .collect();
                exit_with(0, "0")
            },
            |_| Ok(io::sink()),
            |_| panic!("no process should be checked"),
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
            "call writefile([v:servername, v:progpath, getpid()], '/tmp/it''s/draft.md.nvim-server')"
        );
    }
}
