use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::infra::process::wait_for_exit_or_readable_fd;
use crate::shared::file_lock::LockedFile;

use super::LockGuard;

pub(crate) const FINISH_ACK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReviewFinishAcknowledgement {
    Completed,
    HandlerRejected,
    UnsavedEditorInput,
}

impl ReviewFinishAcknowledgement {
    pub(crate) fn signal_byte(self) -> u8 {
        match self {
            Self::Completed => b'0',
            Self::HandlerRejected => b'1',
            Self::UnsavedEditorInput => b'2',
        }
    }

    pub(crate) fn from_signal_byte(signal: u8) -> Option<Self> {
        match signal {
            b'0' => Some(Self::Completed),
            b'1' => Some(Self::HandlerRejected),
            b'2' => Some(Self::UnsavedEditorInput),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewFinishReason {
    ExternalRequest,
    RepliesPushed,
    ReplyThreadsResolved,
    PullRequestClosed,
    PullRequestMerged,
}

impl ReviewFinishReason {
    pub(crate) fn signal_byte(self) -> u8 {
        match self {
            Self::ExternalRequest => b'0',
            Self::RepliesPushed => b'p',
            Self::ReplyThreadsResolved => b't',
            Self::PullRequestClosed => b'c',
            Self::PullRequestMerged => b'm',
        }
    }

    pub(crate) fn from_signal_byte(signal: u8) -> Self {
        match signal {
            b'p' => Self::RepliesPushed,
            b't' => Self::ReplyThreadsResolved,
            b'c' => Self::PullRequestClosed,
            b'm' => Self::PullRequestMerged,
            _ => Self::ExternalRequest,
        }
    }

    pub(crate) fn from_completion_signal(signal: u8) -> Option<Self> {
        match signal {
            b'p' | b't' | b'c' | b'm' => Some(Self::from_signal_byte(signal)),
            _ => None,
        }
    }
}

pub(crate) fn finish_request_fifo_path(document_path: &Path) -> PathBuf {
    path_with_suffix(document_path, ".finish")
}

pub(crate) fn finish_ack_fifo_path(document_path: &Path) -> PathBuf {
    path_with_suffix(document_path, ".finish.ack")
}

pub(super) fn path_with_suffix(document_path: &Path, suffix: &str) -> PathBuf {
    let mut path = document_path.as_os_str().to_os_string();
    path.push(suffix);
    path.into()
}

pub(super) fn create_fifo_at_path(fifo_path: &Path) -> super::Result<PathBuf> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    match fs::symlink_metadata(fifo_path) {
        Ok(metadata) if metadata.file_type().is_fifo() => fs::remove_file(fifo_path)?,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "refusing to replace a non-FIFO review signal path",
            )
            .into());
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    let c_path = CString::new(fifo_path.as_os_str().as_bytes()).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("FIFO path contains interior NUL byte: {error}"),
        )
    })?;

    // SAFETY: `c_path` is a valid NUL-terminated C string owned by this scope.
    // Mode 0o600 restricts the FIFO to the current user, matching the access
    // the document itself has.
    let result = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    if result != 0 {
        return Err(io::Error::last_os_error().into());
    }

    Ok(fifo_path.to_path_buf())
}

pub(super) fn remove_fifo_if_present(fifo_path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(fifo_path) {
        Ok(metadata) if metadata.file_type().is_fifo() => fs::remove_file(fifo_path),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "refusing to remove a non-FIFO review signal path",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Opened for writing too: a reader that is its own writer never reaches end of file, which would
/// end every wait on it at once after the other writers close.
pub(crate) fn open_fifo_reader(fifo_path: &Path) -> super::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(fifo_path)?;
    if !file.metadata()?.file_type().is_fifo() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "review signal path is not a FIFO",
        )
        .into());
    }
    Ok(file)
}

/// Fails instead of blocking when no reader has the FIFO open.
pub(super) fn open_fifo_writer(fifo_path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(fifo_path)?;
    if !file.metadata()?.file_type().is_fifo() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "review signal path is not a FIFO",
        ));
    }
    Ok(file)
}

pub(super) fn try_read_fifo_byte(file: &mut File) -> super::Result<Option<u8>> {
    let mut byte = [0_u8; 1];
    match file.read(&mut byte) {
        Ok(bytes_read) => Ok((bytes_read > 0).then_some(byte[0])),
        Err(error)
            if error.kind() == io::ErrorKind::WouldBlock
                || error.kind() == io::ErrorKind::Interrupted =>
        {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) struct ReviewDocumentOperationLock {
    file: LockedFile,
}

impl ReviewDocumentOperationLock {
    pub(crate) fn acquire(document_path: &Path) -> io::Result<Self> {
        let lock_path = LockGuard::lock_path(document_path);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&lock_path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "review lock path is not a regular file",
            ));
        }

        // SAFETY: `file` remains open while this guard owns the exclusive flock.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(io::Error::last_os_error());
        }

        let file = LockedFile::new(file);
        if !LockGuard::is_locked_with_exclusive_file_lock(document_path, &file) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "active review lock changed before it could be acquired",
            ));
        }

        Ok(Self { file })
    }

    pub(crate) fn is_active(&self, document_path: &Path) -> bool {
        LockGuard::is_locked_with_exclusive_file_lock(document_path, &self.file)
    }
}

pub(crate) fn wait_for_finish_ack(reader: &mut File, timeout: Duration) -> io::Result<u8> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut byte = [0_u8; 1];
        match reader.read(&mut byte) {
            Ok(bytes_read) if bytes_read > 0 => return Ok(byte[0]),
            Ok(_) => {}
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "review process did not acknowledge the finish request",
            ));
        }
        wait_for_exit_or_readable_fd(&[], reader.as_raw_fd(), Some(remaining));
    }
}

pub(crate) fn signal_review_finish_and_wait(
    operation_lock: ReviewDocumentOperationLock,
    fifo_path: &Path,
    ack_reader: &mut File,
    signal: u8,
) -> io::Result<u8> {
    super::try_signal_fifo_with_byte(fifo_path, signal)?;
    drop(operation_lock);

    wait_for_finish_ack(ack_reader, FINISH_ACK_TIMEOUT)
}

pub(crate) fn request_review_finish(
    document_path: &Path,
    reason: ReviewFinishReason,
) -> super::Result<bool> {
    let mut document_paths = vec![document_path.to_path_buf()];
    if let Ok(canonical_path) = fs::canonicalize(document_path)
        && canonical_path != document_path
    {
        document_paths.push(canonical_path);
    }

    for document_path in document_paths {
        if request_review_finish_at_path(&document_path, reason)? {
            return Ok(true);
        }
    }

    Ok(false)
}

fn request_review_finish_at_path(
    document_path: &Path,
    reason: ReviewFinishReason,
) -> super::Result<bool> {
    let operation_lock = match ReviewDocumentOperationLock::acquire(document_path) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if !operation_lock.is_active(document_path) {
        return Ok(false);
    }

    let fifo_path = finish_request_fifo_path(document_path);
    let mut ack_reader = open_fifo_reader(&finish_ack_fifo_path(document_path))?;
    let acknowledgement = signal_review_finish_and_wait(
        operation_lock,
        &fifo_path,
        &mut ack_reader,
        reason.signal_byte(),
    )?;
    match ReviewFinishAcknowledgement::from_signal_byte(acknowledgement) {
        Some(ReviewFinishAcknowledgement::Completed) => Ok(true),
        Some(ReviewFinishAcknowledgement::HandlerRejected) => {
            Err(io::Error::other("review completion handler rejected the finish request").into())
        }
        Some(ReviewFinishAcknowledgement::UnsavedEditorInput) => {
            Err(super::HumanInTheLoopError::ReviewEditorUnsavedInput)
        }
        None => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected review finish acknowledgement: {acknowledgement}"),
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::infra::process::FdWake;

    struct ActiveReview {
        _temp_dir: TempDir,
        document_path: PathBuf,
        _review_lock: super::super::LockGuard,
    }

    #[fixture]
    fn active_review() -> ActiveReview {
        let temp_dir = TempDir::new().expect("temporary review directory");
        let document_path = temp_dir.path().join("review.md");
        fs::write(&document_path, "fixture review").expect("write review document");
        let review_lock = super::super::LockGuard::acquire(&document_path)
            .expect("active review lock should be acquired");
        create_fifo_at_path(&finish_request_fifo_path(&document_path))
            .expect("finish FIFO should be created");
        create_fifo_at_path(&finish_ack_fifo_path(&document_path))
            .expect("acknowledgement FIFO should be created");

        ActiveReview {
            _temp_dir: temp_dir,
            document_path,
            _review_lock: review_lock,
        }
    }

    #[test]
    fn reader_stays_quiet_after_a_writer_closes() {
        let directory = tempfile::tempdir().expect("temporary review directory");
        let path =
            create_fifo_at_path(&directory.path().join("signal")).expect("FIFO should be created");
        let reader = open_fifo_reader(&path).expect("FIFO reader should open");
        drop(open_fifo_writer(&path).expect("FIFO writer should open"));

        let wake =
            wait_for_exit_or_readable_fd(&[], reader.as_raw_fd(), Some(Duration::from_millis(50)));

        assert_eq!(wake, FdWake::TimedOut);
    }

    #[test]
    fn ack_written_during_the_wait_wakes_it() {
        let directory = tempfile::tempdir().expect("temporary review directory");
        let path =
            create_fifo_at_path(&directory.path().join("signal")).expect("FIFO should be created");
        let mut reader = open_fifo_reader(&path).expect("FIFO reader should open");
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            super::super::try_signal_fifo_with_byte(&path, b'0').expect("ack should be written");
        });
        let timeout = Duration::from_secs(30);
        let start = Instant::now();

        let ack = wait_for_finish_ack(&mut reader, timeout).map_err(|error| error.kind());
        writer.join().expect("writer thread should finish");

        // A wait that misses the byte still reads it, but only at the deadline.
        assert_eq!((ack, start.elapsed() < timeout), (Ok(b'0'), true));
    }

    #[test]
    fn finish_request_is_a_noop_without_an_active_review() {
        let directory = tempfile::tempdir().expect("temporary review directory");
        let document_path = directory.path().join("threads.md");

        let result = request_review_finish(&document_path, ReviewFinishReason::RepliesPushed)
            .map_err(|error| error.to_string());

        assert_eq!(result, Ok(false));
    }

    #[rstest]
    #[case::external_request_accepted(ReviewFinishReason::ExternalRequest, b'0', b'0', Ok(true))]
    #[case::push_request_accepted(ReviewFinishReason::RepliesPushed, b'p', b'0', Ok(true))]
    #[case::rejected_request(
        ReviewFinishReason::ExternalRequest,
        b'0',
        b'1',
        Err("IO error: review completion handler rejected the finish request".to_owned())
    )]
    #[case::unsaved_editor_input(
        ReviewFinishReason::ExternalRequest,
        b'0',
        b'2',
        Err(
            "The review editor in tmux has unsaved input or is not responding. Save or discard the input in tmux before finishing the review."
                .to_owned()
        )
    )]
    fn finish_request_signals_active_review_and_waits_for_acknowledgement(
        active_review: ActiveReview,
        #[case] reason: ReviewFinishReason,
        #[case] expected_signal: u8,
        #[case] acknowledgement: u8,
        #[case] expected_result: std::result::Result<bool, String>,
    ) {
        let document_path = active_review.document_path;
        let finish_fifo_path = finish_request_fifo_path(&document_path);
        let ack_fifo_path = finish_ack_fifo_path(&document_path);
        let symlink_path = document_path.with_file_name("review-link.md");
        std::os::unix::fs::symlink(&document_path, &symlink_path)
            .expect("document symlink should be created");

        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let review_actor = thread::spawn(move || -> super::super::Result<u8> {
            let mut finish_reader = open_fifo_reader(&finish_fifo_path)?;
            ready_sender
                .send(())
                .map_err(|error| io::Error::other(error.to_string()))?;
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(signal) = try_read_fifo_byte(&mut finish_reader)? {
                    super::super::try_signal_fifo_with_byte(&ack_fifo_path, acknowledgement)?;
                    return Ok(signal);
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "finish request was not received",
                    )
                    .into());
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        ready_receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("review actor should be ready");

        let result = (
            request_review_finish(&symlink_path, reason).map_err(|error| error.to_string()),
            review_actor
                .join()
                .expect("review actor thread")
                .map_err(|_| ()),
        );

        assert_eq!(result, (expected_result, Ok(expected_signal)));
    }
}
