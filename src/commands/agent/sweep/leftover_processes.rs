//! Saves, for each `Paused` session, the processes it started that still run,
//! such as a server that detached from it. They are never signaled, as the user
//! may be running them on purpose.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use anyhow::Result;

use super::super::crit::daemon_registry::live_crit_pids_for_ports;
use super::super::store;
use super::super::types::{Session, SessionStatus};
use super::crit_cleanup;
use crate::infra::process::{SessionProcess, is_process_alive, running_session_processes};

type Found = HashMap<String, Vec<SessionProcess>>;

/// Updates the saved processes of `session_ids`, or of every session that can
/// have some, and returns those found. A session that is not `Paused` has none.
pub(super) fn record(
    sessions_dir: &Path,
    crit_sessions_dir: &Path,
    session_ids: Option<&[String]>,
    dry_run: bool,
) -> Result<Found> {
    record_with(
        sessions_dir,
        crit_sessions_dir,
        session_ids,
        dry_run,
        |owner_of, serving| running_session_processes(owner_of, serving),
    )
}

fn record_with(
    sessions_dir: &Path,
    crit_sessions_dir: &Path,
    session_ids: Option<&[String]>,
    dry_run: bool,
    find: impl FnOnce(
        &mut dyn FnMut(Vec<String>) -> Result<Option<String>>,
        &HashMap<String, HashSet<u32>>,
    ) -> Result<Found>,
) -> Result<Found> {
    let statuses = store::all_session_statuses_from(sessions_dir)?;
    let saved = store::watch_web_leftover_processes_from(sessions_dir)?;
    let is_paused = |id: &str| statuses.get(id) == Some(&Some(SessionStatus::Paused));
    let targets: BTreeSet<&String> = match session_ids {
        Some(ids) => ids.iter().collect(),
        None => statuses
            .keys()
            .filter(|id| is_paused(id))
            .chain(saved.keys())
            .collect(),
    };
    let paused: HashSet<&str> = targets
        .iter()
        .map(|id| id.as_str())
        .filter(|id| is_paused(id))
        .collect();

    let mut found = Found::new();
    if !paused.is_empty() {
        // The daemons that keep a pending review open are meant to run.
        let mut serving = HashMap::new();
        for &id in &paused {
            let Some(session) = store::load_session_from(sessions_dir, id)? else {
                continue;
            };
            let pids = serving_crit_pids(crit_sessions_dir, &session)?;
            if !pids.is_empty() {
                serving.insert(id.to_string(), pids);
            }
        }
        let mut current_ids = HashMap::new();
        let mut owner_of = |ids: Vec<String>| {
            // The first known session owns the process, paused or not.
            let owner = first_known_session(sessions_dir, &statuses, &mut current_ids, ids)?;
            Ok(owner.filter(|owner| paused.contains(owner.as_str())))
        };
        found = find(&mut owner_of, &serving)?;
    }

    for id in targets {
        let processes = found.get(id).map(Vec::as_slice).unwrap_or_default();
        if dry_run {
            for process in processes {
                tracing::info!(
                    event = "agent.sweep.dry_run_leftover_process",
                    session = %id,
                    pid = process.pid,
                );
                eprintln!(
                    "[armyknife] agent sweep: leftover process: session={id} pid={} started_at={} command={}",
                    process.pid,
                    process.started_at.to_rfc3339(),
                    process.command,
                );
            }
        } else if saved.get(id).map(Vec::as_slice).unwrap_or_default() != processes {
            store::set_watch_web_leftover_processes(sessions_dir, id, processes)?;
        }
    }
    Ok(found)
}

/// Returns the first session in the store that `ids` name, following rewinds.
pub(super) fn first_known_session(
    sessions_dir: &Path,
    statuses: &HashMap<String, Option<SessionStatus>>,
    current_ids: &mut HashMap<String, String>,
    ids: Vec<String>,
) -> Result<Option<String>> {
    for id in ids {
        if store::validate_session_id(&id).is_err() {
            continue;
        }
        if !current_ids.contains_key(&id) {
            let current = store::resolve_current_session_id_from(sessions_dir, &id)?;
            current_ids.insert(id.clone(), current);
        }
        let current = &current_ids[&id];
        if statuses.contains_key(current) {
            return Ok(Some(current.clone()));
        }
    }
    Ok(None)
}

/// Returns the Crit daemons serving the session's links.
pub(super) fn serving_crit_pids(
    crit_sessions_dir: &Path,
    session: &Session,
) -> Result<HashSet<u32>> {
    let ports = crit_cleanup::local_link_ports(session);
    if ports.is_empty() {
        return Ok(HashSet::new());
    }
    let pids = live_crit_pids_for_ports(crit_sessions_dir, &ports, is_process_alive)?;
    Ok(pids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use chrono::DateTime;
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::test_support::deferred_stop_delegate;

    fn process(pid: u32) -> SessionProcess {
        SessionProcess {
            pid,
            started_at: DateTime::UNIX_EPOCH,
            command: "node server.js".to_string(),
        }
    }

    fn session(session_id: &str, status: SessionStatus) -> Session {
        Session {
            session_id: session_id.to_string(),
            status,
            ..deferred_stop_delegate()
        }
    }

    fn save(sessions_dir: &Path, session_id: &str, status: SessionStatus) {
        store::save_session_to(sessions_dir, &session(session_id, status)).expect("save session");
    }

    fn saved(sessions_dir: &Path) -> Found {
        store::watch_web_leftover_processes_from(sessions_dir).expect("saved processes")
    }

    /// Records as if one process carried each of `environments`, its PID being
    /// its position.
    fn record_processes(
        sessions_dir: &Path,
        environments: &[&[&str]],
        session_ids: Option<&[String]>,
        dry_run: bool,
    ) -> Found {
        record_with(
            sessions_dir,
            &sessions_dir.join("crit"),
            session_ids,
            dry_run,
            |owner_of, _| {
                let mut found = Found::new();
                for (pid, ids) in (0..).zip(environments) {
                    let ids = ids.iter().map(|id| id.to_string()).collect();
                    if let Some(owner) = owner_of(ids)? {
                        found.entry(owner).or_default().push(process(pid));
                    }
                }
                Ok(found)
            },
        )
        .expect("record")
    }

    #[rstest]
    #[case::paused_session(&["paused"], Some("paused"))]
    #[case::most_specific_id_wins(&["paused", "running"], Some("paused"))]
    #[case::running_session_keeps_its_process(&["running", "paused"], None)]
    #[case::unknown_id_falls_through(&["unknown", "paused"], Some("paused"))]
    #[case::invalid_id_falls_through(&["../invalid", "paused"], Some("paused"))]
    #[case::rewound_id_names_the_session_that_replaced_it(&["rewound"], Some("paused"))]
    fn saves_each_process_under_the_session_that_started_it(
        #[case] ids: &[&str],
        #[case] owner: Option<&str>,
    ) {
        let dir = TempDir::new().expect("temp dir");
        store::save_rewind_sessions(
            dir.path(),
            &session("rewound", SessionStatus::Ended),
            &session("paused", SessionStatus::Paused),
        )
        .expect("rewind session");
        save(dir.path(), "running", SessionStatus::Running);

        record_processes(dir.path(), &[ids], None, false);

        assert_eq!(
            saved(dir.path()),
            owner
                .map(|owner| (owner.to_string(), vec![process(0)]))
                .into_iter()
                .collect(),
        );
    }

    #[rstest]
    fn tells_the_finder_which_crit_daemons_serve_each_session() {
        let dir = TempDir::new().expect("temp dir");
        let crit_dir = dir.path().join("crit");
        fs::create_dir_all(&crit_dir).expect("create crit dir");
        // This process stands in for a live daemon.
        let pid = std::process::id();
        fs::write(
            crit_dir.join("fixture.json"),
            json!({ "pid": pid, "port": 41001 }).to_string(),
        )
        .expect("write daemon registration");
        store::save_session_to(
            dir.path(),
            &Session {
                crit_urls: vec!["http://127.0.0.1:41001/review".to_string()],
                ..session("paused", SessionStatus::Paused)
            },
        )
        .expect("save session");
        let mut serving = HashMap::new();

        record_with(dir.path(), &crit_dir, None, false, |_, daemons| {
            serving = daemons.clone();
            Ok(Found::new())
        })
        .expect("record");

        assert_eq!(
            serving,
            HashMap::from([("paused".to_string(), HashSet::from([pid]))]),
        );
    }

    #[rstest]
    fn dry_run_saves_nothing() {
        let dir = TempDir::new().expect("temp dir");
        save(dir.path(), "paused", SessionStatus::Paused);

        let found = record_processes(dir.path(), &[&["paused"]], None, true);

        assert_eq!(
            (found, saved(dir.path())),
            (
                HashMap::from([("paused".to_string(), vec![process(0)])]),
                HashMap::new(),
            ),
        );
    }

    #[rstest]
    #[case::process_exited(SessionStatus::Paused)]
    #[case::session_resumed(SessionStatus::Running)]
    fn clears_the_list(#[case] status: SessionStatus) {
        let dir = TempDir::new().expect("temp dir");
        save(dir.path(), "paused", SessionStatus::Paused);
        record_processes(dir.path(), &[&["paused"]], None, false);
        save(dir.path(), "paused", status);

        record_processes(dir.path(), &[], Some(&["paused".to_string()]), false);

        assert_eq!(saved(dir.path()), HashMap::new());
    }

    #[rstest]
    fn revision_changes_only_with_the_list() {
        let dir = TempDir::new().expect("temp dir");
        save(dir.path(), "paused", SessionStatus::Paused);
        let revision = || store::session_store_revision_from(dir.path()).expect("revision");
        let before = revision();

        record_processes(dir.path(), &[&["paused"]], None, false);
        let changed = revision();
        record_processes(dir.path(), &[&["paused"]], None, false);

        assert_eq!((changed - before, revision() - changed), (1, 0));
    }
}
