use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::GuardWake;

/// Waits up to `timeout` for a notification, then keeps collecting until
/// `not_before`, so a burst of notifications costs the caller a single pass.
pub(super) fn receive_wakes(
    receiver: &Receiver<GuardWake>,
    timeout: Duration,
    not_before: Instant,
) -> Result<Vec<GuardWake>> {
    let mut wakes = Vec::new();
    wakes.extend(receive(receiver, timeout)?);
    loop {
        let remaining = not_before.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        wakes.extend(receive(receiver, remaining)?);
    }
    wakes.extend(receiver.try_iter());
    Ok(wakes)
}

fn receive(receiver: &Receiver<GuardWake>, timeout: Duration) -> Result<Option<GuardWake>> {
    match receiver.recv_timeout(timeout) {
        Ok(wake) => Ok(Some(wake)),
        Err(RecvTimeoutError::Timeout) => Ok(None),
        Err(RecvTimeoutError::Disconnected) => {
            anyhow::bail!("update guard event channel disconnected")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use rstest::rstest;

    use super::super::{GuardWake, RunKey};
    use super::receive_wakes;

    const INTERVAL: Duration = Duration::from_millis(200);

    fn exited(pid: u32) -> GuardWake {
        GuardWake::ProcessExited(RunKey {
            pid,
            started_at_ms: 1,
        })
    }

    #[rstest]
    #[case::after_a_quiet_period(Duration::ZERO)]
    #[case::within_the_interval(INTERVAL)]
    fn delivers_every_queued_notification_no_earlier_than_allowed(#[case] delay: Duration) {
        let (sender, receiver) = mpsc::channel();
        sender.send(exited(1)).expect("wake should be queued");
        sender
            .send(GuardWake::WatchError("synthetic".to_owned()))
            .expect("wake should be queued");
        let started = Instant::now();

        let wakes = receive_wakes(&receiver, Duration::ZERO, started + delay)
            .expect("wakes should be received");

        assert_eq!(
            (wakes, started.elapsed() >= delay),
            (
                vec![exited(1), GuardWake::WatchError("synthetic".to_owned())],
                true,
            ),
        );
    }

    #[rstest]
    fn fails_when_every_sender_is_gone() {
        let (sender, receiver) = mpsc::channel::<GuardWake>();
        drop(sender);

        assert_eq!(
            receive_wakes(&receiver, Duration::ZERO, Instant::now())
                .map_err(|error| error.to_string()),
            Err("update guard event channel disconnected".to_owned()),
        );
    }
}
