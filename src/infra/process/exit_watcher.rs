use std::collections::HashMap;
use std::io;

use tokio::sync::mpsc;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProcessExitEvent {
    Exited { pid: u32, start_time: String },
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

    pub(crate) fn replace_watched_processes(
        &self,
        processes: HashMap<u32, String>,
    ) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            self.inner.replace_watched_processes(processes)
        }
        #[cfg(target_os = "linux")]
        {
            self.inner.replace_watched_processes(processes)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = processes;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "event-driven process-exit watching is unavailable on this platform",
            ))
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::collections::HashMap;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::sync::Arc;
    use std::sync::mpsc as std_mpsc;
    use std::thread::{self, JoinHandle};

    use tokio::sync::mpsc;

    use super::ProcessExitEvent;

    const USER_EVENT_IDENT: libc::uintptr_t = 1;

    #[derive(PartialEq, Eq)]
    struct WatchedProcess {
        start_time: String,
        generation: usize,
    }

    enum Command {
        Replace(HashMap<u32, String>),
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
                    std::ptr::null_mut(),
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

        pub(super) fn replace_watched_processes(
            &self,
            processes: HashMap<u32, String>,
        ) -> io::Result<()> {
            self.commands
                .send(Command::Replace(processes))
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
        let mut watched_pids = HashMap::new();
        let mut next_generation = 1_usize;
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

            let mut ready_events = ready_events.iter().take(ready as usize);
            for event in ready_events
                .clone()
                .filter(|event| event.filter == libc::EVFILT_PROC)
            {
                let pid = event.ident as u32;
                if let Some(exit) =
                    take_process_exit_event(&mut watched_pids, pid, event.udata as usize)
                    && events.send(exit).is_err()
                {
                    return;
                }
            }
            if ready_events.any(|event| event.filter == libc::EVFILT_USER) {
                match receive_commands(
                    kqueue.as_raw_fd(),
                    &commands,
                    &events,
                    &mut watched_pids,
                    &mut next_generation,
                ) {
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
        kqueue: RawFd,
        commands: &std_mpsc::Receiver<Command>,
        events: &mpsc::UnboundedSender<ProcessExitEvent>,
        watched_pids: &mut HashMap<u32, WatchedProcess>,
        next_generation: &mut usize,
    ) -> io::Result<bool> {
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::Replace(next_pids) => {
                    for pid in watched_pids
                        .iter()
                        .filter_map(|(pid, process)| {
                            (next_pids.get(pid) != Some(&process.start_time)).then_some(*pid)
                        })
                        .collect::<Vec<_>>()
                    {
                        let change = new_kevent(
                            pid as libc::uintptr_t,
                            libc::EVFILT_PROC,
                            libc::EV_DELETE,
                            0,
                            std::ptr::null_mut(),
                        );
                        if let Err(error) = register(kqueue, &change)
                            && !matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ESRCH))
                        {
                            return Err(error);
                        }
                        watched_pids.remove(&pid);
                    }

                    let added_processes = next_pids
                        .into_iter()
                        .filter(|(pid, start_time)| {
                            watched_pids
                                .get(pid)
                                .is_none_or(|process| &process.start_time != start_time)
                        })
                        .collect::<Vec<_>>();
                    for (pid, start_time) in added_processes {
                        if crate::infra::process::process_start_time(pid).as_deref()
                            != Some(start_time.as_str())
                        {
                            if events
                                .send(ProcessExitEvent::Exited { pid, start_time })
                                .is_err()
                            {
                                return Ok(true);
                            }
                            continue;
                        }
                        if pid == 0 {
                            let _ = events.send(ProcessExitEvent::Exited { pid, start_time });
                            continue;
                        }
                        let Ok(process_id) = libc::pid_t::try_from(pid) else {
                            let _ = events.send(ProcessExitEvent::Exited { pid, start_time });
                            continue;
                        };
                        let generation = *next_generation;
                        *next_generation = (*next_generation).wrapping_add(1).max(1);
                        let change = new_kevent(
                            process_id as libc::uintptr_t,
                            libc::EVFILT_PROC,
                            libc::EV_ADD | libc::EV_ONESHOT,
                            libc::NOTE_EXIT,
                            std::ptr::without_provenance_mut(generation),
                        );
                        match register(kqueue, &change) {
                            Ok(()) => {
                                if crate::infra::process::process_start_time(pid).as_deref()
                                    == Some(start_time.as_str())
                                {
                                    watched_pids.insert(
                                        pid,
                                        WatchedProcess {
                                            start_time,
                                            generation,
                                        },
                                    );
                                } else {
                                    let change = new_kevent(
                                        pid as libc::uintptr_t,
                                        libc::EVFILT_PROC,
                                        libc::EV_DELETE,
                                        0,
                                        std::ptr::null_mut(),
                                    );
                                    if let Err(error) = register(kqueue, &change)
                                        && !matches!(
                                            error.raw_os_error(),
                                            Some(libc::ENOENT | libc::ESRCH)
                                        )
                                    {
                                        return Err(error);
                                    }
                                    if events
                                        .send(ProcessExitEvent::Exited { pid, start_time })
                                        .is_err()
                                    {
                                        return Ok(true);
                                    }
                                }
                            }
                            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => {
                                let _ = events.send(ProcessExitEvent::Exited { pid, start_time });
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
            &new_kevent(
                USER_EVENT_IDENT,
                libc::EVFILT_USER,
                0,
                libc::NOTE_TRIGGER,
                std::ptr::null_mut(),
            ),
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

    fn take_process_exit_event(
        watched_processes: &mut HashMap<u32, WatchedProcess>,
        pid: u32,
        generation: usize,
    ) -> Option<ProcessExitEvent> {
        let process = watched_processes.get(&pid)?;
        if process.generation != generation {
            return None;
        }
        let process = watched_processes.remove(&pid)?;
        Some(ProcessExitEvent::Exited {
            pid,
            start_time: process.start_time,
        })
    }

    fn new_kevent(
        ident: libc::uintptr_t,
        filter: i16,
        flags: u16,
        fflags: u32,
        udata: *mut libc::c_void,
    ) -> libc::kevent {
        libc::kevent {
            ident,
            filter,
            flags,
            fflags,
            data: 0,
            udata,
        }
    }

    fn empty_kevent() -> libc::kevent {
        new_kevent(0, 0, 0, 0, std::ptr::null_mut())
    }

    #[cfg(test)]
    mod tests {
        use std::collections::HashMap;

        use super::{WatchedProcess, take_process_exit_event};
        use crate::infra::process::ProcessExitEvent;

        #[test]
        fn ignores_an_exit_event_from_a_replaced_pid_watch() {
            let pid = 31_415;
            let mut watched_processes = HashMap::from([(
                pid,
                WatchedProcess {
                    start_time: "fixture-new-process".to_owned(),
                    generation: 2,
                },
            )]);

            let stale_event = take_process_exit_event(&mut watched_processes, pid, 1);
            let current_event = take_process_exit_event(&mut watched_processes, pid, 2);
            assert_eq!(
                (stale_event, current_event, watched_processes.is_empty(),),
                (
                    None,
                    Some(ProcessExitEvent::Exited {
                        pid,
                        start_time: "fixture-new-process".to_owned(),
                    }),
                    true,
                ),
            );
        }
    }
}
