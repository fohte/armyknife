use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::SessionTaskMetadata;
use crate::commands::agent::types::Session;
use crate::infra::git::{github_owner_and_repo, open_repo_at};

static REPO_NAME_CACHE: OnceLock<RepoNameCache> = OnceLock::new();
const MAX_CACHED_REPOS: usize = 512;
const REPO_NAME_RECHECK_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct RepoNameCache {
    entries: Mutex<HashMap<PathBuf, CachedRepoName>>,
}

struct CachedRepoName {
    checked_at: Instant,
    signature: RepoIdentitySignature,
    name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RepoIdentitySignature {
    git_dir: Option<PathBuf>,
    git_file_contents: Option<String>,
    git_markers: Vec<PathBuf>,
    files: Vec<PathFingerprint>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PathFingerprint {
    path: PathBuf,
    state: Option<FileFingerprint>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct FileFingerprint {
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed_at_seconds: i64,
    #[cfg(unix)]
    changed_at_nanoseconds: i64,
}

impl RepoNameCache {
    fn resolve(&self, cwd: &Path, resolve_repo: impl FnOnce() -> String) -> String {
        self.resolve_at(cwd, Instant::now(), resolve_repo)
    }

    fn resolve_at(
        &self,
        cwd: &Path,
        now: Instant,
        resolve_repo: impl FnOnce() -> String,
    ) -> String {
        {
            let entries = self.lock_entries();
            if let Some(entry) = entries.get(cwd)
                && cache_entry_is_fresh(entry, now)
            {
                return entry.name.clone();
            }
        }

        let Some(signature) = repo_identity_signature(cwd) else {
            return resolve_repo();
        };

        {
            let mut entries = self.lock_entries();
            if let Some(entry) = entries.get_mut(cwd) {
                if cache_entry_is_fresh(entry, now) {
                    return entry.name.clone();
                }
                if entry.signature == signature {
                    entry.checked_at = now;
                    return entry.name.clone();
                }
            }
        }

        let name = resolve_repo();
        let mut entries = self.lock_entries();
        if let Some(entry) = entries.get(cwd) {
            if cache_entry_is_fresh(entry, now) || entry.signature == signature {
                return entry.name.clone();
            }
        }
        if entries.len() >= MAX_CACHED_REPOS
            && !entries.contains_key(cwd)
            && let Some(path) = entries.keys().next().cloned()
        {
            entries.remove(&path);
        }
        entries.insert(
            cwd.to_path_buf(),
            CachedRepoName {
                checked_at: now,
                signature,
                name: name.clone(),
            },
        );
        name
    }

    fn lock_entries(&self) -> MutexGuard<'_, HashMap<PathBuf, CachedRepoName>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn cache_entry_is_fresh(entry: &CachedRepoName, now: Instant) -> bool {
    now < entry.checked_at || now.duration_since(entry.checked_at) < REPO_NAME_RECHECK_INTERVAL
}

fn repo_identity_signature(cwd: &Path) -> Option<RepoIdentitySignature> {
    let mut git_markers = Vec::new();
    for ancestor in cwd.ancestors() {
        let git_marker = ancestor.join(".git");
        match fs::symlink_metadata(&git_marker) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                git_markers.push(git_marker.clone());
                continue;
            }
            Err(_) => return None,
        }

        let metadata = fs::metadata(&git_marker).ok()?;
        let (git_dir, git_file_contents) = if metadata.is_dir() {
            (git_marker, None)
        } else {
            let contents = fs::read_to_string(&git_marker).ok()?;
            let target = contents.trim().strip_prefix("gitdir:")?.trim();
            let target = PathBuf::from(target);
            let git_dir = if target.is_absolute() {
                target
            } else {
                ancestor.join(target)
            };
            (git_dir, Some(contents))
        };
        let common_dir_path = git_dir.join("commondir");
        let common_dir = match fs::read_to_string(&common_dir_path) {
            Ok(path) => {
                let path = PathBuf::from(path.trim());
                if path.is_absolute() {
                    path
                } else {
                    git_dir.join(path)
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => git_dir.clone(),
            Err(_) => return None,
        };

        let mut files = Vec::new();
        for path in [common_dir.join("config"), git_dir.join("config.worktree")] {
            files.push(path_fingerprint(&path)?);
        }
        return Some(RepoIdentitySignature {
            git_dir: Some(git_dir),
            git_file_contents,
            git_markers: Vec::new(),
            files,
        });
    }

    Some(RepoIdentitySignature {
        git_dir: None,
        git_file_contents: None,
        git_markers,
        files: Vec::new(),
    })
}

fn path_fingerprint(path: &Path) -> Option<PathFingerprint> {
    let state = match fs::metadata(path) {
        Ok(metadata) => Some(FileFingerprint {
            modified: metadata.modified().ok()?,
            len: metadata.len(),
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
            #[cfg(unix)]
            changed_at_seconds: metadata.ctime(),
            #[cfg(unix)]
            changed_at_nanoseconds: metadata.ctime_nsec(),
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    Some(PathFingerprint {
        path: path.to_path_buf(),
        state,
    })
}

pub(super) fn repo_name_cache() -> &'static RepoNameCache {
    REPO_NAME_CACHE.get_or_init(RepoNameCache::default)
}

pub(super) fn resolve_repos_for_sessions<S, A>(
    sessions: &[S],
    all_sessions: &[A],
    repo_cache: &RepoNameCache,
    mut resolve_repo: impl FnMut(&std::path::Path) -> String,
) -> HashMap<String, String>
where
    S: Borrow<Session>,
    A: Borrow<Session>,
{
    let relevant_ids = sessions
        .iter()
        .flat_map(|session| {
            let session = <S as Borrow<Session>>::borrow(session);
            std::iter::once(session.session_id.clone())
                .chain(session.ancestor_session_ids.iter().cloned())
        })
        .collect::<HashSet<_>>();
    let mut repo_by_cwd = HashMap::<std::path::PathBuf, String>::new();

    all_sessions
        .iter()
        .filter(|session| {
            relevant_ids.contains(&<A as Borrow<Session>>::borrow(*session).session_id)
        })
        .map(|session| {
            let session = <A as Borrow<Session>>::borrow(session);
            let repo = repo_by_cwd
                .entry(session.cwd.clone())
                .or_insert_with(|| repo_cache.resolve(&session.cwd, || resolve_repo(&session.cwd)))
                .clone();
            (session.session_id.clone(), repo)
        })
        .collect()
}

pub(super) fn resolve_repo(cwd: &std::path::Path) -> String {
    if let Ok(repo) = open_repo_at(cwd)
        && let Ok((owner, repo)) = github_owner_and_repo(&repo)
    {
        return format!("{owner}/{repo}");
    }

    cwd.file_name()
        .and_then(|name| name.to_str())
        .map(String::from)
        .unwrap_or_else(|| cwd.display().to_string())
}

pub(super) fn resolve_project(
    parent_project: Option<&str>,
    task_project: Option<&str>,
    repo: &str,
) -> String {
    parent_project
        .filter(|project| !project.trim().is_empty())
        .or_else(|| task_project.filter(|project| !project.trim().is_empty()))
        .or_else(|| (!repo.trim().is_empty()).then_some(repo))
        .unwrap_or("Unsorted")
        .to_string()
}

pub(super) fn resolve_parent_project<'a>(
    ancestor_session_ids: &[String],
    task_metadata: &'a SessionTaskMetadata,
    repo_by_id: &'a HashMap<String, String>,
) -> Option<&'a str> {
    ancestor_session_ids.iter().find_map(|ancestor_id| {
        task_metadata
            .links
            .get(ancestor_id)
            .and_then(|tasks| tasks.first())
            .and_then(|task| task_metadata.task_projects.get(&task.task_id))
            .map(String::as_str)
            .filter(|project| !project.trim().is_empty())
            .or_else(|| {
                repo_by_id
                    .get(ancestor_id)
                    .map(String::as_str)
                    .filter(|repo| !repo.trim().is_empty())
            })
    })
}

#[cfg(test)]
mod tests {
    use super::{RepoNameCache, SessionTaskMetadata, resolve_parent_project, resolve_project};
    use crate::commands::agent::tq_session_tasks::SessionTask;
    use rstest::rstest;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    #[rstest::fixture]
    fn git_repo() -> (TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let cwd = directory.path().join("repository");
        let git_dir = cwd.join(".git");
        fs::create_dir_all(&git_dir).expect("git directory should be created");
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD should be created");
        fs::write(
            git_dir.join("config"),
            indoc::indoc! {"
                [remote \"origin\"]
                url = sample
            "},
        )
        .expect("repository config should be created");
        (directory, cwd)
    }

    #[rstest::fixture]
    fn worktree_repo() -> (TempDir, PathBuf, PathBuf, PathBuf) {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let cwd = directory.path().join("worktree");
        let common_dir = directory.path().join("common");
        let git_dir = common_dir.join("worktrees").join("working");
        fs::create_dir_all(&cwd).expect("worktree should be created");
        fs::create_dir_all(&git_dir).expect("worktree git directory should be created");
        fs::write(cwd.join(".git"), "gitdir: ../common/worktrees/working\n")
            .expect("worktree git pointer should be created");
        fs::write(git_dir.join("commondir"), "../..\n")
            .expect("common directory pointer should be created");
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").expect("HEAD should be created");
        fs::write(
            common_dir.join("config"),
            indoc::indoc! {"
                [remote \"origin\"]
                url = sample
            "},
        )
        .expect("repository config should be created");
        (directory, cwd, git_dir, common_dir)
    }

    #[rstest::fixture]
    fn non_repo() -> (TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let cwd = directory.path().join("workspace");
        fs::create_dir_all(&cwd).expect("workspace should be created");
        (directory, cwd)
    }

    fn task_metadata(links: &[(&str, &str)], projects: &[(&str, &str)]) -> SessionTaskMetadata {
        SessionTaskMetadata {
            links: links
                .iter()
                .map(|(session_id, task_id)| {
                    (
                        (*session_id).to_string(),
                        vec![SessionTask {
                            task_id: (*task_id).to_string(),
                            task_number: 1,
                            task_title: "Sample task".to_string(),
                            parent_task_id: None,
                            is_closed: false,
                        }],
                    )
                })
                .collect(),
            task_projects: projects
                .iter()
                .map(|(task_id, project)| (task_id.to_string(), project.to_string()))
                .collect(),
            ..SessionTaskMetadata::default()
        }
    }

    #[rstest]
    #[case::unchanged(false, "sample-org/sample-repo", 1)]
    #[case::changed(true, "sample-org/second-repo", 2)]
    fn cached_repo_names_follow_identity_signature(
        git_repo: (TempDir, PathBuf),
        #[case] change_identity: bool,
        #[case] expected_name: &str,
        #[case] expected_resolve_count: usize,
    ) {
        let cache = RepoNameCache::default();
        let (_directory, cwd) = git_repo;
        let start = Instant::now();
        let mut resolve_count = 0;

        let first = cache.resolve_at(&cwd, start, || {
            resolve_count += 1;
            "sample-org/sample-repo".to_string()
        });
        if change_identity {
            fs::write(
                cwd.join(".git/config"),
                indoc::indoc! {"
                    [remote \"origin\"]
                    url = second-longer
                "},
            )
            .expect("repository identity should change");
        }
        let within_interval = cache.resolve_at(&cwd, start + Duration::from_secs(29), || {
            resolve_count += 1;
            "sample-org/second-repo".to_string()
        });
        let after_interval = cache.resolve_at(&cwd, start + Duration::from_secs(30), || {
            resolve_count += 1;
            "sample-org/second-repo".to_string()
        });

        assert_eq!(
            (first, within_interval, after_interval, resolve_count),
            (
                "sample-org/sample-repo".to_string(),
                "sample-org/sample-repo".to_string(),
                expected_name.to_string(),
                expected_resolve_count,
            ),
        );
    }

    #[rstest]
    fn cached_worktree_repo_names_track_identity_but_ignore_git_state_files(
        worktree_repo: (TempDir, PathBuf, PathBuf, PathBuf),
    ) {
        let cache = RepoNameCache::default();
        let (_directory, cwd, git_dir, common_dir) = worktree_repo;
        let start = Instant::now();
        let mut resolve_count = 0;

        let first = cache.resolve_at(&cwd, start, || {
            resolve_count += 1;
            "sample-org/sample-repo".to_string()
        });
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/other\n")
            .expect("worktree HEAD should change");
        fs::write(git_dir.join("FETCH_HEAD"), "sample fetch state\n")
            .expect("fetch state should be created");
        let second = cache.resolve_at(&cwd, start + Duration::from_secs(1), || {
            resolve_count += 1;
            "sample-org/second-repo".to_string()
        });
        fs::write(
            common_dir.join("config"),
            indoc::indoc! {"
                [remote \"origin\"]
                url = second-longer
            "},
        )
        .expect("common repository config should change");
        let third = cache.resolve_at(&cwd, start + Duration::from_secs(10), || {
            resolve_count += 1;
            "sample-org/second-repo".to_string()
        });
        let fourth = cache.resolve_at(&cwd, start + Duration::from_secs(30), || {
            resolve_count += 1;
            "sample-org/second-repo".to_string()
        });
        fs::write(
            git_dir.join("config.worktree"),
            "worktree value = initial\n",
        )
        .expect("worktree config should be created");
        let fifth = cache.resolve_at(&cwd, start + Duration::from_secs(59), || {
            resolve_count += 1;
            "sample-org/updated-repo".to_string()
        });
        let sixth = cache.resolve_at(&cwd, start + Duration::from_secs(60), || {
            resolve_count += 1;
            "sample-org/updated-repo".to_string()
        });

        assert_eq!(
            (first, second, third, fourth, fifth, sixth, resolve_count),
            (
                "sample-org/sample-repo".to_string(),
                "sample-org/sample-repo".to_string(),
                "sample-org/sample-repo".to_string(),
                "sample-org/second-repo".to_string(),
                "sample-org/second-repo".to_string(),
                "sample-org/updated-repo".to_string(),
                3,
            ),
        );
    }

    #[rstest]
    fn cached_non_repo_names_reuse_absent_git_markers_and_invalidate_when_one_appears(
        non_repo: (TempDir, PathBuf),
    ) {
        let cache = RepoNameCache::default();
        let (_directory, cwd) = non_repo;
        let start = Instant::now();
        let mut resolve_count = 0;

        let first = cache.resolve_at(&cwd, start, || {
            resolve_count += 1;
            "workspace".to_string()
        });
        fs::write(cwd.join("unrelated.txt"), "unrelated change\n")
            .expect("unrelated file should be created");
        let unchanged = cache.resolve_at(&cwd, start + Duration::from_secs(29), || {
            resolve_count += 1;
            "changed-workspace".to_string()
        });
        fs::create_dir_all(cwd.join(".git")).expect("repository marker should be created");
        fs::write(
            cwd.join(".git/config"),
            indoc::indoc! {"
                [remote \"origin\"]
                url = sample
            "},
        )
        .expect("repository config should be created");
        let repo = cache.resolve_at(&cwd, start + Duration::from_secs(30), || {
            resolve_count += 1;
            "sample-org/sample-repo".to_string()
        });

        assert_eq!(
            (first, unchanged, repo, resolve_count),
            (
                "workspace".to_string(),
                "workspace".to_string(),
                "sample-org/sample-repo".to_string(),
                2,
            ),
        );
    }

    #[rstest]
    #[case::parent_project_wins(Some("Parent"), Some("Task"), "repo", "Parent")]
    #[case::task_project_precedes_repo(None, Some("Task"), "repo", "Task")]
    #[case::repo_is_the_fallback(None, None, "repo", "repo")]
    #[case::unsorted_is_the_final_fallback(None, None, "", "Unsorted")]
    #[case::empty_candidates_are_ignored(Some(" "), Some(""), " ", "Unsorted")]
    fn resolves_projects_by_source_precedence(
        #[case] parent: Option<&str>,
        #[case] task: Option<&str>,
        #[case] repo: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(resolve_project(parent, task, repo), expected);
    }

    #[rstest]
    #[case::single_parent_uses_its_task_project(vec!["parent"], vec![("parent", "task")], vec![("task", "Project")], vec![], Some("Project"))]
    #[case::single_parent_falls_back_to_its_repo(vec!["parent"], vec![], vec![], vec![("parent", "repo")], Some("repo"))]
    #[case::three_levels_use_the_root_project_first(vec!["root", "parent"], vec![("root", "task-root"), ("parent", "task-parent")], vec![("task-root", "Root"), ("task-parent", "Parent")], vec![], Some("Root"))]
    #[case::unknown_root_uses_the_next_available_ancestor(vec!["unknown", "parent"], vec![("parent", "task")], vec![("task", "Project")], vec![], Some("Project"))]
    #[case::unknown_ancestors_fall_back_to_the_current_session(vec!["unknown"], vec![], vec![], vec![], None)]
    fn resolves_parent_project_from_root_to_parent(
        #[case] ancestor_ids: Vec<&str>,
        #[case] links: Vec<(&str, &str)>,
        #[case] projects: Vec<(&str, &str)>,
        #[case] repos: Vec<(&str, &str)>,
        #[case] expected: Option<&str>,
    ) {
        let ancestor_ids = ancestor_ids
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let metadata = task_metadata(&links, &projects);
        let repo_by_id = repos
            .into_iter()
            .map(|(session_id, repo)| (session_id.to_string(), repo.to_string()))
            .collect::<HashMap<_, _>>();

        assert_eq!(
            resolve_parent_project(&ancestor_ids, &metadata, &repo_by_id),
            expected,
        );
    }
}
