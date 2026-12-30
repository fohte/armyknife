use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::commands::agent::store;
use crate::commands::agent::watch_web::paths::normalize_directory;
use crate::commands::agent::worktree_usage::{tmux_pane_liveness, worktree_user_ids_by_root};
use crate::infra::git::open_repo_at_if_present;
use crate::shared::worktree::{LinkedWorktree, list_linked_worktrees};

type BranchesFuture = Pin<Box<dyn Future<Output = anyhow::Result<Vec<Branch>>> + Send>>;
type BranchesLookup = Arc<dyn Fn(PathBuf) -> BranchesFuture + Send + Sync>;

pub(super) fn router() -> Router {
    router_with_lookup(Arc::new(|directory| {
        Box::pin(
            async move { tokio::task::spawn_blocking(move || load_branches(&directory)).await? },
        )
    }))
}

fn router_with_lookup(lookup: BranchesLookup) -> Router {
    Router::new()
        .route("/branches", get(branches))
        .with_state(BranchesState { lookup })
}

#[derive(Clone)]
struct BranchesState {
    lookup: BranchesLookup,
}

#[derive(Deserialize)]
struct BranchesQuery {
    directory: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Branch {
    name: String,
    last_committed_at: DateTime<Utc>,
    has_worktree: bool,
    session_ids: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BranchesResponse {
    branches: Vec<Branch>,
}

async fn branches(
    State(state): State<BranchesState>,
    Query(query): Query<BranchesQuery>,
) -> Result<Json<BranchesResponse>, StatusCode> {
    let directory =
        normalize_directory(&query.directory, crate::shared::dirs::home_dir().as_deref()).map_err(
            |error| {
                tracing::warn!(directory = %query.directory, %error, "invalid branches directory");
                StatusCode::BAD_REQUEST
            },
        )?;

    let directory_label = directory.display().to_string();
    (state.lookup)(directory)
        .await
        .map(|branches| Json(BranchesResponse { branches }))
        .map_err(|error| {
            tracing::warn!(
                directory = %directory_label,
                error = %format!("{error:#}"),
                "failed to load branches"
            );
            StatusCode::BAD_GATEWAY
        })
}

fn load_branches(directory: &Path) -> anyhow::Result<Vec<Branch>> {
    let Some(repo) = open_repo_at_if_present(directory)? else {
        return Ok(Vec::new());
    };
    let repo = repo.main_repo()?;
    let refs = crate::infra::git::cmd::run_git(
        repo.workdir(),
        [
            "for-each-ref",
            "--format=%(refname)%00%(committerdate:iso-strict)",
            "refs/heads",
            "refs/remotes/origin",
        ],
    )?;
    let checked_out_branch = repo.current_branch()?;
    let linked_worktrees = list_linked_worktrees(&repo)?;
    let sessions = store::list_sessions()?;
    let worktree_roots = linked_worktrees
        .iter()
        .map(|worktree| worktree.path.clone())
        .collect::<Vec<_>>();
    let worktree_sessions =
        worktree_user_ids_by_root(&sessions, &worktree_roots, tmux_pane_liveness());

    Ok(finalize_branches(
        parse_branch_refs(&refs)?,
        &checked_out_branch,
        &worktree_users_by_branch(&linked_worktrees, &worktree_sessions),
    ))
}

fn worktree_users_by_branch(
    linked_worktrees: &[LinkedWorktree],
    users_by_root: &std::collections::HashMap<PathBuf, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
    linked_worktrees
        .iter()
        .map(|worktree| {
            (
                worktree.branch.clone(),
                users_by_root
                    .get(&worktree.path)
                    .cloned()
                    .unwrap_or_default(),
            )
        })
        .collect()
}

fn finalize_branches(
    mut branches: BTreeMap<String, Branch>,
    checked_out_branch: &str,
    worktree_users: &BTreeMap<String, Vec<String>>,
) -> Vec<Branch> {
    branches.remove(checked_out_branch);
    for (branch_name, branch) in &mut branches {
        if let Some(session_ids) = worktree_users.get(branch_name) {
            branch.has_worktree = true;
            branch.session_ids.clone_from(session_ids);
        }
    }
    let mut branches = branches.into_values().collect::<Vec<_>>();
    branches.sort_by(|left, right| {
        right
            .last_committed_at
            .cmp(&left.last_committed_at)
            .then_with(|| left.name.cmp(&right.name))
    });
    branches
}

fn parse_branch_refs(refs: &str) -> anyhow::Result<BTreeMap<String, Branch>> {
    let mut branches = BTreeMap::<String, Branch>::new();
    for line in refs.lines() {
        let (reference, committed_at) = line
            .split_once('\0')
            .ok_or_else(|| anyhow::anyhow!("git returned an invalid branch reference"))?;
        let name = if let Some(name) = reference.strip_prefix("refs/heads/") {
            name
        } else if let Some(name) = reference.strip_prefix("refs/remotes/origin/") {
            if name == "HEAD" {
                continue;
            }
            name
        } else {
            continue;
        };
        let last_committed_at = DateTime::parse_from_rfc3339(committed_at)?.with_timezone(&Utc);
        branches
            .entry(name.to_owned())
            .and_modify(|branch| {
                branch.last_committed_at = branch.last_committed_at.max(last_committed_at);
            })
            .or_insert_with(|| Branch {
                name: name.to_owned(),
                last_committed_at,
                has_worktree: false,
                session_ids: Vec::new(),
            });
    }
    Ok(branches)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use crate::shared::worktree::LinkedWorktree;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use indoc::indoc;
    use rstest::rstest;
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use super::*;

    #[derive(Default)]
    struct RecordedLookup {
        directories: Mutex<Vec<PathBuf>>,
    }

    fn router_for_result(
        result: anyhow::Result<Vec<Branch>>,
        recorded: Arc<RecordedLookup>,
    ) -> Router {
        router_with_lookup(Arc::new(move |directory| {
            let recorded = Arc::clone(&recorded);
            let result = match &result {
                Ok(branches) => Ok(branches.clone()),
                Err(error) => Err(anyhow::anyhow!(error.to_string())),
            };
            Box::pin(async move {
                recorded.directories.lock().unwrap().push(directory);
                result
            })
        }))
    }

    async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
        let response = router
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[test]
    fn merges_local_and_origin_refs_by_name_using_newest_timestamp() {
        let branches = parse_branch_refs(indoc! {"
                refs/heads/topic-a\u{0}2026-01-02T03:04:05+00:00
                refs/remotes/origin/topic-a\u{0}2026-01-03T03:04:05+00:00
                refs/remotes/origin/topic-b\u{0}2026-01-01T03:04:05+00:00
                refs/remotes/origin/HEAD\u{0}2026-01-04T03:04:05+00:00
            "})
        .unwrap();

        assert_eq!(
            branches,
            BTreeMap::from([
                (
                    "topic-a".to_owned(),
                    Branch {
                        name: "topic-a".to_owned(),
                        last_committed_at: "2026-01-03T03:04:05Z".parse().unwrap(),
                        has_worktree: false,
                        session_ids: Vec::new(),
                    },
                ),
                (
                    "topic-b".to_owned(),
                    Branch {
                        name: "topic-b".to_owned(),
                        last_committed_at: "2026-01-01T03:04:05Z".parse().unwrap(),
                        has_worktree: false,
                        session_ids: Vec::new(),
                    },
                ),
            ]),
        );
    }

    #[test]
    fn removes_main_branch_orders_newest_first_and_attaches_worktree_sessions() {
        let branches = BTreeMap::from([
            (
                "checked-out".to_owned(),
                Branch {
                    name: "checked-out".to_owned(),
                    last_committed_at: "2026-01-04T03:04:05Z".parse().unwrap(),
                    has_worktree: false,
                    session_ids: Vec::new(),
                },
            ),
            (
                "topic-a".to_owned(),
                Branch {
                    name: "topic-a".to_owned(),
                    last_committed_at: "2026-01-02T03:04:05Z".parse().unwrap(),
                    has_worktree: false,
                    session_ids: Vec::new(),
                },
            ),
            (
                "topic-b".to_owned(),
                Branch {
                    name: "topic-b".to_owned(),
                    last_committed_at: "2026-01-03T03:04:05Z".parse().unwrap(),
                    has_worktree: false,
                    session_ids: Vec::new(),
                },
            ),
            (
                "topic-c".to_owned(),
                Branch {
                    name: "topic-c".to_owned(),
                    last_committed_at: "2026-01-01T03:04:05Z".parse().unwrap(),
                    has_worktree: false,
                    session_ids: Vec::new(),
                },
            ),
        ]);

        assert_eq!(
            finalize_branches(
                branches,
                "checked-out",
                &BTreeMap::from([
                    ("topic-a".to_owned(), vec!["session-a".to_owned()]),
                    ("topic-c".to_owned(), Vec::new()),
                ]),
            ),
            vec![
                Branch {
                    name: "topic-b".to_owned(),
                    last_committed_at: "2026-01-03T03:04:05Z".parse().unwrap(),
                    has_worktree: false,
                    session_ids: Vec::new(),
                },
                Branch {
                    name: "topic-a".to_owned(),
                    last_committed_at: "2026-01-02T03:04:05Z".parse().unwrap(),
                    has_worktree: true,
                    session_ids: vec!["session-a".to_owned()],
                },
                Branch {
                    name: "topic-c".to_owned(),
                    last_committed_at: "2026-01-01T03:04:05Z".parse().unwrap(),
                    has_worktree: true,
                    session_ids: Vec::new(),
                },
            ],
        );
    }

    #[test]
    fn matches_sessions_to_branches_using_the_worktree_path_key() {
        let root = PathBuf::from("/fixture/worktree/alias");
        let linked_worktrees = vec![LinkedWorktree {
            name: "alias".to_owned(),
            path: root.clone(),
            branch: "topic-a".to_owned(),
            commit: "deadbee".to_owned(),
        }];

        assert_eq!(
            worktree_users_by_branch(
                &linked_worktrees,
                &std::collections::HashMap::from([(
                    root,
                    vec!["session-a".to_owned(), "session-b".to_owned()],
                )]),
            ),
            BTreeMap::from([(
                "topic-a".to_owned(),
                vec!["session-a".to_owned(), "session-b".to_owned()],
            )]),
        );
    }

    #[tokio::test]
    async fn returns_branches_for_the_normalized_directory() {
        let directory = TempDir::new().unwrap();
        let recorded = Arc::new(RecordedLookup::default());
        let router = router_for_result(
            Ok(vec![Branch {
                name: "topic-a".to_owned(),
                last_committed_at: "2026-01-02T03:04:05Z".parse().unwrap(),
                has_worktree: false,
                session_ids: vec!["session-a".to_owned()],
            }]),
            recorded.clone(),
        );

        let uri = format!("/branches?directory={}", directory.path().display());
        let (status, body) = get(&router, &uri).await;

        assert_eq!(
            (status, body, recorded.directories.lock().unwrap().clone()),
            (
                StatusCode::OK,
                json!({
                    "branches": [{
                        "name": "topic-a",
                        "lastCommittedAt": "2026-01-02T03:04:05Z",
                        "hasWorktree": false,
                        "sessionIds": ["session-a"],
                    }],
                }),
                vec![directory.path().canonicalize().unwrap()],
            ),
        );
    }

    #[rstest]
    #[case::missing_directory("/branches?directory=/path-that-does-not-exist")]
    #[case::directory_is_file("/branches?directory=/dev/null")]
    #[tokio::test]
    async fn rejects_invalid_directories_without_loading_branches(#[case] uri: &str) {
        let recorded = Arc::new(RecordedLookup::default());
        let router = router_for_result(Ok(Vec::new()), recorded.clone());

        let (status, body) = get(&router, uri).await;

        assert_eq!(
            (status, body, recorded.directories.lock().unwrap().clone()),
            (StatusCode::BAD_REQUEST, Value::Null, Vec::new()),
        );
    }

    #[tokio::test]
    async fn returns_bad_gateway_when_loading_branches_fails() {
        let directory = TempDir::new().unwrap();
        let recorded = Arc::new(RecordedLookup::default());
        let router = router_for_result(Err(anyhow::anyhow!("git failed")), recorded);

        let uri = format!("/branches?directory={}", directory.path().display());
        let (status, body) = get(&router, &uri).await;

        assert_eq!((status, body), (StatusCode::BAD_GATEWAY, Value::Null));
    }
}
