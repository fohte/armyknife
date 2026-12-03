use std::future::Future;

pub(super) async fn process_shutdown_signal() {
    let mut terminate =
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!(%error, "failed to listen for termination signal");
                return std::future::pending::<()>().await;
            }
        };
    crate::shared::run_journal::mark_watch_web_signal_handler_ready(libc::SIGTERM);
    let mut interrupt =
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()) {
            Ok(signal) => {
                crate::shared::run_journal::mark_watch_web_signal_handler_ready(libc::SIGINT);
                Some(signal)
            }
            Err(error) => {
                tracing::warn!(%error, "failed to listen for interrupt signal");
                None
            }
        };
    let interrupt_signal = async {
        if let Some(interrupt) = &mut interrupt {
            if interrupt.recv().await.is_none() {
                std::future::pending::<()>().await
            }
        } else {
            std::future::pending::<()>().await
        }
    };
    process_shutdown_signal_with(
        interrupt_signal,
        async {
            if terminate.recv().await.is_none() {
                std::future::pending::<()>().await
            }
        },
        crate::shared::run_journal::finish_graceful_signal,
    )
    .await;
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

    use super::process_shutdown_signal_with;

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
