use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::io;
use std::path::Path;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time;

use crate::infra::process;
use crate::shared::executable_replacement::ExecutableIdentity;

pub(super) const SERVER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const RESTART_MARKER: &str = "ARMYKNIFE_WATCH_WEB_RESTART";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ServerOutcome {
    Exited,
    Restart,
}

pub(super) async fn wait_for_server_or_restart<S, R, E>(
    server: S,
    replacement: R,
    restart_sender: watch::Sender<bool>,
    shutdown_timeout: Duration,
) -> Result<ServerOutcome, E>
where
    S: Future<Output = Result<(), E>>,
    R: Future<Output = ()>,
{
    tokio::pin!(server);

    tokio::select! {
        result = &mut server => {
            result?;
            Ok(ServerOutcome::Exited)
        }
        () = replacement => {
            restart_sender.send_replace(true);
            match time::timeout(shutdown_timeout, &mut server).await {
                Ok(result) => result?,
                Err(_) => tracing::warn!(
                    timeout = ?shutdown_timeout,
                    "watch-web servers did not shut down before the restart deadline"
                ),
            }
            Ok(ServerOutcome::Restart)
        }
    }
}

pub(super) fn is_restarted_process() -> bool {
    std::env::var_os(RESTART_MARKER).as_deref() == Some(OsStr::new("1"))
}

pub(super) fn exec_replacement_if_changed<E>(
    executable: &Path,
    initial_identity: ExecutableIdentity,
    args: &[OsString],
    exec: E,
) -> io::Result<bool>
where
    E: FnOnce(&Path, &[OsString], &[(&str, &str)]) -> io::Result<()>,
{
    if initial_identity.matches(executable)? {
        return Ok(false);
    }

    exec(executable, args, &[(RESTART_MARKER, "1")])?;
    Ok(true)
}

pub(super) fn exec_replacement(
    executable: &Path,
    initial_identity: ExecutableIdentity,
    args: &[OsString],
) -> io::Result<bool> {
    exec_replacement_if_changed(
        executable,
        initial_identity,
        args,
        |path, args, extra_env| {
            crate::shared::run_journal::record_exec_handoff();
            Err(process::exec_replace_with_env(path, args, extra_env))
        },
    )
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::io;
    use std::time::Duration;

    use rstest::rstest;
    use tokio::sync::mpsc;
    use tokio::sync::{oneshot, watch};

    use super::ServerOutcome;
    use crate::shared::executable_replacement::{create_watcher_or_warn, wait_for_replacement};
    use crate::shared::testing::{ExecutableReplacement, executable_replacement};

    #[rstest]
    #[case::graceful_shutdown(true)]
    #[case::shutdown_deadline(false)]
    #[tokio::test]
    async fn continues_restarting_after_shutdown_or_deadline(#[case] shutdown_on_signal: bool) {
        let (restart_sender, restart_receiver) = watch::channel(false);
        let mut server_receiver = restart_receiver.clone();
        let server = async move {
            if shutdown_on_signal {
                server_receiver.changed().await.map_err(io::Error::other)?;
                Ok(())
            } else {
                std::future::pending::<io::Result<()>>().await
            }
        };
        let result = super::wait_for_server_or_restart(
            server,
            async {},
            restart_sender,
            if shutdown_on_signal {
                Duration::from_secs(1)
            } else {
                Duration::from_millis(1)
            },
        )
        .await;

        assert_eq!(
            (
                result.expect("shutdown deadline should permit restart"),
                *restart_receiver.borrow()
            ),
            (ServerOutcome::Restart, true),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn keeps_serving_without_automatic_restart_when_watcher_creation_fails(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory: _directory,
            executable,
            replacement,
            identity,
        } = executable_replacement;
        let mut events = create_watcher_or_warn(|| {
            Err::<mpsc::UnboundedReceiver<notify::Result<notify::Event>>, _>(io::Error::other(
                "synthetic watcher error",
            ))
        });
        let watcher_unavailable = events.is_none();
        let (server_exit_sender, server_exit_receiver) = oneshot::channel();
        let server = async move {
            server_exit_receiver.await.map_err(io::Error::other)?;
            Ok::<_, io::Error>(())
        };
        let (restart_sender, restart_receiver) = watch::channel(false);
        let mut startup_replacement_pending = false;
        let replacement_wait = wait_for_replacement(
            &executable,
            identity,
            &mut startup_replacement_pending,
            events.as_mut(),
        );
        let waiting = super::wait_for_server_or_restart(
            server,
            replacement_wait,
            restart_sender,
            Duration::from_secs(1),
        );
        tokio::pin!(waiting);

        let server_keeps_running_before_replacement =
            tokio::time::timeout(Duration::from_millis(1), &mut waiting)
                .await
                .is_err();
        fs::rename(&replacement, &executable).expect("replacement should be atomic");
        let server_keeps_running_after_replacement =
            tokio::time::timeout(Duration::from_millis(1), &mut waiting)
                .await
                .is_err();
        server_exit_sender
            .send(())
            .expect("server should stay active until its shutdown signal");
        let outcome = tokio::time::timeout(Duration::from_secs(1), &mut waiting)
            .await
            .expect("server shutdown should complete")
            .expect("server shutdown should succeed");

        assert_eq!(
            (
                watcher_unavailable,
                server_keeps_running_before_replacement,
                server_keeps_running_after_replacement,
                outcome,
                *restart_receiver.borrow()
            ),
            (true, true, true, ServerOutcome::Exited, false),
        );
    }

    #[rstest]
    fn passes_the_replacement_path_arguments_and_marker_to_exec(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory: _directory,
            executable,
            replacement,
            identity,
        } = executable_replacement;
        fs::rename(&replacement, &executable).expect("replacement should be atomic");

        let args = [OsString::from("agent"), OsString::from("watch-web")];
        let mut observed = None;
        let result = super::exec_replacement_if_changed(
            &executable,
            identity,
            &args,
            |path, args, extra_env| {
                observed = Some((
                    path.to_path_buf(),
                    args.to_vec(),
                    extra_env
                        .iter()
                        .map(|(key, value)| (key.to_string(), value.to_string()))
                        .collect::<Vec<_>>(),
                ));
                Err(io::Error::other("exec boundary is captured in this test"))
            },
        );

        assert_eq!(
            (result.is_err(), observed),
            (
                true,
                Some((
                    executable,
                    args.to_vec(),
                    vec![("ARMYKNIFE_WATCH_WEB_RESTART".to_owned(), "1".to_owned(),),],
                )),
            ),
        );
    }
}
