//! Which session of the list carries each pull request's `readyToMergeSince`.

use std::collections::{HashMap, HashSet};

use super::super::session_enrichment::SessionPullRequestInfo;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::commands::agent::vibe::VibeState;
use crate::infra::github::PrNumberQuery;

pub(super) type PullRequestId = (String, String, u64);

/// GitHub ignores the case of owners and repositories.
pub(super) fn pull_request_id(owner: &str, repo: &str, number: u64) -> PullRequestId {
    (
        owner.to_ascii_lowercase(),
        repo.to_ascii_lowercase(),
        number,
    )
}

/// The session ID to list each pull request under. Only a session that recorded the pull request
/// and has not finished qualifies: the one working on its branch, else the oldest. Nothing is
/// listed when that session is in vibe mode, which merges by itself.
pub(super) fn ready_to_merge_sessions<'a>(
    sessions: &'a [Session],
    vibe_modes: &[VibeState],
    closed_session_ids: &HashSet<String>,
    pull_requests: &HashMap<String, Vec<SessionPullRequestInfo>>,
) -> HashMap<PullRequestId, &'a str> {
    let mut chosen = HashMap::new();
    for (session, vibe_mode) in sessions.iter().zip(vibe_modes) {
        if session.status == SessionStatus::Ended
            || closed_session_ids.contains(&session.session_id)
        {
            continue;
        }
        let branch_pull_requests = pull_requests
            .get(&session.session_id)
            .into_iter()
            .flatten()
            .filter(|info| info.from_cwd_branch)
            .map(|info| pull_request_id(&info.owner, &info.repo, info.progress.pull_request.number))
            .collect::<HashSet<_>>();
        for query in session
            .created_pr_urls
            .iter()
            .filter_map(|url| PrNumberQuery::from_github_url(url))
        {
            let id = pull_request_id(&query.owner, &query.repo, query.number);
            let rank = (
                !branch_pull_requests.contains(&id),
                session.created_at,
                session.session_id.as_str(),
            );
            let is_vibe = matches!(vibe_mode, VibeState::Enabled | VibeState::Inherited { .. });
            let best = chosen.entry(id).or_insert((rank, is_vibe));
            if rank < best.0 {
                *best = (rank, is_vibe);
            }
        }
    }
    chosen
        .into_iter()
        .filter(|(_, (_, is_vibe))| !is_vibe)
        .map(|(id, ((_, _, session_id), _))| (id, session_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use rstest::rstest;

    use super::*;
    use crate::infra::github::{PrCiState, PrInfo, PrProgressInfo, PrState};

    struct Candidate {
        id: &'static str,
        created_at: i64,
        records: &'static str,
        on_branch: bool,
        status: SessionStatus,
        closed: bool,
        vibe: VibeState,
    }

    const RECORDED: &str = "https://github.com/example-org/sample/pull/7";

    fn candidate(id: &'static str, created_at: i64) -> Candidate {
        Candidate {
            id,
            created_at,
            records: RECORDED,
            on_branch: false,
            status: SessionStatus::Stopped,
            closed: false,
            vibe: VibeState::Disabled,
        }
    }

    fn on_branch(candidate: Candidate) -> Candidate {
        Candidate {
            on_branch: true,
            ..candidate
        }
    }

    fn vibe(vibe: VibeState, candidate: Candidate) -> Candidate {
        Candidate { vibe, ..candidate }
    }

    #[rstest]
    #[case::oldest(vec![candidate("newer", 2), candidate("older", 1)], Some("older"))]
    #[case::branch_before_age(
        vec![candidate("older", 1), on_branch(candidate("newer", 2))],
        Some("newer")
    )]
    #[case::oldest_on_the_branch(
        vec![on_branch(candidate("newer", 2)), on_branch(candidate("older", 1))],
        Some("older")
    )]
    #[case::other_letter_case(
        vec![
            candidate("newer", 2),
            Candidate {
                records: "https://github.com/Example-Org/Sample/pull/7",
                ..candidate("older", 1)
            },
        ],
        Some("older")
    )]
    #[case::ended(
        vec![
            Candidate { status: SessionStatus::Ended, ..candidate("older", 1) },
            candidate("newer", 2),
        ],
        Some("newer")
    )]
    #[case::closed(
        vec![Candidate { closed: true, ..candidate("older", 1) }, candidate("newer", 2)],
        Some("newer")
    )]
    #[case::not_recorded(
        vec![Candidate { records: "", ..on_branch(candidate("older", 1)) }],
        None
    )]
    #[case::chosen_session_in_vibe(
        vec![vibe(VibeState::Enabled, candidate("older", 1)), candidate("newer", 2)],
        None
    )]
    #[case::chosen_session_inherits_vibe(
        vec![vibe(
            VibeState::Inherited { ancestor_session_id: "parent".to_string() },
            candidate("older", 1),
        )],
        None
    )]
    #[case::other_session_in_vibe(
        vec![candidate("older", 1), vibe(VibeState::Enabled, candidate("newer", 2))],
        Some("older")
    )]
    #[case::repository_disables_vibe(
        vec![vibe(VibeState::RepoDisabled, candidate("older", 1))],
        Some("older")
    )]
    fn chooses_one_session_for_a_pull_request(
        #[case] candidates: Vec<Candidate>,
        #[case] expected: Option<&str>,
    ) {
        let sessions = candidates
            .iter()
            .map(|candidate| {
                serde_json::from_value::<Session>(serde_json::json!({
                    "session_id": candidate.id,
                    "cwd": "/workspace/sample",
                    "transcript_path": null,
                    "tty": null,
                    "tmux_info": null,
                    "status": candidate.status,
                    "created_at": DateTime::from_timestamp(candidate.created_at, 0),
                    "updated_at": DateTime::from_timestamp(candidate.created_at, 0),
                    "last_message": null,
                    "created_pr_urls": [candidate.records],
                }))
                .expect("candidate session should deserialize")
            })
            .collect::<Vec<_>>();
        let vibe_modes = candidates
            .iter()
            .map(|candidate| candidate.vibe.clone())
            .collect::<Vec<_>>();
        let closed = candidates
            .iter()
            .filter(|candidate| candidate.closed)
            .map(|candidate| candidate.id.to_string())
            .collect();
        let pull_requests = candidates
            .iter()
            .filter(|candidate| candidate.on_branch)
            .map(|candidate| {
                let info = SessionPullRequestInfo {
                    owner: "example-org".to_string(),
                    repo: "sample".to_string(),
                    progress: PrProgressInfo {
                        pull_request: PrInfo {
                            number: 7,
                            title: "Sample change".to_string(),
                            state: PrState::Open,
                            url: RECORDED.to_string(),
                            merged_at: None,
                        },
                        ci_state: PrCiState::Successful,
                        head_sha: None,
                        mergeable: None,
                        closed_at: None,
                        ready_to_merge_since: None,
                    },
                    from_cwd_branch: true,
                };
                (candidate.id.to_string(), vec![info])
            })
            .collect();

        assert_eq!(
            ready_to_merge_sessions(&sessions, &vibe_modes, &closed, &pull_requests),
            expected
                .map(|id| (pull_request_id("example-org", "sample", 7), id))
                .into_iter()
                .collect(),
        );
    }
}
