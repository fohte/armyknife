#[cfg(unix)]
use futures_util::{StreamExt, stream};
#[cfg(unix)]
use std::sync::atomic::{AtomicU8, Ordering};

#[cfg(unix)]
use super::finish_signal;

#[cfg(unix)]
static WATCH_WEB_SIGNAL_READINESS: AtomicU8 = AtomicU8::new(0);

#[cfg(unix)]
const TERMINATION_SIGNALS: [TerminationSignal; 3] = [
    TerminationSignal::Interrupt,
    TerminationSignal::Terminate,
    TerminationSignal::Hangup,
];

#[cfg(unix)]
#[derive(Clone, Copy)]
enum TerminationSignal {
    Interrupt,
    Terminate,
    Hangup,
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum SignalDisposition {
    Ignored,
    Other,
}

#[cfg(unix)]
impl TerminationSignal {
    const fn number(self) -> i32 {
        match self {
            Self::Interrupt => signal_hook::consts::SIGINT,
            Self::Terminate => signal_hook::consts::SIGTERM,
            Self::Hangup => signal_hook::consts::SIGHUP,
        }
    }

    fn kind(self) -> tokio::signal::unix::SignalKind {
        match self {
            Self::Interrupt => tokio::signal::unix::SignalKind::interrupt(),
            Self::Terminate => tokio::signal::unix::SignalKind::terminate(),
            Self::Hangup => tokio::signal::unix::SignalKind::hangup(),
        }
    }
}

/// Records termination signals without replacing inherited ignore dispositions.
pub fn install_signal_handlers(watch_web: bool) {
    #[cfg(unix)]
    install_unix_signal_handlers(watch_web);

    #[cfg(not(unix))]
    let _ = watch_web;
}

/// Restores registered dispositions before Tokio waits for remaining blocking tasks during shutdown.
pub fn restore_default_signal_handlers() {
    #[cfg(unix)]
    restore_default_signal_handlers_with(read_signal_disposition, |signal, handler| {
        // SAFETY: SIG_DFL is the OS default action for these supported signals.
        unsafe { libc::signal(signal, handler) }
    });
}

/// Lets the global recorder defer a signal to Watch Web's graceful-shutdown stream.
pub fn mark_watch_web_signal_handler_ready(signal: i32) {
    #[cfg(unix)]
    {
        let readiness_bit = match signal {
            signal_hook::consts::SIGINT => 1,
            signal_hook::consts::SIGTERM => 2,
            _ => 0,
        };
        WATCH_WEB_SIGNAL_READINESS.fetch_or(readiness_bit, Ordering::AcqRel);
    }

    #[cfg(not(unix))]
    let _ = signal;
}

/// Lets the global recorder handle signals while Watch Web rebuilds its server task.
pub fn clear_watch_web_signal_handlers_ready() {
    #[cfg(unix)]
    WATCH_WEB_SIGNAL_READINESS.store(0, Ordering::Release);
}

/// Avoids replacing an inherited ignore disposition in Watch Web's signal listener.
#[cfg(unix)]
pub(crate) fn should_register_unix_signal_handler(signal: i32) -> bool {
    should_register_signal_handler_with(signal, read_signal_disposition)
}

#[cfg(unix)]
fn restore_default_signal_handlers_with(
    mut get_disposition: impl FnMut(i32) -> std::io::Result<SignalDisposition>,
    mut restore_default: impl FnMut(i32, libc::sighandler_t) -> libc::sighandler_t,
) {
    for signal in TERMINATION_SIGNALS {
        let signal_number = signal.number();
        if !should_register_signal_handler_with(signal_number, &mut get_disposition) {
            continue;
        }
        if restore_default(signal_number, libc::SIG_DFL) == libc::SIG_ERR {
            tracing::warn!(
                signal = signal_number,
                error = %std::io::Error::last_os_error(),
                "failed to restore default signal handler"
            );
        }
    }
}

#[cfg(unix)]
fn for_each_non_ignored_termination_signal(
    mut get_disposition: impl FnMut(i32) -> std::io::Result<SignalDisposition>,
    mut register: impl FnMut(TerminationSignal),
) {
    for signal in TERMINATION_SIGNALS {
        if should_register_signal_handler_with(signal.number(), &mut get_disposition) {
            register(signal);
        }
    }
}

#[cfg(unix)]
fn should_register_signal_handler_with(
    signal: i32,
    mut get_disposition: impl FnMut(i32) -> std::io::Result<SignalDisposition>,
) -> bool {
    match get_disposition(signal) {
        Ok(SignalDisposition::Ignored) => false,
        Ok(SignalDisposition::Other) => true,
        Err(error) => {
            tracing::warn!(signal, %error, "failed to inspect signal disposition");
            false
        }
    }
}

#[cfg(unix)]
fn read_signal_disposition(signal: i32) -> std::io::Result<SignalDisposition> {
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: A null `act` requests a read-only query, and `action` is a valid output pointer.
    let result = unsafe { libc::sigaction(signal, std::ptr::null(), action.as_mut_ptr()) };
    if result != 0 {
        return Err(std::io::Error::last_os_error());
    }

    // SAFETY: Successful `sigaction` initializes the old action output.
    let action = unsafe { action.assume_init() };
    Ok(if action.sa_sigaction == libc::SIG_IGN {
        SignalDisposition::Ignored
    } else {
        SignalDisposition::Other
    })
}

#[cfg(unix)]
fn install_unix_signal_handlers(watch_web: bool) {
    if !crate::shared::dirs::is_release_build() {
        return;
    }

    if watch_web {
        WATCH_WEB_SIGNAL_READINESS.store(0, Ordering::Release);
    }

    let mut signal_streams = Vec::new();
    for_each_non_ignored_termination_signal(read_signal_disposition, |termination_signal| {
        let Ok(signal_stream) = tokio::signal::unix::signal(termination_signal.kind()) else {
            return;
        };
        signal_streams.push(
            stream::unfold(signal_stream, move |mut signal_stream| async move {
                signal_stream
                    .recv()
                    .await
                    .map(|()| (termination_signal.number(), signal_stream))
            })
            .boxed(),
        );
    });
    if signal_streams.is_empty() {
        return;
    }

    let mut signals = stream::select_all(signal_streams);
    let _signal_task = tokio::spawn(async move {
        while let Some(signal) = signals.next().await {
            let readiness = WATCH_WEB_SIGNAL_READINESS.load(Ordering::Acquire);
            if should_reraise_signal(watch_web, readiness, signal) {
                finish_signal(signal);
                if signal_hook::low_level::emulate_default_handler(signal).is_err() {
                    std::process::exit(128_i32.saturating_add(signal));
                }
                return;
            }
        }
    });
}

#[cfg(unix)]
fn should_reraise_signal(watch_web: bool, readiness: u8, signal: i32) -> bool {
    if !watch_web {
        return true;
    }

    match signal {
        signal_hook::consts::SIGINT => readiness & 1 == 0,
        signal_hook::consts::SIGTERM => readiness & 2 == 0,
        _ => true,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use rstest::rstest;

    use super::{
        SignalDisposition, TerminationSignal, for_each_non_ignored_termination_signal,
        restore_default_signal_handlers_with, should_reraise_signal,
    };

    #[rstest]
    #[case::watch_web_startup_uses_default(true, libc::SIGTERM, 0, true)]
    #[case::watch_web_interrupt_is_graceful(true, libc::SIGINT, 1, false)]
    #[case::watch_web_termination_is_graceful(true, libc::SIGTERM, 2, false)]
    #[case::watch_web_hangup_uses_default(true, libc::SIGHUP, 3, true)]
    #[case::other_commands_use_default(false, libc::SIGINT, 3, true)]
    fn preserves_default_signals_until_watch_web_handlers_are_ready(
        #[case] watch_web: bool,
        #[case] signal: i32,
        #[case] readiness: u8,
        #[case] expected: bool,
    ) {
        assert_eq!(
            should_reraise_signal(watch_web, readiness, signal),
            expected
        );
    }

    #[rstest]
    #[case::ignored_interrupt(libc::SIGINT, vec![libc::SIGTERM, libc::SIGHUP])]
    #[case::ignored_termination(libc::SIGTERM, vec![libc::SIGINT, libc::SIGHUP])]
    #[case::ignored_hangup(libc::SIGHUP, vec![libc::SIGINT, libc::SIGTERM])]
    fn preserves_ignored_signal_dispositions(
        #[case] ignored_signal: i32,
        #[case] expected_signals: Vec<i32>,
    ) {
        let mut installed = Vec::new();
        for_each_non_ignored_termination_signal(
            |signal| {
                Ok(if signal == ignored_signal {
                    SignalDisposition::Ignored
                } else {
                    SignalDisposition::Other
                })
            },
            |signal: TerminationSignal| installed.push(signal.number()),
        );
        let mut actual = Vec::new();
        restore_default_signal_handlers_with(
            |signal| {
                Ok(if signal == ignored_signal {
                    SignalDisposition::Ignored
                } else {
                    SignalDisposition::Other
                })
            },
            |signal, handler| {
                actual.push((signal, handler));
                libc::SIG_DFL
            },
        );
        let expected_restored = expected_signals
            .iter()
            .map(|signal| (*signal, libc::SIG_DFL))
            .collect::<Vec<_>>();

        assert_eq!((installed, actual), (expected_signals, expected_restored));
    }
}
