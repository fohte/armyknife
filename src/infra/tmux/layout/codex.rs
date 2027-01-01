use std::path::Path;

use anyhow::{Context, bail};

use super::AgentLaunchRoute;
use super::CodexSessionRecord;
use crate::commands::agent::codex_steer;
use crate::commands::agent::types::{Engine, ReasoningEffort, TMUX_SESSION_OPTION};
use crate::infra::tmux;
use crate::shared::file_lock::LockedFile;

trait AppServerClient {
    fn wait_for_thread_started(&mut self, cwd: &Path) -> anyhow::Result<String>;
    fn start_turn(
        &mut self,
        thread_id: &str,
        prompt: &str,
        effort: Option<ReasoningEffort>,
    ) -> codex_steer::Result<()>;
}

impl AppServerClient for codex_steer::Client {
    fn wait_for_thread_started(&mut self, cwd: &Path) -> anyhow::Result<String> {
        self.wait_for_thread_started(cwd)
    }

    fn start_turn(
        &mut self,
        thread_id: &str,
        prompt: &str,
        effort: Option<ReasoningEffort>,
    ) -> codex_steer::Result<()> {
        self.start_turn(thread_id, prompt, effort)
    }
}

pub(super) struct Launch {
    state: LaunchState,
}

enum LaunchState {
    Standard,
    Connected {
        client: Box<dyn AppServerClient>,
        prompt: Option<String>,
        _lock: Option<LockedFile>,
    },
}

pub(super) struct RecoverySpec<'a> {
    pub cwd: &'a Path,
    pub effort: Option<ReasoningEffort>,
    pub prompt_file: Option<&'a Path>,
    pub pane_id: Option<&'a str>,
    pub initial_prompt_marker: Option<super::InitialPromptMarker<'a>>,
    pub session_record: Option<CodexSessionRecord<'a>>,
}

impl Launch {
    pub(super) fn prepare(
        engine: Engine,
        prompt: Option<&str>,
        pane_count: usize,
        cwd: &Path,
        records_session: bool,
    ) -> anyhow::Result<Self> {
        Self::prepare_with(engine, prompt, pane_count, records_session, || {
            let launch_lock = codex_steer::acquire_launch_lock(cwd)?;
            let client = codex_steer::Client::connect()?;
            Ok((Box::new(client), Some(launch_lock)))
        })
    }

    fn prepare_with(
        engine: Engine,
        prompt: Option<&str>,
        pane_count: usize,
        records_session: bool,
        connect: impl FnOnce() -> anyhow::Result<(Box<dyn AppServerClient>, Option<LockedFile>)>,
    ) -> anyhow::Result<Self> {
        let state = if engine != Engine::Codex || (prompt.is_none() && !records_session) {
            LaunchState::Standard
        } else if pane_count != 1 {
            bail!("Codex daemon launch requires exactly one Codex pane, found {pane_count}");
        } else {
            let (client, launch_lock) =
                connect().context("Failed to connect to Codex app-server")?;
            LaunchState::Connected {
                client,
                prompt: prompt.map(str::to_string),
                _lock: launch_lock,
            }
        };
        Ok(Self { state })
    }

    pub(super) fn uses_daemon(&self) -> bool {
        matches!(self.state, LaunchState::Connected { .. })
    }

    pub(super) fn command_options<'a>(
        &self,
        effort: Option<ReasoningEffort>,
        prompt_file: Option<&'a Path>,
    ) -> (Option<ReasoningEffort>, Option<&'a Path>) {
        // `turn/start` carries both, so a launch without a first turn keeps them on the command.
        if matches!(
            self.state,
            LaunchState::Connected {
                prompt: Some(_),
                ..
            }
        ) {
            (None, None)
        } else {
            (effort, prompt_file)
        }
    }

    pub(super) fn finish_and_recover(
        self,
        spec: RecoverySpec<'_>,
    ) -> anyhow::Result<AgentLaunchRoute> {
        self.finish_and_recover_with(spec, |pane_id, thread_id| {
            tmux::set_pane_option(pane_id, TMUX_SESSION_OPTION, thread_id)
                .map_err(anyhow::Error::new)
        })
    }

    fn finish_and_recover_with(
        self,
        spec: RecoverySpec<'_>,
        bind_pane: impl FnOnce(&str, &str) -> anyhow::Result<()>,
    ) -> anyhow::Result<AgentLaunchRoute> {
        let LaunchState::Connected {
            mut client,
            prompt,
            _lock,
        } = self.state
        else {
            return Ok(AgentLaunchRoute::Standard);
        };
        let step = if prompt.is_some() {
            "initial prompt delivery"
        } else {
            "session setup"
        };
        let delivery_failed = || {
            spec.pane_id.map_or_else(
                || format!("Codex {step} failed after creating a pane"),
                |pane_id| format!("Codex pane {pane_id} was created, but {step} failed"),
            )
        };
        let discard_session = |thread_id: &str| {
            if let Some(session_record) = spec.session_record
                && let Err(error) = (session_record.discard)(thread_id)
            {
                tracing::warn!(
                    event = "agent.new.codex_session_discard_failed",
                    session_id = %thread_id,
                    error = %error,
                );
            }
        };
        let thread_id = client
            .wait_for_thread_started(spec.cwd)
            .context("Failed to wait for Codex app-server thread/start")
            .with_context(delivery_failed)?;
        // Hooks of the first turn run in the app-server daemon and find the pane only through this binding.
        let pane_id = spec
            .pane_id
            .context("Codex daemon launch has no pane target")?;
        bind_pane(pane_id, &thread_id).with_context(|| {
            format!("Failed to bind Codex session {thread_id} to pane {pane_id}")
        })?;
        if let Some(marker) = spec.initial_prompt_marker
            && marker.should_mark_pending
            && let Err(error) = (marker.mark_pending)(&thread_id)
        {
            tracing::warn!(
                event = "agent.new.initial_prompt_marker_write_failed",
                session_id = %thread_id,
                error = %error,
            );
        }
        if let Some(session_record) = spec.session_record {
            (session_record.record)(&thread_id, pane_id)
                .inspect_err(|_| discard_session(&thread_id))
                .context("Failed to record the Codex session before its first turn")
                .with_context(delivery_failed)?;
        }
        let Some(prompt) = prompt else {
            return Ok(AgentLaunchRoute::CodexDaemon { thread_id });
        };
        let route = match client.start_turn(&thread_id, &prompt, spec.effort) {
            Ok(()) => AgentLaunchRoute::CodexDaemon { thread_id },
            Err(codex_steer::DeliveryError::Unconfirmed(error)) => {
                AgentLaunchRoute::CodexDaemonTurnUnconfirmed {
                    thread_id,
                    reason: format!("{error:#}"),
                }
            }
            Err(codex_steer::DeliveryError::NotDelivered(error)) => {
                if let Some(marker) = spec.initial_prompt_marker
                    && marker.should_mark_pending
                    && let Err(clear_error) = (marker.clear_pending)(&thread_id)
                {
                    tracing::warn!(
                        event = "agent.new.initial_prompt_marker_cleanup_failed",
                        session_id = %thread_id,
                        error = %clear_error,
                    );
                }
                discard_session(&thread_id);
                return Err(error)
                    .context("Codex app-server rejected the initial turn/start request")
                    .with_context(delivery_failed);
            }
        };
        if let Some(path) = spec.prompt_file {
            std::fs::remove_file(path)
                .with_context(|| format!("Failed to remove prompt file {}", path.display()))?;
        }
        Ok(route)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use super::*;
    use rstest::{fixture, rstest};

    #[fixture]
    fn prompt_file() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompt.txt");
        std::fs::write(&path, "prompt").unwrap();
        (dir, path)
    }

    struct StubClient {
        thread: anyhow::Result<String>,
        turn: Option<codex_steer::Result<()>>,
    }

    impl AppServerClient for StubClient {
        fn wait_for_thread_started(&mut self, _cwd: &Path) -> anyhow::Result<String> {
            std::mem::replace(&mut self.thread, Ok(String::new()))
        }

        fn start_turn(
            &mut self,
            _thread_id: &str,
            _prompt: &str,
            _effort: Option<ReasoningEffort>,
        ) -> codex_steer::Result<()> {
            self.turn.take().unwrap_or(Ok(()))
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Wait,
        Bind(String, String),
        Mark(String),
        StartTurn(String, String),
        Record(String, String),
        Discard(String),
    }

    struct OrderedClient {
        calls: Arc<Mutex<Vec<Call>>>,
        rejects_turn: bool,
    }

    impl AppServerClient for OrderedClient {
        fn wait_for_thread_started(&mut self, _cwd: &Path) -> anyhow::Result<String> {
            self.calls.lock().unwrap().push(Call::Wait);
            Ok("thread-example".to_string())
        }

        fn start_turn(
            &mut self,
            thread_id: &str,
            prompt: &str,
            _effort: Option<ReasoningEffort>,
        ) -> codex_steer::Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(Call::StartTurn(thread_id.to_string(), prompt.to_string()));
            if self.rejects_turn {
                return Err(codex_steer::DeliveryError::NotDelivered(anyhow::anyhow!(
                    "rejected"
                )));
            }
            Ok(())
        }
    }

    #[test]
    fn binds_the_pane_and_marks_the_initial_prompt_before_starting_the_turn() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mark_calls = calls.clone();
        let mark_pending = move |session_id: &str| {
            mark_calls
                .lock()
                .unwrap()
                .push(Call::Mark(session_id.to_string()));
            Ok(())
        };
        let clear_pending = |_session_id: &str| Ok(());
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(OrderedClient {
                    calls: calls.clone(),
                    rejects_turn: false,
                }),
                None,
            ))
        })
        .expect("app-server client should be created");

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: None,
                pane_id: Some("%42"),
                initial_prompt_marker: Some(super::super::InitialPromptMarker {
                    should_mark_pending: true,
                    mark_pending: &mark_pending,
                    clear_pending: &clear_pending,
                    prefix_watch_web_message: None,
                }),
                session_record: None,
            },
            |pane_id, thread_id| {
                calls
                    .lock()
                    .unwrap()
                    .push(Call::Bind(pane_id.to_string(), thread_id.to_string()));
                Ok(())
            },
        );

        assert_eq!(
            (
                route.map_err(|error| error.to_string()),
                calls.lock().unwrap().clone(),
            ),
            (
                Ok(AgentLaunchRoute::CodexDaemon {
                    thread_id: "thread-example".to_string(),
                }),
                vec![
                    Call::Wait,
                    Call::Bind("%42".to_string(), "thread-example".to_string()),
                    Call::Mark("thread-example".to_string()),
                    Call::StartTurn("thread-example".to_string(), "prompt".to_string()),
                ],
            ),
        );
    }

    #[test]
    fn watch_web_prompt_does_not_mark_pending_before_starting_the_turn() {
        let marker_calls = Arc::new(Mutex::new(Vec::new()));
        let mark_calls = marker_calls.clone();
        let clear_calls = marker_calls.clone();
        let mark_pending = move |session_id: &str| {
            mark_calls
                .lock()
                .unwrap()
                .push(format!("mark:{session_id}"));
            Ok(())
        };
        let clear_pending = move |session_id: &str| {
            clear_calls
                .lock()
                .unwrap()
                .push(format!("clear:{session_id}"));
            Ok(())
        };
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(StubClient {
                    thread: Ok("thread-example".to_string()),
                    turn: Some(Ok(())),
                }),
                None,
            ))
        })
        .expect("app-server client should be created");

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: None,
                pane_id: Some("%42"),
                initial_prompt_marker: Some(super::super::InitialPromptMarker {
                    should_mark_pending: false,
                    mark_pending: &mark_pending,
                    clear_pending: &clear_pending,
                    prefix_watch_web_message: None,
                }),
                session_record: None,
            },
            |_, _| Ok(()),
        );

        assert_eq!(
            (
                route.map_err(|error| error.to_string()),
                marker_calls.lock().unwrap().clone(),
            ),
            (
                Ok(AgentLaunchRoute::CodexDaemon {
                    thread_id: "thread-example".to_string(),
                }),
                Vec::<String>::new(),
            ),
        );
    }

    #[test]
    fn initial_prompt_marker_write_failure_does_not_block_starting_the_turn() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mark_pending = |_session_id: &str| Err(anyhow::anyhow!("database unavailable"));
        let clear_pending = |_session_id: &str| Ok(());
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(OrderedClient {
                    calls: calls.clone(),
                    rejects_turn: false,
                }),
                None,
            ))
        })
        .expect("app-server client should be created");

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: None,
                pane_id: Some("%42"),
                initial_prompt_marker: Some(super::super::InitialPromptMarker {
                    should_mark_pending: true,
                    mark_pending: &mark_pending,
                    clear_pending: &clear_pending,
                    prefix_watch_web_message: None,
                }),
                session_record: None,
            },
            |_, _| Ok(()),
        );

        assert_eq!(
            (
                route.map_err(|error| error.to_string()),
                calls.lock().unwrap().clone(),
            ),
            (
                Ok(AgentLaunchRoute::CodexDaemon {
                    thread_id: "thread-example".to_string(),
                }),
                vec![
                    Call::Wait,
                    Call::StartTurn("thread-example".to_string(), "prompt".to_string()),
                ],
            ),
        );
    }

    #[test]
    fn rejected_turn_clears_the_pending_initial_prompt_marker() {
        let cleared_ids = Arc::new(Mutex::new(Vec::new()));
        let clear_ids = cleared_ids.clone();
        let mark_pending = |_session_id: &str| Ok(());
        let clear_pending = move |session_id: &str| {
            clear_ids.lock().unwrap().push(session_id.to_string());
            Ok(())
        };
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(StubClient {
                    thread: Ok("thread-example".to_string()),
                    turn: Some(Err(codex_steer::DeliveryError::NotDelivered(
                        anyhow::anyhow!("rejected"),
                    ))),
                }),
                None,
            ))
        })
        .expect("app-server client should be created");
        let mut binding = None;

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: None,
                pane_id: Some("%42"),
                initial_prompt_marker: Some(super::super::InitialPromptMarker {
                    should_mark_pending: true,
                    mark_pending: &mark_pending,
                    clear_pending: &clear_pending,
                    prefix_watch_web_message: None,
                }),
                session_record: None,
            },
            |pane_id, thread_id| {
                binding = Some((pane_id.to_string(), thread_id.to_string()));
                Ok(())
            },
        );

        assert_eq!(
            (
                route.map_err(|error| format!("{error:#}")),
                cleared_ids.lock().unwrap().clone(),
                binding,
            ),
            (
                Err("Codex pane %42 was created, but initial prompt delivery failed: Codex app-server rejected the initial turn/start request: rejected".to_string()),
                vec!["thread-example".to_string()],
                Some(("%42".to_string(), "thread-example".to_string())),
            ),
        );
    }

    #[test]
    fn rejected_watch_web_prompt_does_not_clear_the_pending_marker() {
        let marker_calls = Arc::new(Mutex::new(Vec::new()));
        let mark_calls = marker_calls.clone();
        let clear_calls = marker_calls.clone();
        let mark_pending = move |session_id: &str| {
            mark_calls
                .lock()
                .unwrap()
                .push(format!("mark:{session_id}"));
            Ok(())
        };
        let clear_pending = move |session_id: &str| {
            clear_calls
                .lock()
                .unwrap()
                .push(format!("clear:{session_id}"));
            Ok(())
        };
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(StubClient {
                    thread: Ok("thread-example".to_string()),
                    turn: Some(Err(codex_steer::DeliveryError::NotDelivered(
                        anyhow::anyhow!("rejected"),
                    ))),
                }),
                None,
            ))
        })
        .expect("app-server client should be created");
        let mut binding = None;

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: None,
                pane_id: Some("%42"),
                initial_prompt_marker: Some(super::super::InitialPromptMarker {
                    should_mark_pending: false,
                    mark_pending: &mark_pending,
                    clear_pending: &clear_pending,
                    prefix_watch_web_message: None,
                }),
                session_record: None,
            },
            |pane_id, thread_id| {
                binding = Some((pane_id.to_string(), thread_id.to_string()));
                Ok(())
            },
        );

        assert_eq!(
            (
                route.map_err(|error| format!("{error:#}")),
                marker_calls.lock().unwrap().clone(),
                binding,
            ),
            (
                Err("Codex pane %42 was created, but initial prompt delivery failed: Codex app-server rejected the initial turn/start request: rejected".to_string()),
                Vec::<String>::new(),
                Some(("%42".to_string(), "thread-example".to_string())),
            ),
        );
    }

    fn finish(launch: Launch) -> Result<AgentLaunchRoute, String> {
        launch
            .finish_and_recover_with(
                RecoverySpec {
                    cwd: Path::new("/workspace/project-a"),
                    effort: None,
                    prompt_file: None,
                    pane_id: Some("%42"),
                    initial_prompt_marker: None,
                    session_record: None,
                },
                |_, _| Ok(()),
            )
            .map_err(|error| format!("{error:#}"))
    }

    #[rstest]
    #[case::non_codex(Engine::Claude, Some("prompt"), 1, AgentLaunchRoute::Standard)]
    #[case::missing_prompt(Engine::Codex, None, 1, AgentLaunchRoute::Standard)]
    fn preflight_routes(
        #[case] engine: Engine,
        #[case] prompt: Option<&str>,
        #[case] pane_count: usize,
        #[case] expected: AgentLaunchRoute,
    ) {
        let launch = Launch::prepare_with(engine, prompt, pane_count, false, || {
            Err(anyhow::anyhow!("connect should not run"))
        })
        .expect("preflight should succeed");

        assert_eq!(finish(launch), Ok(expected));
    }

    #[test]
    fn multiple_panes_fail_before_connecting() {
        let result = Launch::prepare_with(Engine::Codex, Some("prompt"), 2, false, || {
            panic!("app-server should not be contacted")
        });

        assert_eq!(
            result.err().map(|error| error.to_string()),
            Some("Codex daemon launch requires exactly one Codex pane, found 2".to_string()),
        );
    }

    #[rstest]
    #[case::turn_starts_after_the_record(
        Some("prompt"),
        true,
        false,
        Ok(AgentLaunchRoute::CodexDaemon {
            thread_id: "thread-example".to_string(),
        }),
        vec![
            Call::Wait,
            Call::Bind("%42".to_string(), "thread-example".to_string()),
            Call::Record("thread-example".to_string(), "%42".to_string()),
            Call::StartTurn("thread-example".to_string(), "prompt".to_string()),
        ]
    )]
    #[case::no_prompt_records_without_a_turn(
        None,
        true,
        false,
        Ok(AgentLaunchRoute::CodexDaemon {
            thread_id: "thread-example".to_string(),
        }),
        vec![
            Call::Wait,
            Call::Bind("%42".to_string(), "thread-example".to_string()),
            Call::Record("thread-example".to_string(), "%42".to_string()),
        ]
    )]
    #[case::record_failure_sends_no_turn(
        Some("prompt"),
        false,
        false,
        Err("Codex pane %42 was created, but initial prompt delivery failed: Failed to record the Codex session before its first turn: database unavailable".to_string()),
        vec![
            Call::Wait,
            Call::Bind("%42".to_string(), "thread-example".to_string()),
            Call::Record("thread-example".to_string(), "%42".to_string()),
            Call::Discard("thread-example".to_string()),
        ]
    )]
    #[case::rejected_turn_discards_the_record(
        Some("prompt"),
        true,
        true,
        Err("Codex pane %42 was created, but initial prompt delivery failed: Codex app-server rejected the initial turn/start request: rejected".to_string()),
        vec![
            Call::Wait,
            Call::Bind("%42".to_string(), "thread-example".to_string()),
            Call::Record("thread-example".to_string(), "%42".to_string()),
            Call::StartTurn("thread-example".to_string(), "prompt".to_string()),
            Call::Discard("thread-example".to_string()),
        ]
    )]
    fn recorded_launch(
        #[case] prompt: Option<&str>,
        #[case] records: bool,
        #[case] rejects_turn: bool,
        #[case] expected_route: Result<AgentLaunchRoute, String>,
        #[case] expected_calls: Vec<Call>,
    ) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let record = |thread_id: &str, pane_id: &str| {
            calls
                .lock()
                .unwrap()
                .push(Call::Record(thread_id.to_string(), pane_id.to_string()));
            anyhow::ensure!(records, "database unavailable");
            Ok(())
        };
        let discard = |thread_id: &str| {
            calls
                .lock()
                .unwrap()
                .push(Call::Discard(thread_id.to_string()));
            Ok(())
        };
        let launch = Launch::prepare_with(Engine::Codex, prompt, 1, true, || {
            Ok((
                Box::new(OrderedClient {
                    calls: calls.clone(),
                    rejects_turn,
                }),
                None,
            ))
        })
        .expect("app-server client should be created");

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: None,
                pane_id: Some("%42"),
                initial_prompt_marker: None,
                session_record: Some(CodexSessionRecord {
                    record: &record,
                    discard: &discard,
                }),
            },
            |pane_id, thread_id| {
                calls
                    .lock()
                    .unwrap()
                    .push(Call::Bind(pane_id.to_string(), thread_id.to_string()));
                Ok(())
            },
        );

        assert_eq!(
            (
                route.map_err(|error| format!("{error:#}")),
                calls.lock().unwrap().clone(),
            ),
            (expected_route, expected_calls),
        );
    }

    #[rstest]
    #[case::first_turn_carries_effort(Some("prompt"), None)]
    #[case::no_first_turn_keeps_effort(None, Some(ReasoningEffort::High))]
    fn command_effort_of_a_daemon_launch(
        #[case] prompt: Option<&str>,
        #[case] expected: Option<ReasoningEffort>,
    ) {
        let launch = Launch::prepare_with(Engine::Codex, prompt, 1, true, || {
            Ok((
                Box::new(StubClient {
                    thread: Ok("thread-example".to_string()),
                    turn: None,
                }),
                None,
            ))
        })
        .expect("connection should succeed");

        assert_eq!(
            launch.command_options(Some(ReasoningEffort::High), None),
            (expected, None),
        );
    }

    #[rstest]
    #[case::with_prompt(Some("prompt"), false)]
    #[case::recorded_without_prompt(None, true)]
    fn connection_failure_is_reported_before_pane_creation(
        #[case] prompt: Option<&str>,
        #[case] records_session: bool,
    ) {
        let result = Launch::prepare_with(Engine::Codex, prompt, 1, records_session, || {
            Err(anyhow::anyhow!("app-server unavailable"))
        });

        assert_eq!(
            result.err().map(|error| format!("{error:#}")),
            Some("Failed to connect to Codex app-server: app-server unavailable".to_string()),
        );
    }

    #[rstest]
    #[case::success(
        StubClient { thread: Ok("thread-example".to_string()), turn: Some(Ok(())) },
        Ok(AgentLaunchRoute::CodexDaemon {
            thread_id: "thread-example".to_string(),
        })
    )]
    #[case::thread_start_failure(
        StubClient { thread: Err(anyhow::anyhow!("thread wait failed")), turn: None },
        Err("Codex pane %42 was created, but initial prompt delivery failed: Failed to wait for Codex app-server thread/start: thread wait failed".to_string())
    )]
    #[case::turn_rejected(
        StubClient {
            thread: Ok("thread-example".to_string()),
            turn: Some(Err(codex_steer::DeliveryError::NotDelivered(anyhow::anyhow!("rejected")))),
        },
        Err("Codex pane %42 was created, but initial prompt delivery failed: Codex app-server rejected the initial turn/start request: rejected".to_string())
    )]
    #[case::turn_unconfirmed(
        StubClient {
            thread: Ok("thread-example".to_string()),
            turn: Some(Err(codex_steer::DeliveryError::Unconfirmed(
                anyhow::anyhow!("root cause").context("resume confirmation failed"),
            ))),
        },
        Ok(AgentLaunchRoute::CodexDaemonTurnUnconfirmed {
            thread_id: "thread-example".to_string(),
            reason: "resume confirmation failed: root cause".to_string(),
        })
    )]
    fn connected_routes(
        #[case] client: StubClient,
        #[case] expected: Result<AgentLaunchRoute, String>,
    ) {
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((Box::new(client), None))
        })
        .expect("connection should succeed");

        assert_eq!(finish(launch), expected);
    }

    #[test]
    fn unconfirmed_turn_binds_its_existing_thread_to_the_pane() {
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(StubClient {
                    thread: Ok("thread-example".to_string()),
                    turn: Some(Err(codex_steer::DeliveryError::Unconfirmed(
                        anyhow::anyhow!("response unavailable"),
                    ))),
                }),
                None,
            ))
        })
        .expect("connection should succeed");
        let mut binding = None;

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: None,
                pane_id: Some("%42"),
                initial_prompt_marker: None,
                session_record: None,
            },
            |pane_id, thread_id| {
                binding = Some((pane_id.to_string(), thread_id.to_string()));
                Ok(())
            },
        );

        assert_eq!(
            (route.map_err(|error| format!("{error:#}")), binding,),
            (
                Ok(AgentLaunchRoute::CodexDaemonTurnUnconfirmed {
                    thread_id: "thread-example".to_string(),
                    reason: "response unavailable".to_string(),
                }),
                Some(("%42".to_string(), "thread-example".to_string())),
            ),
        );
    }

    #[rstest]
    fn successful_turn_binds_its_thread_and_removes_prompt_file(
        prompt_file: (tempfile::TempDir, PathBuf),
    ) {
        let (_dir, prompt_path) = prompt_file;
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(StubClient {
                    thread: Ok("thread-example".to_string()),
                    turn: Some(Ok(())),
                }),
                None,
            ))
        })
        .expect("connection should succeed");
        let mut binding = None;

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: Some(&prompt_path),
                pane_id: Some("%42"),
                initial_prompt_marker: None,
                session_record: None,
            },
            |pane_id, thread_id| {
                binding = Some((pane_id.to_string(), thread_id.to_string()));
                Ok(())
            },
        );

        assert_eq!(
            (
                route.map_err(|error| format!("{error:#}")),
                binding,
                prompt_path.exists(),
            ),
            (
                Ok(AgentLaunchRoute::CodexDaemon {
                    thread_id: "thread-example".to_string(),
                }),
                Some(("%42".to_string(), "thread-example".to_string())),
                false,
            ),
        );
    }

    #[rstest]
    #[case::no_pane_target(None, Ok(()), "Codex daemon launch has no pane target")]
    #[case::binding_fails(
        Some("%42"),
        Err(anyhow::anyhow!("tmux unavailable")),
        "Failed to bind Codex session thread-example to pane %42: tmux unavailable"
    )]
    fn unbound_pane_sends_no_turn(
        prompt_file: (tempfile::TempDir, PathBuf),
        #[case] pane_id: Option<&str>,
        #[case] bound: anyhow::Result<()>,
        #[case] expected: &str,
    ) {
        let (_dir, prompt_path) = prompt_file;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mark_calls = calls.clone();
        let mark_pending = move |session_id: &str| {
            mark_calls
                .lock()
                .unwrap()
                .push(Call::Mark(session_id.to_string()));
            Ok(())
        };
        let clear_pending = |_session_id: &str| Ok(());
        let launch = Launch::prepare_with(Engine::Codex, Some("prompt"), 1, false, || {
            Ok((
                Box::new(OrderedClient {
                    calls: calls.clone(),
                    rejects_turn: false,
                }),
                None,
            ))
        })
        .expect("app-server client should be created");

        let route = launch.finish_and_recover_with(
            RecoverySpec {
                cwd: Path::new("/workspace/project-a"),
                effort: None,
                prompt_file: Some(&prompt_path),
                pane_id,
                initial_prompt_marker: Some(super::super::InitialPromptMarker {
                    should_mark_pending: true,
                    mark_pending: &mark_pending,
                    clear_pending: &clear_pending,
                    prefix_watch_web_message: None,
                }),
                session_record: None,
            },
            |_, _| bound,
        );

        assert_eq!(
            (
                route.map_err(|error| format!("{error:#}")),
                calls.lock().unwrap().clone(),
                prompt_path.exists(),
            ),
            (Err(expected.to_string()), vec![Call::Wait], true),
        );
    }
}
