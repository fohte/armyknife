use std::future::Future;

pub(super) async fn process_shutdown_signal() {
    let mut terminate =
        listen_for_shutdown_signal(libc::SIGTERM, tokio::signal::unix::SignalKind::terminate());
    let mut interrupt =
        listen_for_shutdown_signal(libc::SIGINT, tokio::signal::unix::SignalKind::interrupt());
    process_shutdown_signal_with(
        wait_for_signal(&mut interrupt),
        wait_for_signal(&mut terminate),
        crate::shared::run_journal::finish_graceful_signal,
    )
    .await;
}

fn listen_for_shutdown_signal(
    signal_number: i32,
    kind: tokio::signal::unix::SignalKind,
) -> Option<tokio::signal::unix::Signal> {
    match register_signal_if_allowed(
        signal_number,
        crate::shared::run_journal::should_register_unix_signal_handler,
        || tokio::signal::unix::signal(kind),
    ) {
        Ok(Some(signal)) => {
            crate::shared::run_journal::mark_watch_web_signal_handler_ready(signal_number);
            Some(signal)
        }
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(signal = signal_number, %error, "failed to listen for shutdown signal");
            None
        }
    }
}

fn register_signal_if_allowed<T, E>(
    signal_number: i32,
    should_register: impl FnOnce(i32) -> bool,
    register: impl FnOnce() -> Result<T, E>,
) -> Result<Option<T>, E> {
    if !should_register(signal_number) {
        return Ok(None);
    }
    register().map(Some)
}

async fn wait_for_signal(signal: &mut Option<tokio::signal::unix::Signal>) {
    let Some(signal) = signal else {
        return std::future::pending::<()>().await;
    };
    if signal.recv().await.is_none() {
        std::future::pending::<()>().await;
    }
}

async fn process_shutdown_signal_with(
    interrupt: impl Future<Output = ()>,
    terminate: impl Future<Output = ()>,
    finish: impl FnOnce(i32),
) {
    let signal = tokio::select! {
        _ = interrupt => libc::SIGINT,
        _ = terminate => libc::SIGTERM,
    };
    finish(signal);
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rstest::rstest;

    use super::{process_shutdown_signal_with, register_signal_if_allowed};

    #[rstest]
    #[case::ignored(false, Ok(None), 0)]
    #[case::allowed(true, Ok(Some("registered")), 1)]
    fn registers_only_allowed_shutdown_signals(
        #[case] allowed: bool,
        #[case] expected: Result<Option<&str>, ()>,
        #[case] expected_attempts: usize,
    ) {
        let mut registration_attempts = 0;
        let actual = register_signal_if_allowed(
            libc::SIGINT,
            |_| allowed,
            || {
                registration_attempts += 1;
                Ok::<_, ()>("registered")
            },
        );

        assert_eq!(
            (actual, registration_attempts),
            (expected, expected_attempts)
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::interrupt(true, libc::SIGINT)]
    #[case::termination(false, libc::SIGTERM)]
    #[tokio::test]
    async fn forwards_the_received_signal(#[case] interrupt_first: bool, #[case] expected: i32) {
        let recorded = Cell::new(None);
        let interrupt = async {
            if !interrupt_first {
                std::future::pending::<()>().await;
            }
        };
        let terminate = async {
            if interrupt_first {
                std::future::pending::<()>().await;
            }
        };

        process_shutdown_signal_with(interrupt, terminate, |signal| recorded.set(Some(signal)))
            .await;

        assert_eq!(recorded.get(), Some(expected));
    }
}
