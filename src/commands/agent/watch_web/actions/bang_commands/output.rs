//! Streams the output of the running commands of a session.

use std::collections::HashSet;
use std::convert::Infallible;
use std::fs::File;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;

use axum::extract::{Path as RoutePath, State};
use axum::response::Response;
use axum::response::sse::Event;
use futures_util::StreamExt;
use futures_util::stream::{self, FuturesUnordered, Stream};
use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use super::super::ActionState;
use super::OUTPUT_TAIL_BYTES;
use super::runs::{CommandRuns, RunningCommand};
use crate::commands::agent::watch_web::messages::{sse_response, stop_on_shutdown};
use crate::shared::output_tail::read_file_tail;

// The least time between two reads, and so between two updates, of one command.
const SEND_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutputUpdate {
    run_id: String,
    output: String,
}

/// One connection for a session: a browser allows only a few at once over HTTP/1.1.
pub(in crate::commands::agent::watch_web::actions) async fn output_events(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Response {
    let events = output_updates(state.command_runs, id).map(|update| {
        Ok::<_, Infallible>(Event::default().data(serde_json::json!(update).to_string()))
    });
    sse_response(stop_on_shutdown(events, state.restart_shutdown))
}

/// The output of each running command of the session, now and after every change.
fn output_updates(
    runs: CommandRuns,
    session_id: String,
) -> impl Stream<Item = OutputUpdate> + Send + 'static {
    let (sender, receiver) = mpsc::channel(1);
    tokio::spawn(async move {
        tokio::select! {
            // The client left.
            () = sender.closed() => {}
            () = follow_session(runs, session_id, &sender) => {}
        }
    });
    stream::unfold(receiver, |mut receiver| async move {
        receiver.recv().await.map(|update| (update, receiver))
    })
}

async fn follow_session(
    runs: CommandRuns,
    session_id: String,
    updates: &mpsc::Sender<OutputUpdate>,
) {
    let mut running = runs.subscribe();
    let mut followed = HashSet::new();
    let mut following = FuturesUnordered::new();
    loop {
        // Cloned to release the list: `output_path` locks the runs, which are locked while the
        // list is written, so holding both here would deadlock.
        let listed = running.borrow_and_update().clone();
        for run in &listed {
            if run.session_id == session_id
                && followed.insert(run.run_id.clone())
                && let Some(path) = runs.output_path(&run.run_id)
            {
                following.push(follow_run(
                    run.run_id.clone(),
                    path,
                    runs.subscribe(),
                    updates.clone(),
                ));
            }
        }
        tokio::select! {
            Some(()) = following.next() => {}
            changed = running.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

/// Sends the output of one run until it leaves the list of running commands.
async fn follow_run(
    run_id: String,
    mut output_path: watch::Receiver<Option<PathBuf>>,
    mut running: watch::Receiver<Vec<RunningCommand>>,
    updates: mpsc::Sender<OutputUpdate>,
) {
    let ended = async {
        // An error means that nothing can list the run anymore.
        let _ = running
            .wait_for(|running| running.iter().all(|run| run.run_id != run_id))
            .await;
    };
    tokio::pin!(ended);
    let published = async {
        output_path
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|path| path.clone())
    };
    let path = tokio::select! {
        path = published => path,
        // A command cancelled before it started has no output.
        () = &mut ended => None,
    };
    let Some(path) = path else { return };
    // Held open, so that the end of the output can be read after the command has removed the
    // file. A command that has already removed it has nothing left to show while running.
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                tracing::warn!(%error, "failed to open command output");
            }
            return;
        }
    };
    let (changed, mut changes) = mpsc::channel(1);
    // Only the file: its parent is the shared temporary directory.
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if !event.is_ok_and(|event| event.kind.is_access()) {
            // A change that is already waiting makes the file be read again.
            let _ = changed.try_send(());
        }
    })
    .and_then(|mut watcher| {
        watcher.watch(&path, RecursiveMode::NonRecursive)?;
        Ok(watcher)
    });
    let _watcher = match watcher {
        Ok(watcher) => Some(watcher),
        Err(error) => {
            if path.exists() {
                tracing::warn!(%error, "failed to watch command output");
            }
            None
        }
    };

    let mut sent = String::new();
    let mut last = false;
    loop {
        // A read fails if the command empties the file meanwhile, which is another change.
        if let Ok(tail) = read_file_tail(&mut file, OUTPUT_TAIL_BYTES)
            && tail.text != sent
        {
            sent.clone_from(&tail.text);
            let update = OutputUpdate {
                run_id: run_id.clone(),
                output: tail.text,
            };
            if updates.send(update).await.is_err() {
                return;
            }
        }
        if last {
            return;
        }
        // Bounds the reads, also while the tail stays the same. No state is checked during it.
        // ast-grep-ignore: no-polling-timer
        tokio::time::sleep(SEND_INTERVAL).await;
        tokio::select! {
            Some(()) = changes.recv() => {}
            () = &mut ended => last = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::time::{Duration, Instant};

    use futures_util::StreamExt;
    use futures_util::stream::Stream;
    use indoc::indoc;
    use tempfile::NamedTempFile;

    use super::super::control::Shell;
    use super::super::runs::{ActiveRun, CommandRuns, NewRun};
    use super::{OutputUpdate, SEND_INTERVAL, output_updates};

    type Updates = Pin<Box<dyn Stream<Item = OutputUpdate>>>;

    fn updates(runs: &CommandRuns) -> Updates {
        Box::pin(output_updates(runs.clone(), "sample-session".to_string()))
    }

    /// Starts a run whose output is collected in the returned file.
    async fn start_run(
        runs: &CommandRuns,
        session_id: &str,
        output: &str,
    ) -> (String, ActiveRun, NamedTempFile) {
        let command = "printf safe".to_string();
        let lock = runs
            .try_lock((session_id.to_string(), command.clone(), Vec::new()))
            .await
            .expect("the command should not be running");
        let new_run = NewRun {
            session_id: session_id.to_string(),
            session_title: "Sample session".to_string(),
            message_text: command.clone(),
            commands: vec![command],
            cwd: PathBuf::from("."),
            todo: None,
        };
        let (run_id, run) = runs.begin(new_run, lock).expect("a run should start");
        let mut file = NamedTempFile::new().expect("output file should be created");
        write(&mut file, output);
        run.control().started(Shell {
            pid: 12345,
            output_path: file.path().to_path_buf(),
        });
        (run_id, run, file)
    }

    fn write(file: &mut NamedTempFile, output: &str) {
        file.write_all(output.as_bytes())
            .expect("output should be written");
    }

    async fn next(updates: &mut Updates) -> Option<(String, String)> {
        tokio::time::timeout(Duration::from_secs(5), updates.next())
            .await
            .expect("an update should arrive")
            .map(|update| (update.run_id, update.output))
    }

    async fn is_silent(updates: &mut Updates) -> bool {
        tokio::time::timeout(SEND_INTERVAL * 3, updates.next())
            .await
            .is_err()
    }

    #[tokio::test]
    async fn sends_the_current_output_and_then_what_is_added() {
        let runs = CommandRuns::default();
        let (run_id, _run, mut file) = start_run(&runs, "sample-session", "one\n").await;
        let mut updates = updates(&runs);

        let current = next(&mut updates).await;
        write(&mut file, "two\n");
        let added = next(&mut updates).await;

        assert_eq!(
            (current, added),
            (
                Some((run_id.clone(), "one\n".to_string())),
                Some((
                    run_id,
                    indoc! {"
                        one
                        two
                    "}
                    .to_string()
                )),
            ),
        );
    }

    #[tokio::test]
    async fn sends_only_the_runs_of_the_session_that_start_while_connected() {
        let runs = CommandRuns::default();
        let mut updates = updates(&runs);
        let silent_without_a_run = is_silent(&mut updates).await;

        let _other = start_run(&runs, "other-session", "other\n").await;
        let (run_id, _run, _file) = start_run(&runs, "sample-session", "own\n").await;
        let own = next(&mut updates).await;
        let silent_after_it = is_silent(&mut updates).await;

        assert_eq!(
            (silent_without_a_run, own, silent_after_it),
            (true, Some((run_id, "own\n".to_string())), true),
        );
    }

    #[tokio::test]
    async fn limits_how_often_fast_output_is_sent_and_sends_the_last_of_it() {
        let runs = CommandRuns::default();
        let (_, _run, mut file) = start_run(&runs, "sample-session", "").await;
        let mut updates = updates(&runs);
        let started = Instant::now();
        let writer = tokio::spawn(async move {
            for _ in 0..100 {
                write(&mut file, ".");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            file
        });

        let mut count: u128 = 0;
        let mut output = String::new();
        while output.len() < 100 {
            output = next(&mut updates).await.expect("the stream stays open").1;
            count += 1;
        }
        let most = started.elapsed().as_millis() / SEND_INTERVAL.as_millis() + 1;
        let _file = writer.await.expect("the writer should finish");

        assert_eq!((output, count <= most), (".".repeat(100), true));
    }

    #[tokio::test]
    async fn sends_the_end_of_the_output_of_a_command_that_removed_its_file() {
        let runs = CommandRuns::default();
        let (run_id, run, mut file) = start_run(&runs, "sample-session", "one\n").await;
        let mut updates = updates(&runs);
        next(&mut updates).await;

        write(&mut file, "last\n");
        drop(file);
        drop(run);
        let last = next(&mut updates).await;
        let silent_after_it = is_silent(&mut updates).await;

        assert_eq!(
            (last, silent_after_it),
            (
                Some((
                    run_id,
                    indoc! {"
                        one
                        last
                    "}
                    .to_string()
                )),
                true
            ),
        );
    }
}
