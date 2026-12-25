//! The system-wide pty limit, past which tmux cannot create panes.

use std::fmt::Display;

const CAUSE: &str = "the system pty limit has been reached";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtyUsage {
    pub used: usize,
    pub max: usize,
}

pub(super) fn limit_message(usage: &Option<PtyUsage>) -> String {
    match *usage {
        Some(PtyUsage { used, max }) => format!("{CAUSE} ({used} of {max} ptys in use)"),
        None => CAUSE.to_string(),
    }
}

/// Same as `to_string`, except that a pty shortage hidden under the outer
/// contexts of an `anyhow::Error` stays visible.
///
/// It matches on the text because respawn errors carry the cause only as a string.
pub(crate) fn error_message(error: &impl Display) -> String {
    let chain = format!("{error:#}");
    if chain.contains(CAUSE) {
        chain
    } else {
        error.to_string()
    }
}

pub(super) fn current_usage() -> Option<PtyUsage> {
    let names = std::fs::read_dir("/dev")
        .ok()?
        .flatten()
        .map(|entry| entry.file_name());
    Some(PtyUsage {
        used: count_ptys(names),
        max: max_ptys()?,
    })
}

/// Only three-digit names are allocated ptys: `ttys0` to `ttysf` are nodes
/// that always exist.
fn count_ptys(names: impl Iterator<Item = impl AsRef<std::ffi::OsStr>>) -> usize {
    names
        .filter(|name| {
            name.as_ref()
                .to_str()
                .and_then(|name| name.strip_prefix("ttys"))
                .is_some_and(|n| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .count()
}

#[cfg(target_os = "macos")]
fn max_ptys() -> Option<usize> {
    let mut value: libc::c_int = 0;
    let mut len = size_of::<libc::c_int>();
    // SAFETY: `value` and `len` describe one writable `c_int`, and the null
    // new-value pointer makes this a read.
    let result = unsafe {
        libc::sysctlbyname(
            c"kern.tty.ptmx_max".as_ptr(),
            (&raw mut value).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (result == 0).then_some(value)?.try_into().ok()
}

#[cfg(not(target_os = "macos"))]
fn max_ptys() -> Option<usize> {
    None
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;
    use rstest::rstest;

    use super::*;

    #[test]
    fn counts_only_three_digit_pty_names() {
        let names = [
            "ttys0", "ttysf", "ttys000", "ttys123", "ttys1234", "ttys00a", "tty000", "null",
        ];

        assert_eq!(count_ptys(names.into_iter()), 2);
    }

    #[rstest]
    #[case::pty_shortage_under_a_context(
        anyhow!(limit_message(&None)).context("Failed to create tmux layout"),
        "Failed to create tmux layout: the system pty limit has been reached"
    )]
    #[case::other_cause_under_a_context(
        anyhow!("index in use").context("Failed to create tmux layout"),
        "Failed to create tmux layout"
    )]
    fn error_message_keeps_only_a_hidden_pty_shortage(
        #[case] error: anyhow::Error,
        #[case] expected: &str,
    ) {
        assert_eq!(error_message(&error), expected);
    }
}
