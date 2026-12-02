use std::collections::{HashMap, HashSet};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Arc;
use std::sync::mpsc as std_mpsc;
use std::thread::{self, JoinHandle};

use tokio::sync::mpsc;

use super::super::ProcessExitEvent;

enum Command {
    Replace(HashSet<u32>),
    Shutdown,
}

pub(super) struct Watcher {
    commands: std_mpsc::Sender<Command>,
    wake_fd: Arc<OwnedFd>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    pub(super) fn start(events: mpsc::UnboundedSender<ProcessExitEvent>) -> io::Result<Self> {
        // SAFETY: `eventfd` takes an initial counter and flags, and returns a new descriptor or -1.
        let raw = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if raw == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` was just created and nothing else owns it; `OwnedFd` closes it.
        let wake_fd = Arc::new(unsafe { OwnedFd::from_raw_fd(raw) });
        let (commands, receiver) = std_mpsc::channel();
        let thread_wake_fd = Arc::clone(&wake_fd);
        let thread = thread::Builder::new()
            .name("armyknife-process-exit-watcher".to_owned())
            .spawn(move || event_loop(thread_wake_fd, receiver, events))?;

        Ok(Self {
            commands,
            wake_fd,
            thread: Some(thread),
        })
    }

    pub(super) fn replace_watched_pids(&self, pids: HashSet<u32>) -> io::Result<()> {
        self.commands
            .send(Command::Replace(pids))
            .map_err(io::Error::other)?;
        wake(self.wake_fd.as_raw_fd())
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        let _ = wake(self.wake_fd.as_raw_fd());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn event_loop(
    wake_fd: Arc<OwnedFd>,
    commands: std_mpsc::Receiver<Command>,
    events: mpsc::UnboundedSender<ProcessExitEvent>,
) {
    let mut watched_pids = HashMap::new();
    loop {
        let mut poll_fds = Vec::with_capacity(watched_pids.len() + 1);
        let mut pids = Vec::with_capacity(watched_pids.len());
        poll_fds.push(libc::pollfd {
            fd: wake_fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        for (&pid, pid_fd) in &watched_pids {
            poll_fds.push(libc::pollfd {
                fd: pid_fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            pids.push(pid);
        }
        let Ok(nfds) = libc::nfds_t::try_from(poll_fds.len()) else {
            let _ = events.send(ProcessExitEvent::Failed(
                "too many process-exit watches".to_owned(),
            ));
            return;
        };

        // SAFETY: `poll_fds` is a valid array for the duration of this blocking wait.
        let ready = unsafe { libc::poll(poll_fds.as_mut_ptr(), nfds, -1) };
        if ready == -1 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            let _ = events.send(ProcessExitEvent::Failed(error.to_string()));
            return;
        }

        for (poll_fd, pid) in poll_fds.iter().skip(1).zip(pids) {
            if poll_fd.revents != 0 && watched_pids.remove(&pid).is_some() {
                if events.send(ProcessExitEvent::Exited(pid)).is_err() {
                    return;
                }
            }
        }
        if poll_fds[0].revents & libc::POLLIN != 0 {
            if let Err(error) = drain_wake_fd(wake_fd.as_raw_fd()) {
                let _ = events.send(ProcessExitEvent::Failed(error.to_string()));
                return;
            }
            match receive_commands(&commands, &events, &mut watched_pids) {
                Ok(true) => return,
                Ok(false) => {}
                Err(error) => {
                    let _ = events.send(ProcessExitEvent::Failed(error.to_string()));
                    return;
                }
            }
        }
    }
}

fn receive_commands(
    commands: &std_mpsc::Receiver<Command>,
    events: &mpsc::UnboundedSender<ProcessExitEvent>,
    watched_pids: &mut HashMap<u32, OwnedFd>,
) -> io::Result<bool> {
    loop {
        match commands.try_recv() {
            Ok(Command::Replace(next_pids)) => {
                watched_pids.retain(|pid, _| next_pids.contains(pid));
                for pid in next_pids {
                    if watched_pids.contains_key(&pid) {
                        continue;
                    }
                    match open_pid_fd(pid) {
                        Ok(pid_fd) => {
                            watched_pids.insert(pid, pid_fd);
                        }
                        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => {
                            if events.send(ProcessExitEvent::Exited(pid)).is_err() {
                                return Ok(true);
                            }
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
            Ok(Command::Shutdown) => return Ok(true),
            Err(std_mpsc::TryRecvError::Empty) => return Ok(false),
            Err(std_mpsc::TryRecvError::Disconnected) => return Ok(true),
        }
    }
}

fn open_pid_fd(pid: u32) -> io::Result<OwnedFd> {
    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid process ID"))?;
    if pid <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "process ID must be positive",
        ));
    }
    // SAFETY: `pidfd_open` takes a PID and flags; a successful return is a new descriptor.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if raw == -1 {
        return Err(io::Error::last_os_error());
    }
    let Ok(raw) = RawFd::try_from(raw) else {
        return Err(io::Error::other(
            "pidfd_open returned an invalid descriptor",
        ));
    };
    // SAFETY: `raw` was returned by `pidfd_open` and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

fn wake(wake_fd: RawFd) -> io::Result<()> {
    let counter = 1_u64;
    loop {
        // SAFETY: `counter` is a valid 8-byte eventfd value and `wake_fd` is owned by the watcher.
        let result = unsafe {
            libc::write(
                wake_fd,
                (&raw const counter).cast(),
                std::mem::size_of_val(&counter),
            )
        };
        if result == std::mem::size_of_val(&counter) as isize {
            return Ok(());
        }
        if result == -1 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(());
            }
            return Err(error);
        }
        return Err(io::Error::other("eventfd write returned an invalid length"));
    }
}

fn drain_wake_fd(wake_fd: RawFd) -> io::Result<()> {
    let mut counter = 0_u64;
    loop {
        // SAFETY: `counter` is a valid 8-byte output buffer and `wake_fd` is ready for reading.
        let result = unsafe {
            libc::read(
                wake_fd,
                (&raw mut counter).cast(),
                std::mem::size_of_val(&counter),
            )
        };
        if result == std::mem::size_of_val(&counter) as isize {
            return Ok(());
        }
        if result == -1 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(());
            }
            return Err(error);
        }
        return Err(io::Error::other("eventfd read returned an invalid length"));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use tokio::sync::mpsc;

    use super::Watcher;

    #[test]
    fn watches_and_unwatches_a_live_process() {
        let (event_sender, mut event_receiver) = mpsc::unbounded_channel();
        let watcher = Watcher::start(event_sender).expect("process watcher should start");
        watcher
            .replace_watched_pids(HashSet::from([std::process::id()]))
            .expect("current process should be watchable");
        watcher
            .replace_watched_pids(HashSet::new())
            .expect("process watch should be removable");
        drop(watcher);

        let received = match event_receiver.try_recv() {
            Err(mpsc::error::TryRecvError::Empty) => "empty",
            Err(mpsc::error::TryRecvError::Disconnected) => "disconnected",
            Ok(_) => "unexpected event",
        };
        assert_eq!(received, "disconnected");
    }
}
