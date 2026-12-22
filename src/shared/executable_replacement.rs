//! Detects that the running executable was replaced on disk, as `a update`
//! does, so that a resident process can exec into the new one.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc::{self, UnboundedReceiver};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ExecutableIdentity {
    device: u64,
    inode: u64,
    mode: u32,
}

/// A watch of an executable for its replacement on disk.
pub(crate) struct ReplacementWatch {
    executable: PathBuf,
    /// The file that `replaced` compares against.
    pub(crate) identity: ExecutableIdentity,
    watcher: Option<ExecutableWatcher>,
    startup_replacement_pending: bool,
}

impl ReplacementWatch {
    pub(crate) fn start(executable: &Path) -> io::Result<Self> {
        let identity = ExecutableIdentity::read(executable)?;
        let watcher = create_watcher_or_warn(|| ExecutableWatcher::new(executable));
        // A replacement before the watch was in place raised no event.
        let startup_replacement_pending =
            watcher.is_some() && ExecutableIdentity::read(executable)? != identity;
        Ok(Self {
            executable: executable.to_path_buf(),
            identity,
            watcher,
            startup_replacement_pending,
        })
    }

    /// Completes once the executable is no longer the file `identity` was read
    /// from. Never completes if it cannot be watched.
    pub(crate) async fn replaced(&mut self) {
        wait_for_replacement(
            &self.executable,
            self.identity,
            &mut self.startup_replacement_pending,
            self.watcher.as_mut().map(|watcher| &mut watcher.events),
        )
        .await;
    }
}

struct ExecutableWatcher {
    _watcher: RecommendedWatcher,
    events: UnboundedReceiver<notify::Result<notify::Event>>,
}

impl ExecutableWatcher {
    fn new(executable: &Path) -> anyhow::Result<Self> {
        let (sender, events) = mpsc::unbounded_channel::<notify::Result<notify::Event>>();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = sender.send(event);
        })?;
        register_executable_watches(executable, |path| {
            watcher.watch(path, RecursiveMode::NonRecursive)
        })?;
        Ok(Self {
            _watcher: watcher,
            events,
        })
    }
}

fn executable_watch_directory(executable: &Path) -> anyhow::Result<PathBuf> {
    let executable = fs::canonicalize(executable)?;
    let parent = executable
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| anyhow::anyhow!("executable has no parent directory"))?;
    Ok(parent.to_path_buf())
}

fn register_executable_watches(
    executable: &Path,
    mut register: impl FnMut(&Path) -> notify::Result<()>,
) -> anyhow::Result<()> {
    let launch_directory = executable
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| anyhow::anyhow!("executable has no parent directory"))?;
    let launch_directory = fs::canonicalize(launch_directory)?;
    let target_directory = executable_watch_directory(executable)?;

    register(&launch_directory)?;
    if target_directory != launch_directory {
        register(&target_directory)?;
    }
    register(&fs::canonicalize(executable)?)?;
    Ok(())
}

fn create_watcher_or_warn<T, E>(create: impl FnOnce() -> Result<T, E>) -> Option<T>
where
    E: std::fmt::Display,
{
    match create() {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            tracing::warn!(
                %error,
                "failed to watch the executable; automatic restart is disabled"
            );
            None
        }
    }
}

impl ExecutableIdentity {
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            mode: metadata.mode(),
        })
    }

    pub(crate) fn matches(self, path: &Path) -> io::Result<bool> {
        Ok(self == Self::read(path)?)
    }
}

/// Completes once `executable` is no longer the file `identity` was read from,
/// or at once if `startup_replacement_pending`. Never completes without
/// `events`.
async fn wait_for_replacement(
    executable: &Path,
    identity: ExecutableIdentity,
    startup_replacement_pending: &mut bool,
    events: Option<&mut UnboundedReceiver<notify::Result<notify::Event>>>,
) {
    let Some(events) = events else {
        return std::future::pending().await;
    };

    if std::mem::take(startup_replacement_pending) {
        return;
    }

    loop {
        match events.recv().await {
            Some(Ok(event))
                if event.need_rescan()
                    || event
                        .paths
                        .iter()
                        .any(|path| event_path_may_affect_executable(path, executable)) =>
            {
                if executable_was_replaced(executable, identity) {
                    return;
                }
            }
            Some(Ok(_)) => {}
            Some(Err(error)) => {
                tracing::warn!(%error, "failed to watch the executable");
                if executable_was_replaced(executable, identity) {
                    return;
                }
            }
            None => std::future::pending::<()>().await,
        }
    }
}

fn event_path_matches_executable(event_path: &Path, executable: &Path) -> bool {
    matches!(
        (fs::canonicalize(event_path), fs::canonicalize(executable)),
        (Ok(event_path), Ok(executable)) if event_path == executable
    )
}

fn event_path_may_affect_executable(event_path: &Path, executable: &Path) -> bool {
    if event_path_matches_executable(event_path, executable) {
        return true;
    }

    let event_path = fs::canonicalize(event_path);
    let launch_parent = executable
        .parent()
        .and_then(|parent| fs::canonicalize(parent).ok());
    let target_parent = executable_watch_directory(executable).ok();
    matches!(
        event_path,
        Ok(event_path)
            if launch_parent.as_deref() == Some(event_path.as_path())
                || target_parent.as_deref() == Some(event_path.as_path())
    )
}

fn executable_was_replaced(executable: &Path, identity: ExecutableIdentity) -> bool {
    match identity.matches(executable) {
        Ok(matches) => !matches,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => {
            tracing::warn!(
                executable = %executable.display(),
                error = %error,
                "failed to inspect the executable"
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::time::Duration;

    use rstest::rstest;
    use tokio::sync::mpsc;

    use crate::shared::testing::{ExecutableReplacement, executable_replacement};

    #[rstest]
    #[tokio::test]
    async fn never_completes_when_the_watcher_cannot_be_created(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory: _directory,
            executable,
            replacement,
            identity,
        } = executable_replacement;
        let mut events = super::create_watcher_or_warn(|| {
            Err::<mpsc::UnboundedReceiver<notify::Result<notify::Event>>, _>(io::Error::other(
                "synthetic watcher error",
            ))
        });
        let mut startup_replacement_pending = false;
        let waiting = super::wait_for_replacement(
            &executable,
            identity,
            &mut startup_replacement_pending,
            events.as_mut(),
        );
        fs::rename(&replacement, &executable).expect("replacement should be atomic");

        assert!(
            tokio::time::timeout(Duration::from_millis(1), waiting)
                .await
                .is_err()
        );
    }

    #[rstest]
    #[tokio::test]
    async fn waits_for_a_matching_event_after_the_executable_identity_changes(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory,
            executable,
            replacement,
            identity,
        } = executable_replacement;
        let unrelated = executable.with_file_name("unrelated");
        let (sender, mut events) = mpsc::unbounded_channel();
        let mut startup_replacement_pending = false;
        let waiting = super::wait_for_replacement(
            &executable,
            identity,
            &mut startup_replacement_pending,
            Some(&mut events),
        );
        tokio::pin!(waiting);

        sender
            .send(Ok(
                notify::Event::new(notify::EventKind::Any).add_path(executable.clone())
            ))
            .expect("watch event should be delivered");
        let unchanged_identity = tokio::time::timeout(Duration::from_millis(1), &mut waiting)
            .await
            .is_err();

        fs::rename(&replacement, &executable).expect("replacement should be atomic");
        sender
            .send(Ok(
                notify::Event::new(notify::EventKind::Any).add_path(unrelated)
            ))
            .expect("unrelated watch event should be delivered");
        let unrelated_event = tokio::time::timeout(Duration::from_millis(1), &mut waiting)
            .await
            .is_err();

        sender
            .send(Ok(notify::Event::new(notify::EventKind::Modify(
                notify::event::ModifyKind::Data(notify::event::DataChange::Any),
            ))
            .add_path(directory.path().to_path_buf())))
            .expect("kqueue parent-directory event should be delivered");
        let parent_directory_event = tokio::time::timeout(Duration::from_secs(1), &mut waiting)
            .await
            .is_ok();
        assert_eq!(
            (unchanged_identity, unrelated_event, parent_directory_event),
            (true, true, true),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn rescans_recheck_the_executable_identity(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory: _directory,
            executable,
            replacement,
            identity,
        } = executable_replacement;
        let (sender, mut events) = mpsc::unbounded_channel();
        let mut startup_replacement_pending = false;
        let waiting = super::wait_for_replacement(
            &executable,
            identity,
            &mut startup_replacement_pending,
            Some(&mut events),
        );
        tokio::pin!(waiting);

        fs::rename(&replacement, &executable).expect("replacement should be atomic");
        sender
            .send(Ok(
                notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan)
            ))
            .expect("rescan event should be delivered");
        assert!(
            tokio::time::timeout(Duration::from_secs(1), &mut waiting)
                .await
                .is_ok()
        );
    }

    #[rstest]
    #[tokio::test]
    async fn restarts_immediately_after_replacement_during_watcher_setup(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory: _directory,
            executable,
            identity,
            ..
        } = executable_replacement;
        let (_sender, mut events) = mpsc::unbounded_channel();
        let mut startup_replacement_pending = true;
        let mut waiting = Box::pin(super::wait_for_replacement(
            &executable,
            identity,
            &mut startup_replacement_pending,
            Some(&mut events),
        ));

        let completed = tokio::time::timeout(Duration::from_secs(1), &mut waiting)
            .await
            .is_ok();
        drop(waiting);
        assert_eq!((completed, startup_replacement_pending), (true, false));
    }

    #[rstest]
    #[tokio::test]
    async fn watcher_errors_recheck_the_executable_identity(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory: _directory,
            executable,
            replacement,
            identity,
        } = executable_replacement;
        let (sender, mut events) = mpsc::unbounded_channel();
        let mut startup_replacement_pending = false;
        let waiting = super::wait_for_replacement(
            &executable,
            identity,
            &mut startup_replacement_pending,
            Some(&mut events),
        );
        tokio::pin!(waiting);

        fs::rename(&replacement, &executable).expect("replacement should be atomic");
        sender
            .send(Err(notify::Error::generic("synthetic watcher error")))
            .expect("watcher error should be delivered");
        let completed = tokio::time::timeout(Duration::from_secs(1), &mut waiting)
            .await
            .is_ok();
        assert!(completed);
    }

    #[test]
    fn matches_canonical_event_paths_for_symlinked_executables() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let executable = directory.path().join("a");
        let symlink = directory.path().join("a-link");
        fs::write(&executable, "binary").expect("executable should be written");
        std::os::unix::fs::symlink(&executable, &symlink).expect("symlink should be created");
        let event_path = fs::canonicalize(&executable).expect("event path should be canonical");

        assert!(super::event_path_matches_executable(&event_path, &symlink));
    }

    #[test]
    fn registers_launch_and_target_directories_for_symlinked_executables() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let launch_directory = directory.path().join("bin");
        let target_directory = directory.path().join("libexec");
        fs::create_dir(&launch_directory).expect("launch directory should be created");
        fs::create_dir(&target_directory).expect("target directory should be created");
        let executable = target_directory.join("a");
        let symlink = launch_directory.join("a");
        fs::write(&executable, "binary").expect("executable should be written");
        std::os::unix::fs::symlink(&executable, &symlink).expect("symlink should be created");
        let launch_directory =
            fs::canonicalize(launch_directory).expect("launch directory should be canonical");
        let target_directory =
            fs::canonicalize(target_directory).expect("target directory should be canonical");
        let mut registered_paths = Vec::new();

        super::register_executable_watches(&symlink, |path| {
            registered_paths.push(path.to_path_buf());
            Ok(())
        })
        .expect("watch paths should be registered");

        assert_eq!(
            registered_paths,
            vec![
                launch_directory,
                target_directory.clone(),
                target_directory.join("a"),
            ],
        );
    }

    #[test]
    fn matches_kqueue_directory_events_for_executable_replacement_checks() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let executable = directory.path().join("a");
        fs::write(&executable, "binary").expect("executable should be written");

        assert!(super::event_path_may_affect_executable(
            directory.path(),
            &executable
        ));
    }
}
