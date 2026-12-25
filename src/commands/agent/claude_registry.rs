//! Reader for Claude Code's own per-process session registry
//! (`~/.claude/sessions/<pid>.json`).
//!
//! This file is written by the Claude Code CLI itself, not by armyknife. Its
//! `name` field is the only identifier `SendMessage`/`ListAgents` accept as a
//! target, and armyknife has no other source for it (`ListAgents` output is
//! not addressable programmatically). This module is the single place that
//! understands the file's shape, so a future Claude Code format change only
//! needs a fix here.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Context;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct RegistryEntry {
    #[serde(rename = "sessionId")]
    session_id: String,
    pid: u32,
    #[serde(default)]
    name: Option<String>,
    /// Unix-epoch milliseconds when Claude wrote this process's registry
    /// entry. This can be later than the OS process start. Used to break ties
    /// when the same `session_id` shows up in more than one file -- e.g. a
    /// crashed process's file lingering alongside the file of a later
    /// `claude --resume` of the same session -- by keeping the entry from
    /// the most recently started process instead of whichever `read_dir`
    /// happens to list last.
    #[serde(default, rename = "startedAt")]
    started_at: Option<u64>,
    #[serde(default, rename = "messagingSocketPath")]
    messaging_socket_path: Option<String>,
    #[serde(default)]
    tmux: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default, rename = "statusUpdatedAt")]
    status_updated_at: Option<u64>,
}

/// What Claude Code reports about the turn of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TurnStatus {
    Idle,
    /// A new `since` means another turn. While a subagent runs, it stays the same
    /// even after the turn ends.
    Busy {
        since: u64,
    },
    Other,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ProcessSessionInfo {
    pub(crate) session_id: Option<String>,
    pub(crate) remote_control: Result<bool, String>,
}

/// Parses the JSON value at the start of a registry file and ignores what
/// follows it. Claude Code can leave stray bytes after the object (seen as a
/// doubled closing brace after a disk-full period) and then stops rewriting
/// the file, so a strict parse would hide a live session until it exits.
fn parse_registry_file<'de, T: Deserialize<'de>>(content: &'de str) -> serde_json::Result<T> {
    T::deserialize(&mut serde_json::Deserializer::from_str(content))
}

/// Reads every `~/.claude/sessions/*.json` file into a `session_id ->
/// RegistryEntry` map, keeping only the most recently started entry per
/// `session_id` (see `RegistryEntry::started_at`) among those `is_running`
/// accepts. Files that can't be read or parsed (unrelated `.lock`/`.key`
/// companions, a corrupted or future/incompatible format) are skipped, so their
/// sessions look unregistered; only a failure to list the directory is an error.
fn load_registry_entries_in(
    home: &Path,
    is_running: impl Fn(&RegistryEntry) -> bool,
) -> std::io::Result<HashMap<String, RegistryEntry>> {
    let dir = home.join(".claude").join("sessions");

    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => return Err(error),
    };

    let mut best: HashMap<String, RegistryEntry> = HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();

        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }

        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(parsed) = parse_registry_file::<RegistryEntry>(&content) else {
            continue;
        };
        if !is_running(&parsed) {
            continue;
        }

        let is_older = best
            .get(&parsed.session_id)
            .is_some_and(|existing| existing.started_at >= parsed.started_at);
        if !is_older {
            best.insert(parsed.session_id.clone(), parsed);
        }
    }

    Ok(best)
}

/// Whether the process that wrote `entry` still runs. A process that started
/// after the entry was written took over the pid of one that exited.
fn is_registrant_running(entry: &RegistryEntry) -> bool {
    if !crate::infra::process::is_process_alive(entry.pid) {
        return false;
    }
    let registered_at = entry
        .started_at
        .and_then(|millis| i64::try_from(millis).ok())
        .and_then(DateTime::from_timestamp_millis);
    let Some((registered_at, process_started_at)) =
        registered_at.zip(crate::infra::process::process_started_at(entry.pid))
    else {
        return true;
    };
    !crate::infra::process::process_started_after(process_started_at, registered_at)
}

/// The running Claude Code process that has registered `session_id`. Fails
/// when the registry cannot be read, which does not mean that none has.
pub(crate) fn running_pid(session_id: &str) -> anyhow::Result<Option<u32>> {
    Ok(running_pids()?.get(session_id).copied())
}

/// The running Claude Code processes keyed by their session IDs. Loading the
/// map once lets a sweep resolve multiple records without rereading the whole
/// registry for each one.
pub(crate) fn running_pids() -> anyhow::Result<HashMap<String, u32>> {
    let home = crate::shared::dirs::home_dir().context("failed to find the home directory")?;
    let entries = load_registry_entries_in(&home, is_registrant_running)
        .context("failed to read the Claude Code session registry")?;
    Ok(entries
        .into_iter()
        .map(|(session_id, entry)| (session_id, entry.pid))
        .collect())
}

/// `None` when no running process reports a readable status for `session_id`.
pub(crate) fn turn_status(session_id: &str) -> Option<TurnStatus> {
    let home = crate::shared::dirs::home_dir()?;
    turn_status_in(&home, session_id, is_registrant_running)
}

fn turn_status_in(
    home: &Path,
    session_id: &str,
    is_running: impl Fn(&RegistryEntry) -> bool,
) -> Option<TurnStatus> {
    let entry = load_registry_entries_in(home, is_running)
        .ok()?
        .remove(session_id)?;
    match entry.status.as_deref()? {
        // `shell`: the turn has ended, and only a background shell is still running.
        "idle" | "shell" => Some(TurnStatus::Idle),
        "busy" => entry
            .status_updated_at
            .map(|since| TurnStatus::Busy { since }),
        _ => Some(TurnStatus::Other),
    }
}

/// Reads every `~/.claude/sessions/*.json` file and returns a
/// `session_id -> name` map of running processes. Entries with no name are
/// skipped -- callers treat a missing entry as "name unresolvable".
pub fn load_name_map() -> HashMap<String, String> {
    let Some(home) = crate::shared::dirs::home_dir() else {
        return HashMap::new();
    };
    load_name_map_in(&home, is_registrant_running)
}

fn load_name_map_in(
    home: &Path,
    is_running: impl Fn(&RegistryEntry) -> bool,
) -> HashMap<String, String> {
    load_registry_entries_in(home, is_running)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(session_id, entry)| {
            entry
                .name
                .filter(|n| !n.is_empty())
                .map(|name| (session_id, name))
        })
        .collect()
}

/// Registry fields needed to open a `SendMessage` connection to a session:
/// its pid (to locate the peer-token key file, `<pid>.*.key`) and the Unix
/// domain socket Claude Code listens on for messaging.
/// `messaging_socket_path` is `None` when the session was started by a
/// Claude Code build that predates peer messaging -- callers must treat
/// that as "cannot notify", not silently skip it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerConnection {
    pub session_id: String,
    pub pid: u32,
    pub messaging_socket_path: Option<String>,
}

/// Looks up the `PeerConnection` for `session_id`, or `None` if Claude
/// Code's session registry has no entry for it (process exited, or the
/// session ID is unknown).
pub fn load_peer_connection(session_id: &str) -> Option<PeerConnection> {
    let home = crate::shared::dirs::home_dir()?;
    load_peer_connection_in(&home, session_id, is_registrant_running)
}

/// Looks up the newest registry entry whose tmux location exactly matches
/// `tmux`, such as `session:@12.%34`.
pub fn load_peer_connection_by_tmux(tmux: &str) -> Option<PeerConnection> {
    let home = crate::shared::dirs::home_dir()?;
    load_peer_connection_by_tmux_in(&home, tmux, is_registrant_running)
}

fn load_peer_connection_by_tmux_in(
    home: &Path,
    tmux: &str,
    is_running: impl Fn(&RegistryEntry) -> bool,
) -> Option<PeerConnection> {
    load_registry_entries_in(home, is_running)
        .unwrap_or_default()
        .into_values()
        .filter(|entry| entry.tmux.as_deref() == Some(tmux))
        .max_by_key(|entry| entry.started_at)
        .map(|entry| PeerConnection {
            session_id: entry.session_id,
            pid: entry.pid,
            messaging_socket_path: entry.messaging_socket_path,
        })
}

/// Returns whether the Claude Code process `pid` currently has a Remote
/// Control connection. A missing registry file counts as no connection:
/// non-Claude processes and Claude Code builds without a registry have none.
pub fn has_remote_control(pid: u32) -> anyhow::Result<bool> {
    match crate::shared::dirs::home_dir() {
        Some(home) => has_remote_control_in(&home, pid),
        None => Ok(false),
    }
}

/// Returns the session ID currently associated with a Claude process, when
/// its per-PID registry entry is available and belongs to that PID.
pub(crate) fn session_id_for_pid(pid: u32) -> Option<String> {
    let home = crate::shared::dirs::home_dir()?;
    session_id_for_pid_in(&home, pid)
}

/// Reads the process session ID and Remote Control state from one registry parse.
pub(crate) fn process_session_info_for_pid(pid: u32) -> ProcessSessionInfo {
    match crate::shared::dirs::home_dir() {
        Some(home) => process_session_info_for_pid_in(&home, pid),
        None => ProcessSessionInfo {
            session_id: None,
            remote_control: Ok(false),
        },
    }
}

/// Returns the session ID for a live Claude process only when the registry
/// timestamp is consistent with the operating system's PID start time.
pub(crate) fn session_id_for_live_pid(pid: u32) -> Option<String> {
    let home = crate::shared::dirs::home_dir()?;
    let process_start_token = crate::infra::process::process_start_time(pid)?;
    let process_started_at = crate::infra::process::process_started_at(pid)?;
    let resolution =
        TimeDelta::milliseconds(1).max(crate::infra::process::process_start_time_resolution());
    let session_id = session_id_for_live_pid_in(&home, pid, Some(process_started_at), resolution)?;
    retain_session_id_for_pid_start(
        Some(session_id),
        &process_start_token,
        crate::infra::process::process_start_time(pid).as_deref(),
    )
}

fn session_id_for_pid_in(home: &Path, pid: u32) -> Option<String> {
    registry_entry_for_pid_in(home, pid).map(|entry| entry.session_id)
}

fn process_session_info_for_pid_in(home: &Path, pid: u32) -> ProcessSessionInfo {
    let path = home
        .join(".claude")
        .join("sessions")
        .join(format!("{pid}.json"));
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return ProcessSessionInfo {
                session_id: None,
                remote_control: Ok(false),
            };
        }
        Err(error) => {
            return ProcessSessionInfo {
                session_id: None,
                remote_control: Err(format!("failed to read {}: {error}", path.display())),
            };
        }
    };
    let entry = match parse_registry_file::<serde_json::Value>(&content) {
        Ok(entry) => entry,
        Err(error) => {
            return ProcessSessionInfo {
                session_id: None,
                remote_control: Err(format!("failed to parse {}: {error}", path.display())),
            };
        }
    };

    let session_id = entry
        .get("pid")
        .and_then(serde_json::Value::as_u64)
        .and_then(|current_pid| u32::try_from(current_pid).ok())
        .filter(|&current_pid| current_pid == pid)
        .and_then(|_| entry.get("sessionId"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);
    let remote_control = entry
        .get("bridgeSessionId")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|id| !id.is_empty());

    ProcessSessionInfo {
        session_id,
        remote_control: Ok(remote_control),
    }
}

fn registry_entry_for_pid_in(home: &Path, pid: u32) -> Option<RegistryEntry> {
    let path = home
        .join(".claude")
        .join("sessions")
        .join(format!("{pid}.json"));
    let content = std::fs::read_to_string(path).ok()?;
    let entry: RegistryEntry = parse_registry_file(&content).ok()?;
    (entry.pid == pid).then_some(entry)
}

fn session_id_for_live_pid_in(
    home: &Path,
    pid: u32,
    process_started_at: Option<DateTime<Utc>>,
    resolution: TimeDelta,
) -> Option<String> {
    let entry = registry_entry_for_pid_in(home, pid)?;
    registry_start_matches_process(entry.started_at, process_started_at, resolution)
        .then_some(entry.session_id)
}

fn registry_start_matches_process(
    registry_started_at_millis: Option<u64>,
    process_started_at: Option<DateTime<Utc>>,
    resolution: TimeDelta,
) -> bool {
    let Some(registry_started_at_millis) = registry_started_at_millis else {
        return false;
    };
    let Some(process_started_at) = process_started_at else {
        return false;
    };
    let Ok(registry_started_at_millis) = i64::try_from(registry_started_at_millis) else {
        return false;
    };
    let Some(registry_started_at) =
        DateTime::<Utc>::from_timestamp_millis(registry_started_at_millis)
    else {
        return false;
    };
    let Some(earliest) = process_started_at.checked_sub_signed(resolution) else {
        return false;
    };
    // Claude writes its per-process registry after the process has started.
    let Some(latest) = process_started_at.checked_add_signed(TimeDelta::seconds(30)) else {
        return false;
    };
    (earliest..=latest).contains(&registry_started_at)
}

fn retain_session_id_for_pid_start(
    session_id: Option<String>,
    expected_start_token: &str,
    current_start_token: Option<&str>,
) -> Option<String> {
    (current_start_token == Some(expected_start_token))
        .then_some(session_id)
        .flatten()
}

fn has_remote_control_in(home: &Path, pid: u32) -> anyhow::Result<bool> {
    process_session_info_for_pid_in(home, pid)
        .remote_control
        .map_err(anyhow::Error::msg)
}

fn load_peer_connection_in(
    home: &Path,
    session_id: &str,
    is_running: impl Fn(&RegistryEntry) -> bool,
) -> Option<PeerConnection> {
    load_registry_entries_in(home, is_running)
        .unwrap_or_default()
        .remove(session_id)
        .map(|entry| PeerConnection {
            session_id: entry.session_id,
            pid: entry.pid,
            messaging_socket_path: entry.messaging_socket_path,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::{fixture, rstest};
    use std::fs;
    use tempfile::TempDir;

    fn write_files(home: &Path, files: &[(&str, &str)]) {
        let dir = home.join(".claude").join("sessions");
        fs::create_dir_all(&dir).unwrap();
        for (filename, content) in files {
            fs::write(dir.join(filename), content).unwrap();
        }
    }

    #[fixture]
    fn home() -> TempDir {
        TempDir::new().expect("temporary directory")
    }

    #[rstest]
    #[case::matching_pid(
        111,
        Some(r#"{"pid":111,"sessionId":"session-alpha"}"#),
        Some("session-alpha")
    )]
    #[case::mismatched_pid(111, Some(r#"{"pid":222,"sessionId":"session-alpha"}"#), None)]
    #[case::missing_entry(111, None, None)]
    fn resolves_current_session_for_pid(
        home: TempDir,
        #[case] pid: u32,
        #[case] registry_content: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        if let Some(content) = registry_content {
            write_files(home.path(), &[("111.json", content)]);
        }

        assert_eq!(session_id_for_pid_in(home.path(), pid).as_deref(), expected,);
    }

    #[rstest]
    #[case::registry_written_after_process_start(
        r#"{"pid":111,"sessionId":"session-alpha","startedAt":1700000012000}"#,
        Some(1_700_000_000_000),
        Some("session-alpha")
    )]
    #[case::registry_written_too_long_after_process_start(
        r#"{"pid":111,"sessionId":"session-alpha","startedAt":1700000031000}"#,
        Some(1_700_000_000_000),
        None
    )]
    #[case::registry_precedes_process_start(
        r#"{"pid":111,"sessionId":"session-alpha","startedAt":1699999999998}"#,
        Some(1_700_000_000_000),
        None
    )]
    #[case::missing_registry_start_time(
        r#"{"pid":111,"sessionId":"session-alpha"}"#,
        Some(1_700_000_000_000),
        None
    )]
    #[case::process_start_time_unavailable(
        r#"{"pid":111,"sessionId":"session-alpha","startedAt":1700000012000}"#,
        None,
        None
    )]
    fn resolves_live_session_only_for_current_pid(
        home: TempDir,
        #[case] registry_content: &str,
        #[case] process_started_at_millis: Option<i64>,
        #[case] expected: Option<&str>,
    ) {
        write_files(home.path(), &[("111.json", registry_content)]);
        let process_started_at =
            process_started_at_millis.and_then(DateTime::<Utc>::from_timestamp_millis);

        assert_eq!(
            session_id_for_live_pid_in(
                home.path(),
                111,
                process_started_at,
                TimeDelta::milliseconds(1),
            )
            .as_deref(),
            expected,
        );
    }

    #[rstest]
    #[case::same_process_start("process-start-a", Some("process-start-a"), Some("session-alpha"))]
    #[case::pid_reused("process-start-a", Some("process-start-b"), None)]
    #[case::process_exited("process-start-a", None, None)]
    fn keeps_registry_session_only_for_same_pid_start(
        #[case] expected_start_token: &str,
        #[case] current_start_token: Option<&str>,
        #[case] expected_session_id: Option<&str>,
    ) {
        assert_eq!(
            retain_session_id_for_pid_start(
                Some("session-alpha".to_string()),
                expected_start_token,
                current_start_token,
            )
            .as_deref(),
            expected_session_id,
        );
    }

    fn expected_map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[rstest]
    #[case::joins_multiple_entries_by_session_id(
        &[
            ("111.json", r#"{"pid":111,"sessionId":"aaa","name":"repo-1a"}"#),
            ("222.json", r#"{"pid":222,"sessionId":"bbb","name":"repo-2b"}"#),
        ],
        &[("aaa", "repo-1a"), ("bbb", "repo-2b")]
    )]
    #[case::skips_entries_without_a_name(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa"}"#)],
        &[]
    )]
    #[case::skips_non_json_companion_files(
        &[
            ("111.key", "not json"),
            ("111.json.lock", ""),
            ("111.json", r#"{"pid":111,"sessionId":"aaa","name":"repo-1a"}"#),
        ],
        &[("aaa", "repo-1a")]
    )]
    #[case::prefers_the_entry_with_the_later_started_at_on_session_id_collision(
        &[
            ("111.json", r#"{"pid":111,"sessionId":"aaa","name":"stale-crashed","startedAt":1000}"#),
            ("222.json", r#"{"pid":222,"sessionId":"aaa","name":"resumed","startedAt":2000}"#),
        ],
        &[("aaa", "resumed")]
    )]
    #[case::prefers_a_timestamped_entry_over_one_with_no_started_at(
        &[
            ("111.json", r#"{"pid":111,"sessionId":"aaa","name":"no-timestamp"}"#),
            ("222.json", r#"{"pid":222,"sessionId":"aaa","name":"timestamped","startedAt":2000}"#),
        ],
        &[("aaa", "timestamped")]
    )]
    #[case::reads_an_entry_followed_by_stray_bytes(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa","name":"repo-1a"}}"#)],
        &[("aaa", "repo-1a")]
    )]
    #[case::skips_an_entry_cut_off_before_its_end(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa","name":"repo-1a""#)],
        &[]
    )]
    fn load_name_map_in_cases(
        home: TempDir,
        #[case] files: &[(&str, &str)],
        #[case] expected: &[(&str, &str)],
    ) {
        write_files(home.path(), files);

        let map = load_name_map_in(home.path(), |_| true);

        assert_eq!(map, expected_map(expected));
    }

    #[rstest]
    fn load_name_map_in_returns_empty_when_sessions_dir_is_missing(home: TempDir) {
        let map = load_name_map_in(home.path(), |_| true);

        assert_eq!(map, HashMap::new());
    }

    #[test]
    fn entries_of_processes_that_are_gone_do_not_resolve() {
        let home = TempDir::new().unwrap();
        let own = std::process::id();
        let gone = u32::MAX;
        write_files(
            home.path(),
            &[
                (
                    "1.json",
                    &format!(r#"{{"pid":{gone},"sessionId":"exited","name":"exited"}}"#),
                ),
                // Registered before this process, which now holds the pid, started.
                (
                    "2.json",
                    &format!(
                        r#"{{"pid":{own},"sessionId":"reused","name":"reused","startedAt":1000}}"#
                    ),
                ),
                (
                    "3.json",
                    &format!(r#"{{"pid":{own},"sessionId":"resumed","name":"running"}}"#),
                ),
                // Newer than the running entry of the same session.
                (
                    "4.json",
                    &format!(
                        r#"{{"pid":{gone},"sessionId":"resumed","name":"newer","startedAt":2000}}"#
                    ),
                ),
            ],
        );

        let map = load_name_map_in(home.path(), is_registrant_running);

        assert_eq!(map, expected_map(&[("resumed", "running")]));
    }

    #[rstest]
    #[case::registered_after_the_process_started(std::process::id(), Some(1_000), true)]
    #[case::registered_before_the_process_started(std::process::id(), Some(-60_000), false)]
    #[case::no_registration_time(std::process::id(), None, true)]
    #[case::exited_process(u32::MAX, None, false)]
    fn registrant_runs_unless_it_exited_or_lost_its_pid(
        #[case] pid: u32,
        #[case] registered_after_millis: Option<i64>,
        #[case] expected: bool,
    ) {
        let own_start = crate::infra::process::process_started_at(std::process::id())
            .expect("own start time")
            .timestamp_millis();
        let entry = RegistryEntry {
            session_id: "aaa".to_string(),
            pid,
            name: None,
            started_at: registered_after_millis
                .map(|offset| u64::try_from(own_start + offset).expect("positive timestamp")),
            messaging_socket_path: None,
            tmux: None,
            status: None,
            status_updated_at: None,
        };

        assert_eq!(is_registrant_running(&entry), expected);
    }

    #[test]
    fn load_registry_entries_in_fails_when_the_registry_cannot_be_read() {
        let home = TempDir::new().unwrap();
        fs::create_dir(home.path().join(".claude")).unwrap();
        fs::write(home.path().join(".claude").join("sessions"), "").unwrap();

        let result = load_registry_entries_in(home.path(), |_| true);

        assert_eq!(
            result
                .map(|entries| entries.len())
                .map_err(|error| error.kind()),
            Err(std::io::ErrorKind::NotADirectory),
        );
    }

    #[rstest]
    #[case::idle(r#""status":"idle","statusUpdatedAt":1000"#, Some(TurnStatus::Idle))]
    #[case::idle_without_update_time(r#""status":"idle""#, Some(TurnStatus::Idle))]
    #[case::background_shell_after_the_turn(
        r#""status":"shell","statusUpdatedAt":1000"#,
        Some(TurnStatus::Idle)
    )]
    #[case::busy(
        r#""status":"busy","statusUpdatedAt":1000"#,
        Some(TurnStatus::Busy { since: 1000 })
    )]
    #[case::busy_without_update_time(r#""status":"busy""#, None)]
    #[case::another_status(r#""status":"example""#, Some(TurnStatus::Other))]
    #[case::no_status(r#""statusUpdatedAt":1000"#, None)]
    fn turn_status_in_cases(
        home: TempDir,
        #[case] fields: &str,
        #[case] expected: Option<TurnStatus>,
    ) {
        let content = format!(r#"{{"pid":111,"sessionId":"aaa",{fields}}}"#);
        write_files(home.path(), &[("111.json", &content)]);

        assert_eq!(turn_status_in(home.path(), "aaa", |_| true), expected);
    }

    #[rstest]
    #[case::finds_the_matching_entry(
        &[
            (
                "111.json",
                r#"{"pid":111,"sessionId":"aaa","messagingSocketPath":"/tmp/cc-socks/111.sock"}"#,
            ),
            ("222.json", r#"{"pid":222,"sessionId":"bbb"}"#),
        ],
        "aaa",
        Some(PeerConnection {
            session_id: "aaa".to_string(),
            pid: 111,
            messaging_socket_path: Some("/tmp/cc-socks/111.sock".to_string()),
        })
    )]
    #[case::none_when_socket_path_is_absent_old_build(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa"}"#)],
        "aaa",
        Some(PeerConnection {
            session_id: "aaa".to_string(),
            pid: 111,
            messaging_socket_path: None,
        })
    )]
    #[case::none_when_session_id_is_unknown(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa"}"#)],
        "bbb",
        None
    )]
    #[case::prefers_the_entry_with_the_later_started_at_on_session_id_collision(
        &[
            (
                "111.json",
                r#"{"pid":111,"sessionId":"aaa","startedAt":1000,"messagingSocketPath":"/tmp/cc-socks/111.sock"}"#,
            ),
            (
                "222.json",
                r#"{"pid":222,"sessionId":"aaa","startedAt":2000,"messagingSocketPath":"/tmp/cc-socks/222.sock"}"#,
            ),
        ],
        "aaa",
        Some(PeerConnection {
            session_id: "aaa".to_string(),
            pid: 222,
            messaging_socket_path: Some("/tmp/cc-socks/222.sock".to_string()),
        })
    )]
    #[case::reads_an_entry_followed_by_stray_bytes(
        &[(
            "111.json",
            r#"{"pid":111,"sessionId":"aaa","messagingSocketPath":"/tmp/cc-socks/111.sock"}}"#,
        )],
        "aaa",
        Some(PeerConnection {
            session_id: "aaa".to_string(),
            pid: 111,
            messaging_socket_path: Some("/tmp/cc-socks/111.sock".to_string()),
        })
    )]
    fn load_peer_connection_in_cases(
        home: TempDir,
        #[case] files: &[(&str, &str)],
        #[case] session_id: &str,
        #[case] expected: Option<PeerConnection>,
    ) {
        write_files(home.path(), files);

        let connection = load_peer_connection_in(home.path(), session_id, |_| true);

        assert_eq!(connection, expected);
    }

    #[rstest]
    fn load_peer_connection_in_returns_none_when_sessions_dir_is_missing(home: TempDir) {
        let connection = load_peer_connection_in(home.path(), "aaa", |_| true);

        assert_eq!(connection, None);
    }

    #[rstest]
    #[case::finds_exact_tmux_location(
        &[
            (
                "111.json",
                r#"{"pid":111,"sessionId":"aaa","tmux":"example/repo:@1.%2","messagingSocketPath":"/tmp/cc-socks/111.sock"}"#,
            ),
            (
                "222.json",
                r#"{"pid":222,"sessionId":"bbb","tmux":"example/repo:@1.%3","messagingSocketPath":"/tmp/cc-socks/222.sock"}"#,
            ),
        ],
        "example/repo:@1.%2",
        Some(PeerConnection {
            session_id: "aaa".to_string(),
            pid: 111,
            messaging_socket_path: Some("/tmp/cc-socks/111.sock".to_string()),
        })
    )]
    #[case::none_when_tmux_location_is_unknown(
        &[(
            "111.json",
            r#"{"pid":111,"sessionId":"aaa","tmux":"example/repo:@1.%2"}"#,
        )],
        "example/repo:@1.%9",
        None
    )]
    #[case::does_not_partially_match_pane_id(
        &[(
            "111.json",
            r#"{"pid":111,"sessionId":"aaa","tmux":"example/repo:@1.%30"}"#,
        )],
        "example/repo:@1.%3",
        None
    )]
    #[case::prefers_newest_entry_when_tmux_location_is_reused(
        &[
            (
                "111.json",
                r#"{"pid":111,"sessionId":"aaa","tmux":"example/repo:@1.%2","startedAt":1000,"messagingSocketPath":"/tmp/cc-socks/111.sock"}"#,
            ),
            (
                "222.json",
                r#"{"pid":222,"sessionId":"bbb","tmux":"example/repo:@1.%2","startedAt":2000,"messagingSocketPath":"/tmp/cc-socks/222.sock"}"#,
            ),
        ],
        "example/repo:@1.%2",
        Some(PeerConnection {
            session_id: "bbb".to_string(),
            pid: 222,
            messaging_socket_path: Some("/tmp/cc-socks/222.sock".to_string()),
        })
    )]
    fn load_peer_connection_by_tmux_in_cases(
        home: TempDir,
        #[case] files: &[(&str, &str)],
        #[case] tmux: &str,
        #[case] expected: Option<PeerConnection>,
    ) {
        write_files(home.path(), files);

        let connection = load_peer_connection_by_tmux_in(home.path(), tmux, |_| true);

        assert_eq!(connection, expected);
    }

    #[rstest]
    #[case::connected(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa","bridgeSessionId":"session_example"}"#)],
        true
    )]
    #[case::disconnected(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa","bridgeSessionId":null}"#)],
        false
    )]
    #[case::never_connected(&[("111.json", r#"{"pid":111,"sessionId":"aaa"}"#)], false)]
    #[case::empty_bridge_session_id(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa","bridgeSessionId":""}"#)],
        false
    )]
    #[case::other_pid_connected(
        &[("222.json", r#"{"pid":222,"sessionId":"bbb","bridgeSessionId":"session_example"}"#)],
        false
    )]
    #[case::unrecognized_registry_shape(&[("111.json", r#"{"bridgeSessionId":"session_example"}"#)], true)]
    #[case::disconnected_entry_followed_by_stray_bytes(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa","bridgeSessionId":null}}"#)],
        false
    )]
    fn has_remote_control_in_cases(
        home: TempDir,
        #[case] files: &[(&str, &str)],
        #[case] expected: bool,
    ) {
        write_files(home.path(), files);

        assert_eq!(has_remote_control_in(home.path(), 111).unwrap(), expected);
    }

    #[rstest]
    #[case::matching_pid_and_remote_control(
        &[("111.json", r#"{"pid":111,"sessionId":"aaa","bridgeSessionId":"session_example"}"#)],
        Some("aaa"),
        true,
    )]
    #[case::different_pid_keeps_remote_control_state(
        &[("111.json", r#"{"pid":222,"sessionId":"bbb","bridgeSessionId":"session_example"}"#)],
        None,
        true,
    )]
    #[case::missing_registry(&[], None, false)]
    #[case::unrecognized_registry_shape(
        &[("111.json", r#"{"bridgeSessionId":"session_example"}"#)],
        None,
        true,
    )]
    fn process_session_info_reads_identity_and_remote_state_together(
        home: TempDir,
        #[case] files: &[(&str, &str)],
        #[case] expected_session_id: Option<&str>,
        #[case] expected_remote_control: bool,
    ) {
        write_files(home.path(), files);

        let info = process_session_info_for_pid_in(home.path(), 111);

        assert_eq!(
            (info.session_id, info.remote_control),
            (
                expected_session_id.map(str::to_string),
                Ok(expected_remote_control)
            ),
        );
    }

    #[rstest]
    fn process_session_info_reports_registry_read_failure(home: TempDir) {
        fs::create_dir_all(home.path().join(".claude/sessions/111.json")).unwrap();

        let info = process_session_info_for_pid_in(home.path(), 111);

        assert_eq!(
            (
                info.session_id,
                info.remote_control.map_err(|_| "registry read failed"),
            ),
            (None, Err("registry read failed")),
        );
    }

    #[rstest]
    fn has_remote_control_in_fails_on_unparseable_file(home: TempDir) {
        write_files(home.path(), &[("111.json", "not json")]);

        let error = has_remote_control_in(home.path(), 111).unwrap_err();

        assert_eq!(
            format!("{error:#}").replace(&home.path().display().to_string(), "<home>"),
            "failed to parse <home>/.claude/sessions/111.json: expected ident at line 1 column 2",
        );
    }
}
