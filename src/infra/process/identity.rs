#[cfg(target_os = "linux")]
use std::fs;

use chrono::{DateTime, TimeDelta, Utc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProcessIdentity {
    pub(super) parent_pid: u32,
    pub(super) start_time: ProcessStartTime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProcessStartInfo {
    pub(crate) token: String,
    pub(crate) started_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ProcessStartTime {
    #[cfg(any(target_os = "linux", test))]
    Linux(u64),
    #[cfg(any(target_os = "macos", test))]
    MacOs { seconds: u64, microseconds: u64 },
}

impl ProcessStartTime {
    fn token(&self) -> String {
        match self {
            #[cfg(any(target_os = "linux", test))]
            Self::Linux(ticks) => format!("linux:{ticks}"),
            #[cfg(any(target_os = "macos", test))]
            Self::MacOs {
                seconds,
                microseconds,
            } => format!("macos:{seconds}:{microseconds}"),
        }
    }
}

pub(super) fn process_identity(pid: u32) -> Option<ProcessIdentity> {
    #[cfg(target_os = "linux")]
    {
        let stat = fs::read(format!("/proc/{pid}/stat")).ok()?;
        parse_linux_process_stat(pid, &stat)
    }

    #[cfg(target_os = "macos")]
    {
        let pid = libc::pid_t::try_from(pid).ok()?;
        let info = read_process_bsdinfo(pid)?;
        Some(ProcessIdentity {
            parent_pid: info.pbi_ppid,
            start_time: ProcessStartTime::MacOs {
                seconds: info.pbi_start_tvsec,
                microseconds: info.pbi_start_tvusec,
            },
        })
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// Returns an OS-provided process start token that distinguishes PID reuse.
pub(crate) fn process_start_time(pid: u32) -> Option<String> {
    process_identity(pid).map(|identity| identity.start_time.token())
}

pub(crate) fn process_start_time_matches(pid: u32, expected: &str) -> bool {
    process_start_time(pid).as_deref() == Some(expected)
}

/// Returns a process start token and timestamp from the same OS observation.
pub(crate) fn process_start_info(pid: u32) -> Option<ProcessStartInfo> {
    let identity = process_identity(pid)?;
    Some(ProcessStartInfo {
        token: identity.start_time.token(),
        started_at: process_started_at_from(identity.start_time)?,
    })
}

/// Returns the process start time as a UTC timestamp when the OS exposes it.
pub(crate) fn process_started_at(pid: u32) -> Option<DateTime<Utc>> {
    let identity = process_identity(pid)?;
    process_started_at_from(identity.start_time)
}

fn process_started_at_from(start_time: ProcessStartTime) -> Option<DateTime<Utc>> {
    #[cfg(target_os = "linux")]
    {
        #[cfg(not(test))]
        let ProcessStartTime::Linux(start_ticks) = start_time;
        #[cfg(test)]
        let start_ticks = match start_time {
            ProcessStartTime::Linux(start_ticks) => start_ticks,
            ProcessStartTime::MacOs { .. } => return None,
        };
        let boot_time_seconds = linux_boot_time_seconds()?;
        // SAFETY: `_SC_CLK_TCK` does not require a pointer argument.
        let clock_ticks_per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if clock_ticks_per_second <= 0 {
            return None;
        }
        linux_process_started_at(
            boot_time_seconds,
            start_ticks,
            u64::try_from(clock_ticks_per_second).ok()?,
        )
    }

    #[cfg(target_os = "macos")]
    {
        let ProcessStartTime::MacOs {
            seconds,
            microseconds,
        } = start_time
        else {
            return None;
        };
        macos_process_started_at(seconds, microseconds)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = start_time;
        None
    }
}

/// Whether a process started after `recorded_at`, which means that it reuses
/// the ID of the process that was recorded then.
pub(crate) fn process_started_after(
    process_started_at: DateTime<Utc>,
    recorded_at: DateTime<Utc>,
) -> bool {
    let resolution = TimeDelta::milliseconds(1).max(process_start_time_resolution());
    process_started_at.signed_duration_since(recorded_at) > resolution
}

/// Returns the precision of the OS-provided process start timestamp.
pub(crate) fn process_start_time_resolution() -> TimeDelta {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: `_SC_CLK_TCK` does not require a pointer argument.
        let clock_ticks_per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if clock_ticks_per_second > 0
            && let Ok(clock_ticks_per_second) = u64::try_from(clock_ticks_per_second)
        {
            let nanoseconds_per_tick =
                i64::try_from((1_000_000_000_u64 / clock_ticks_per_second).max(1)).unwrap_or(1);
            // `/proc/stat` exposes boot time only in whole seconds.
            return TimeDelta::seconds(1).max(TimeDelta::nanoseconds(nanoseconds_per_tick));
        }
        TimeDelta::seconds(1)
    }

    #[cfg(target_os = "macos")]
    {
        TimeDelta::microseconds(1)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        TimeDelta::seconds(1)
    }
}

#[cfg(target_os = "linux")]
fn linux_boot_time_seconds() -> Option<u64> {
    fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("btime ")?.parse().ok())
}

#[cfg(any(target_os = "linux", test))]
fn linux_process_started_at(
    boot_time_seconds: u64,
    start_ticks: u64,
    clock_ticks_per_second: u64,
) -> Option<DateTime<Utc>> {
    if clock_ticks_per_second == 0 {
        return None;
    }

    let seconds = boot_time_seconds.checked_add(start_ticks / clock_ticks_per_second)?;
    let seconds = i64::try_from(seconds).ok()?;
    let subsecond_ticks = start_ticks % clock_ticks_per_second;
    let nanoseconds = u32::try_from(
        u128::from(subsecond_ticks) * 1_000_000_000 / u128::from(clock_ticks_per_second),
    )
    .ok()?;
    DateTime::from_timestamp(seconds, nanoseconds)
}

#[cfg(any(target_os = "macos", test))]
fn macos_process_started_at(seconds: u64, microseconds: u64) -> Option<DateTime<Utc>> {
    if microseconds >= 1_000_000 {
        return None;
    }
    DateTime::from_timestamp(i64::try_from(seconds).ok()?, (microseconds * 1_000) as u32)
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_process_stat(pid: u32, stat: &[u8]) -> Option<ProcessIdentity> {
    const PARENT_PID_INDEX_AFTER_COMMAND: usize = 1;
    const START_TIME_INDEX_AFTER_COMMAND: usize = 19;

    let command_start = stat.iter().position(|&byte| byte == b'(')?;
    let command_end = stat.iter().rposition(|&byte| byte == b')')?;
    if command_end <= command_start {
        return None;
    }

    let stat_pid = std::str::from_utf8(stat.get(..command_start)?)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()?;
    if stat_pid != pid {
        return None;
    }

    let mut fields = std::str::from_utf8(stat.get(command_end + 1..)?)
        .ok()?
        .split_whitespace();
    Some(ProcessIdentity {
        parent_pid: fields
            .clone()
            .nth(PARENT_PID_INDEX_AFTER_COMMAND)?
            .parse::<u32>()
            .ok()?,
        start_time: ProcessStartTime::Linux(
            fields
                .nth(START_TIME_INDEX_AFTER_COMMAND)?
                .parse::<u64>()
                .ok()?,
        ),
    })
}

#[cfg(target_os = "macos")]
fn read_process_bsdinfo(pid: libc::pid_t) -> Option<libc::proc_bsdinfo> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    // SAFETY: `info` points to writable storage sized for `proc_bsdinfo`.
    let size = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int,
        )
    };
    if size != std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int {
        return None;
    }

    // SAFETY: `proc_pidinfo` filled the entire struct as checked above.
    Some(unsafe { info.assume_init() })
}

#[cfg(test)]
mod tests {
    use super::{
        ProcessIdentity, ProcessStartTime, linux_process_started_at, macos_process_started_at,
        parse_linux_process_stat,
    };
    use rstest::rstest;

    #[rstest]
    #[case::linux_tick_fraction(
        1_700_000_000,
        15,
        10,
        Some(
            chrono::DateTime::<chrono::Utc>::from_timestamp(1_700_000_001, 500_000_000)
                .expect("timestamp"),
        ),
    )]
    #[case::zero_tick_rate(1_700_000_000, 15, 0, None)]
    fn linux_process_started_at_cases(
        #[case] boot_time_seconds: u64,
        #[case] start_ticks: u64,
        #[case] clock_ticks_per_second: u64,
        #[case] expected: Option<chrono::DateTime<chrono::Utc>>,
    ) {
        assert_eq!(
            linux_process_started_at(boot_time_seconds, start_ticks, clock_ticks_per_second),
            expected,
        );
    }

    #[rstest]
    #[case::microsecond_precision(
        1_700_000_000,
        123_456,
        Some(
            chrono::DateTime::<chrono::Utc>::from_timestamp(1_700_000_000, 123_456_000)
                .expect("timestamp"),
        ),
    )]
    #[case::invalid_microseconds(1_700_000_000, 1_000_000, None)]
    fn macos_process_started_at_cases(
        #[case] seconds: u64,
        #[case] microseconds: u64,
        #[case] expected: Option<chrono::DateTime<chrono::Utc>>,
    ) {
        assert_eq!(macos_process_started_at(seconds, microseconds), expected,);
    }

    #[rstest]
    #[case::linux(ProcessStartTime::Linux(123), "linux:123")]
    #[case::macos(
        ProcessStartTime::MacOs {
            seconds: 123,
            microseconds: 456,
        },
        "macos:123:456",
    )]
    fn process_start_time_token_cases(
        #[case] start_time: ProcessStartTime,
        #[case] expected: &str,
    ) {
        assert_eq!(start_time.token(), expected);
    }

    #[rstest]
    #[case::simple_command(
        b"42 (claude) S 7 8 9 0 -1 0 0 0 0 0 0 0 0 0 0 0 0 0 12345",
        42,
        Some(ProcessIdentity {
            parent_pid: 7,
            start_time: ProcessStartTime::Linux(12345),
        }),
    )]
    #[case::command_with_spaces_and_parentheses(
        b"42 (worker (nested) name) S 7 8 9 0 -1 0 0 0 0 0 0 0 0 0 0 0 0 0 12345",
        42,
        Some(ProcessIdentity {
            parent_pid: 7,
            start_time: ProcessStartTime::Linux(12345),
        }),
    )]
    #[case::different_pid(b"42 (claude) S 7 8 9 0 -1 0 0 0 0 0 0 0 0 0 0 0 0 0 12345", 43, None)]
    #[case::missing_parent(b"42 (claude)", 42, None)]
    #[case::missing_start_time(b"42 (claude) S 7", 42, None)]
    #[case::truncated_unicode_command_name(
        b"42 (worker-\xe2\x82) S 7 8 9 0 -1 0 0 0 0 0 0 0 0 0 0 0 0 0 12345",
        42,
        Some(ProcessIdentity {
            parent_pid: 7,
            start_time: ProcessStartTime::Linux(12345),
        }),
    )]
    fn parse_linux_process_stat_cases(
        #[case] stat: &[u8],
        #[case] pid: u32,
        #[case] expected: Option<ProcessIdentity>,
    ) {
        assert_eq!(parse_linux_process_stat(pid, stat), expected);
    }
}
