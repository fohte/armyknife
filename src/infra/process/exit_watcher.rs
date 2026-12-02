use std::collections::HashSet;
use std::io;

use tokio::sync::mpsc;

#[derive(Debug)]
pub(crate) enum ProcessExitEvent {
    Exited(u32),
    Failed(String),
}

pub(crate) struct ProcessExitWatcher {
    #[cfg(target_os = "macos")]
    inner: macos::Watcher,
    #[cfg(target_os = "linux")]
    inner: linux::Watcher,
}

#[cfg(target_os = "linux")]
#[path = "exit_watcher/linux.rs"]
mod linux;

impl ProcessExitWatcher {
    pub(crate) fn start(events: mpsc::UnboundedSender<ProcessExitEvent>) -> io::Result<Self> {
        #[cfg(target_os = "macos")]
        {
            Ok(Self {
                inner: macos::Watcher::start(events)?,
            })
        }
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                inner: linux::Watcher::start(events)?,
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = events;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "event-driven process-exit watching is unavailable on this platform",
            ))
        }
    }

    pub(crate) fn replace_watched_pids(&self, pids: HashSet<u32>) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            self.inner.replace_watched_pids(pids)
        }
        #[cfg(target_os = "linux")]
        {
            self.inner.replace_watched_pids(pids)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = pids;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "event-driven process-exit watching is unavailable on this platform",
            ))
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::collections::HashSet;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::sync::Arc;
    use std::sync::mpsc as std_mpsc;
    use std::thread::{self, JoinHandle};

    use tokio::sync::mpsc;

    use super::ProcessExitEvent;

    const USER_EVENT_IDENT: libc::uintptr_t = 1;

    enum Command {
        Replace(HashSet<u32>),
        Shutdown,
    }

    pub(super) struct Watcher {
        commands: std_mpsc::Sender<Command>,
        kqueue: Arc<OwnedFd>,
        thread: Option<JoinHandle<()>>,
    }

    impl Watcher {
        pub(super) fn start(events: mpsc::UnboundedSender<ProcessExitEvent>) -> io::Result<Self> {
            // SAFETY: `kqueue` takes no arguments and returns a new descriptor or -1.
            let raw = unsafe { libc::kqueue() };
            if raw == -1 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `raw` was just created and nothing else owns it; `OwnedFd` closes it.
            let kqueue = Arc::new(unsafe { OwnedFd::from_raw_fd(raw) });
            register(
                kqueue.as_raw_fd(),
                &new_kevent(
                    USER_EVENT_IDENT,
                    libc::EVFILT_USER,
                    libc::EV_ADD | libc::EV_CLEAR,
                    0,
                ),
            )?;

            let (commands, receiver) = std_mpsc::channel();
            let thread_kqueue = Arc::clone(&kqueue);
            let thread = thread::Builder::new()
                .name("armyknife-process-exit-watcher".to_owned())
                .spawn(move || event_loop(thread_kqueue, receiver, events))?;

            Ok(Self {
                commands,
                kqueue,
                thread: Some(thread),
            })
        }

        pub(super) fn replace_watched_pids(&self, pids: HashSet<u32>) -> io::Result<()> {
            self.commands
                .send(Command::Replace(pids))
                .map_err(io::Error::other)?;
            trigger_user_event(self.kqueue.as_raw_fd())
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            let _ = self.commands.send(Command::Shutdown);
            let _ = trigger_user_event(self.kqueue.as_raw_fd());
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn event_loop(
        kqueue: Arc<OwnedFd>,
        commands: std_mpsc::Receiver<Command>,
        events: mpsc::UnboundedSender<ProcessExitEvent>,
    ) {
        let mut watched_pids = HashSet::new();
        let mut ready_events = vec![empty_kevent(); 128];
        loop {
            // SAFETY: `ready_events` has capacity for all requested events and no timeout pointer
            // is needed because the user event wakes the loop for PID-set changes and shutdown.
            let ready = unsafe {
                libc::kevent(
                    kqueue.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    ready_events.as_mut_ptr(),
                    ready_events.len() as libc::c_int,
                    std::ptr::null(),
                )
            };
            if ready == -1 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                let _ = events.send(ProcessExitEvent::Failed(error.to_string()));
                return;
            }

            for event in ready_events.iter().take(ready as usize) {
                if event.filter == libc::EVFILT_USER {
                    match receive_commands(
                        kqueue.as_raw_fd(),
                        &commands,
                        &events,
                        &mut watched_pids,
                    ) {
                        Ok(true) => return,
                        Ok(false) => {}
                        Err(error) => {
                            let _ = events.send(ProcessExitEvent::Failed(error.to_string()));
                            return;
                        }
                    }
                } else if event.filter == libc::EVFILT_PROC {
                    let pid = event.ident as u32;
                    watched_pids.remove(&pid);
                    if events.send(ProcessExitEvent::Exited(pid)).is_err() {
                        return;
                    }
                }
            }
        }
    }

    fn receive_commands(
        kqueue: RawFd,
        commands: &std_mpsc::Receiver<Command>,
        events: &mpsc::UnboundedSender<ProcessExitEvent>,
        watched_pids: &mut HashSet<u32>,
    ) -> io::Result<bool> {
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::Replace(next_pids) => {
                    for pid in watched_pids
                        .difference(&next_pids)
                        .copied()
                        .collect::<Vec<_>>()
                    {
                        let change = new_kevent(
                            pid as libc::uintptr_t,
                            libc::EVFILT_PROC,
                            libc::EV_DELETE,
                            0,
                        );
                        if let Err(error) = register(kqueue, &change)
                            && !matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ESRCH))
                        {
                            return Err(error);
                        }
                        watched_pids.remove(&pid);
                    }

                    let added_pids = next_pids
                        .difference(watched_pids)
                        .copied()
                        .collect::<Vec<_>>();
                    for pid in added_pids {
                        if pid == 0 {
                            let _ = events.send(ProcessExitEvent::Exited(pid));
                            continue;
                        }
                        let Ok(process_id) = libc::pid_t::try_from(pid) else {
                            let _ = events.send(ProcessExitEvent::Exited(pid));
                            continue;
                        };
                        let change = new_kevent(
                            process_id as libc::uintptr_t,
                            libc::EVFILT_PROC,
                            libc::EV_ADD | libc::EV_ONESHOT,
                            libc::NOTE_EXIT,
                        );
                        match register(kqueue, &change) {
                            Ok(()) => {
                                watched_pids.insert(pid);
                            }
                            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => {
                                let _ = events.send(ProcessExitEvent::Exited(pid));
                            }
                            Err(error) => return Err(error),
                        }
                    }
                }
                Command::Shutdown => return Ok(true),
            }
        }
        Ok(false)
    }

    fn trigger_user_event(kqueue: RawFd) -> io::Result<()> {
        register(
            kqueue,
            &new_kevent(USER_EVENT_IDENT, libc::EVFILT_USER, 0, libc::NOTE_TRIGGER),
        )
    }

    fn register(kqueue: RawFd, change: &libc::kevent) -> io::Result<()> {
        // SAFETY: `change` is a valid one-element changelist and no eventlist is requested.
        let result =
            unsafe { libc::kevent(kqueue, change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if result == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn new_kevent(ident: libc::uintptr_t, filter: i16, flags: u16, fflags: u32) -> libc::kevent {
        libc::kevent {
            ident,
            filter,
            flags,
            fflags,
            data: 0,
            udata: std::ptr::null_mut(),
        }
    }

    fn empty_kevent() -> libc::kevent {
        new_kevent(0, 0, 0, 0)
    }
}
