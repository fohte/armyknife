//! Repository operations.
//!
//! Wraps the `git` CLI with a [`GitRepo`] handle so callers can perform
//! repository queries without depending on libgit2.

use std::path::{Path, PathBuf};

use anyhow::Context;

use super::cmd::{check_output, git_at, run_git, run_git_optional};
use super::error::{GitError, Result};
use super::fetch_lock::{FETCH_TTL, fetch_with_coalescing};
use super::github::get_owner_repo;

/// Handle to a git repository (regular or linked worktree).
///
/// Holds the worktree's working directory and the shared `.git` common dir,
/// which is enough to dispatch any subsequent `git -C <workdir>` call.
#[derive(Debug, Clone)]
pub struct GitRepo {
    workdir: PathBuf,
    common_dir: PathBuf,
    is_worktree: bool,
}

impl GitRepo {
    /// Open the repository containing the current working directory.
    pub fn open_from_env() -> Result<Self> {
        let cwd = std::env::current_dir().map_err(|_| GitError::NotInRepo)?;
        Self::open_at(&cwd)
    }

    /// Open the repository containing `path`.
    pub fn open_at(path: &Path) -> Result<Self> {
        // Probe with --show-toplevel; non-zero exit means "not a git dir".
        let workdir =
            run_git(path, ["rev-parse", "--show-toplevel"]).map_err(|_| GitError::NotInRepo)?;
        if workdir.is_empty() {
            return Err(GitError::NotInRepo.into());
        }
        let workdir = PathBuf::from(workdir);

        let common_dir_raw = run_git(&workdir, ["rev-parse", "--git-common-dir"])
            .map_err(|_| GitError::NotInRepo)?;
        let git_dir_raw =
            run_git(&workdir, ["rev-parse", "--git-dir"]).map_err(|_| GitError::NotInRepo)?;

        // In a linked worktree `--git-dir` resolves to
        // `<common-dir>/worktrees/<name>` while `--git-common-dir` resolves to
        // `<common-dir>` itself; in the main worktree the two are identical.
        // Compare raw strings first (covers the common case without touching
        // the filesystem), then fall back to absolute-path comparison.
        let is_worktree = if git_dir_raw == common_dir_raw {
            false
        } else {
            let abs_common = resolve_relative(&workdir, &common_dir_raw);
            let abs_git = resolve_relative(&workdir, &git_dir_raw);
            abs_git != abs_common
        };
        let common_dir = resolve_relative(&workdir, &common_dir_raw);

        Ok(Self {
            workdir,
            common_dir,
            is_worktree,
        })
    }

    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// Worktree root as a string with trailing slashes removed.
    pub fn workdir_string(&self) -> String {
        path_to_string(&self.workdir)
    }

    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }

    pub fn is_worktree(&self) -> bool {
        self.is_worktree
    }

    /// Main worktree path (parent of `.git` common dir).
    pub fn main_workdir(&self) -> Result<PathBuf> {
        self.common_dir
            .parent()
            .map(|p| p.to_path_buf())
            .ok_or_else(|| GitError::NotInRepo.into())
    }

    /// Main worktree root as a string with trailing slashes removed.
    pub fn main_workdir_string(&self) -> Result<String> {
        Ok(path_to_string(&self.main_workdir()?))
    }

    /// Re-open the handle rooted at the main worktree.
    pub fn main_repo(&self) -> Result<Self> {
        if self.is_worktree {
            let main = self.main_workdir()?;
            Self::open_at(&main)
        } else {
            Ok(self.clone())
        }
    }

    /// Current branch name. Returns `"HEAD"` when detached.
    pub fn current_branch(&self) -> Result<String> {
        match run_git(&self.workdir, ["symbolic-ref", "--short", "HEAD"]) {
            Ok(s) if !s.is_empty() => Ok(s),
            Ok(_) => Ok("HEAD".to_string()),
            Err(err) => {
                // Only treat a non-zero git exit (detached HEAD) as the
                // fallback; propagate spawn / I/O failures so the caller
                // doesn't see a phantom detached HEAD when git is missing.
                if matches!(
                    err.downcast_ref::<GitError>(),
                    Some(GitError::CommandFailed(_))
                ) {
                    Ok("HEAD".to_string())
                } else {
                    Err(err)
                }
            }
        }
    }

    /// Reads a repository-local Git configuration value.
    pub fn local_config_value(&self, key: &str) -> Option<String> {
        run_git_optional(&self.workdir, ["config", "--local", "--get", key])
            .filter(|value| !value.is_empty())
    }

    pub fn local_branch_exists(&self, branch: &str) -> bool {
        run_git_optional(
            &self.workdir,
            [
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ],
        )
        .is_some()
    }

    pub fn remote_branch_exists(&self, branch: &str) -> bool {
        run_git_optional(
            &self.workdir,
            [
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/remotes/{branch}"),
            ],
        )
        .is_some()
    }

    /// Check whether `ancestor` is reachable from `descendant`.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> bool {
        is_ancestor_with(&self.workdir, ancestor, descendant, |dir, args| {
            run_git_optional(dir, args).is_some()
        })
    }

    pub fn origin_url(&self) -> Result<String> {
        run_git(&self.workdir, ["remote", "get-url", "origin"])
            .map_err(|_| GitError::NoOriginRemote.into())
    }

    pub fn fetch_origin_prune(&self) -> Result<()> {
        run_git(&self.workdir, ["fetch", "--prune", "origin"]).map(|_| ())
    }

    pub fn delete_branch(&self, branch: &str) -> Result<()> {
        run_git(&self.workdir, ["branch", "-D", branch]).map(|_| ())
    }

    pub fn short_hash(&self, rev: &str) -> Result<String> {
        run_git(&self.workdir, ["rev-parse", "--short=7", rev])
    }
}

fn resolve_relative(base: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() { p } else { base.join(p) }
}

fn is_ancestor_with<R>(
    workdir: &Path,
    ancestor: &str,
    descendant: &str,
    run: impl FnOnce(&Path, [&str; 4]) -> R,
) -> R {
    run(
        workdir,
        ["merge-base", "--is-ancestor", ancestor, descendant],
    )
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().trim_end_matches('/').to_string()
}

/// Open a git repository from the current directory or any parent.
pub fn open_repo() -> Result<GitRepo> {
    GitRepo::open_from_env()
}

/// Open a git repository from a specific path.
pub fn open_repo_at(path: &Path) -> Result<GitRepo> {
    GitRepo::open_at(path)
}

/// Open the repository containing `path`, returning `None` when it is outside a repository.
pub fn open_repo_at_if_present(path: &Path) -> Result<Option<GitRepo>> {
    let mut command = git_at(path);
    command
        .args(["rev-parse", "--show-toplevel"])
        .env("LC_ALL", "C");
    let output = command.output().map_err(GitError::SpawnFailed)?;
    match check_output(output) {
        Ok(_) => open_repo_at(path).map(Some),
        Err(error) if is_not_repository_error(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn is_not_repository_error(error: &anyhow::Error) -> bool {
    error.downcast_ref::<GitError>().is_some_and(|error| {
        matches!(error, GitError::CommandFailed(message) if message.contains("not a git repository"))
    })
}

#[cfg(test)]
mod repository_probe_tests {
    use super::*;

    #[test]
    fn only_classifies_git_not_repository_errors_as_absent_repositories() {
        assert_eq!(
            [
                is_not_repository_error(
                    &GitError::CommandFailed("fatal: not a git repository".to_owned()).into()
                ),
                is_not_repository_error(
                    &GitError::CommandFailed("fatal: detected dubious ownership".to_owned()).into()
                ),
                is_not_repository_error(
                    &GitError::SpawnFailed(std::io::Error::other("git unavailable")).into()
                ),
            ],
            [true, false, false],
        );
    }
}

/// Get the main worktree root (the first entry in `git worktree list`).
pub fn get_repo_root() -> Result<String> {
    let cwd = std::env::current_dir().context("Failed to get current directory")?;
    get_repo_root_in(&cwd)
}

/// Get the main worktree root from the specified directory.
pub fn get_repo_root_in(cwd: &Path) -> Result<String> {
    let repo = open_repo_at(cwd)?;
    repo.main_workdir_string()
}

/// Get the current branch name.
pub fn current_branch(repo: &GitRepo) -> Result<String> {
    repo.current_branch()
}

/// Get the main branch name for a specific repository.
/// Agent worktree creation only uses `origin/main` and `origin/master` as default bases.
pub fn get_main_branch_for_repo(repo: &GitRepo) -> Result<String> {
    if repo.remote_branch_exists("origin/main") {
        return Ok("main".to_string());
    }
    if repo.remote_branch_exists("origin/master") {
        return Ok("master".to_string());
    }
    Err(GitError::NotFound("Neither origin/main nor origin/master found".to_string()).into())
}

/// Get the configured origin default branch, falling back to the supported main/master refs.
pub fn get_default_branch_for_repo(repo: &GitRepo) -> Result<String> {
    let origin_head = run_git_optional(
        &repo.workdir,
        [
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    );
    select_default_branch(
        origin_head.as_deref(),
        |remote_ref| repo.remote_branch_exists(remote_ref),
        || get_main_branch_for_repo(repo),
    )
}

fn default_branch_from_remote_head(remote_head: &str) -> Option<&str> {
    remote_head
        .strip_prefix("origin/")
        .filter(|branch| !branch.is_empty() && *branch != "HEAD")
}

fn select_default_branch(
    remote_head: Option<&str>,
    remote_branch_exists: impl FnOnce(&str) -> bool,
    fallback: impl FnOnce() -> Result<String>,
) -> Result<String> {
    if let Some(branch) = remote_head.and_then(default_branch_from_remote_head) {
        let remote_ref = format!("origin/{branch}");
        if remote_branch_exists(&remote_ref) {
            return Ok(branch.to_string());
        }
    }
    fallback()
}

/// Fetch from origin with prune to remove stale remote-tracking references.
///
/// Concurrent callers against the same repository are serialized through a
/// per-repo file lock, and recent fetches are coalesced via a TTL so a burst
/// of parallel `a agent new` invocations only pays for a single network fetch.
pub fn fetch_with_prune(repo: &GitRepo) -> Result<()> {
    let lock_path = repo.common_dir().join("armyknife-fetch.lock");
    fetch_with_coalescing(&lock_path, FETCH_TTL, || repo.fetch_origin_prune())
}

/// Get the remote URL for "origin".
pub fn origin_url(repo: &GitRepo) -> Result<String> {
    repo.origin_url()
}

/// Parse "owner/repo" string into (owner, repo) tuple.
pub fn parse_repo(repo: &str) -> Result<(String, String)> {
    repo.split_once('/')
        .filter(|(owner, name)| !owner.is_empty() && !name.is_empty())
        .map(|(owner, name)| (owner.to_string(), name.to_string()))
        .ok_or_else(|| {
            GitError::InvalidInput(format!(
                "Invalid repository format: {repo}. Expected owner/repo"
            ))
            .into()
        })
}

/// Get repository owner and name from argument or git remote origin.
pub fn get_repo_owner_and_name(repo_arg: Option<&str>) -> Result<(String, String)> {
    if let Some(repo) = repo_arg {
        return parse_repo(repo);
    }
    get_owner_repo().ok_or_else(|| {
        GitError::NotFound("Failed to determine current repository".to_string()).into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::git::test_utils::TempRepo;
    use crate::shared::testing::TestRepo;
    use rstest::rstest;

    fn create_remote_branches(repo: &GitRepo, branches: &[&str]) {
        let head_sha = run_git(repo.workdir(), ["rev-parse", "HEAD"]).unwrap();
        for branch in branches {
            run_git(
                repo.workdir(),
                [
                    "update-ref",
                    &format!("refs/remotes/origin/{branch}"),
                    head_sha.as_str(),
                ],
            )
            .unwrap();
        }
    }

    #[test]
    fn get_repo_root_from_main_returns_main_path() {
        let repo = TestRepo::new();

        let root = get_repo_root_in(&repo.path()).unwrap();
        assert_eq!(root, repo.path().to_string_lossy().as_ref());
    }

    #[test]
    fn get_repo_root_from_worktree_returns_main_path() {
        let repo = TestRepo::new();
        repo.create_worktree("test-branch");

        // Run git from inside the worktree, should still return main repo path
        let root = get_repo_root_in(&repo.worktree_path("test-branch")).unwrap();
        assert_eq!(root, repo.path().to_string_lossy().as_ref());
    }

    #[test]
    fn worktrees_dir_created_in_main_when_run_from_worktree() {
        let repo = TestRepo::new();
        repo.create_worktree("first");

        // From inside first worktree, get_repo_root_in should return main repo
        let root = get_repo_root_in(&repo.worktree_path("first")).unwrap();
        let worktrees_dir = format!("{root}/.worktrees");

        // .worktrees should be in the main repo, not in the worktree
        assert!(
            worktrees_dir.starts_with(&repo.path().to_string_lossy().to_string()),
            "worktrees_dir ({worktrees_dir}) should be under main repo ({})",
            repo.path().display()
        );
    }

    #[rstest]
    #[case::only_origin_main(vec!["main"], Some("main"))]
    #[case::only_origin_master(vec!["master"], Some("master"))]
    #[case::both_prefers_main(vec!["main", "master"], Some("main"))]
    #[case::no_remote_branches(vec![], None)]
    fn test_get_main_branch_for_repo(
        #[case] remote_branches: Vec<&str>,
        #[case] expected: Option<&str>,
    ) {
        let temp = TempRepo::new("owner", "repo", "master");
        let repo = temp.open();

        create_remote_branches(&repo, &remote_branches);

        let result = get_main_branch_for_repo(&repo);
        match expected {
            Some(branch) => assert_eq!(result.unwrap(), branch),
            None => assert!(result.is_err()),
        }
    }

    #[rstest::rstest]
    #[case::configured_master_wins(
        Some("origin/master"),
        true,
        "main",
        Some("origin/master"),
        "master"
    )]
    #[case::configured_custom_branch_wins(
        Some("origin/develop"),
        true,
        "main",
        Some("origin/develop"),
        "develop"
    )]
    #[case::stale_target_uses_main_fallback(
        Some("origin/old-default"),
        false,
        "main",
        Some("origin/old-default"),
        "main"
    )]
    #[case::no_symbolic_head_uses_master_fallback(None, false, "master", None, "master")]
    #[case::other_remote_uses_main_fallback(Some("upstream/develop"), false, "main", None, "main")]
    fn selects_an_existing_configured_default_branch_before_fallbacks(
        #[case] remote_head: Option<&str>,
        #[case] symbolic_target_exists: bool,
        #[case] fallback_branch: &str,
        #[case] expected_remote_ref: Option<&str>,
        #[case] expected_branch: &str,
    ) {
        let mut inspected_remote_ref = None;
        let result = select_default_branch(
            remote_head,
            |remote_ref| {
                inspected_remote_ref = Some(remote_ref.to_string());
                symbolic_target_exists
            },
            || Ok(fallback_branch.to_string()),
        );

        assert_eq!(
            (result.unwrap(), inspected_remote_ref),
            (
                expected_branch.to_string(),
                expected_remote_ref.map(str::to_string),
            ),
        );
    }

    #[test]
    fn is_ancestor_checks_commit_reachability() {
        let result = is_ancestor_with(
            Path::new("/fictional/repo"),
            "refs/heads/agent-branch",
            "refs/remotes/origin/main",
            |dir, args| (dir.to_path_buf(), args.map(str::to_string)),
        );

        assert_eq!(
            result,
            (
                PathBuf::from("/fictional/repo"),
                [
                    "merge-base".to_string(),
                    "--is-ancestor".to_string(),
                    "refs/heads/agent-branch".to_string(),
                    "refs/remotes/origin/main".to_string(),
                ],
            ),
        );
    }

    mod parse_repo_tests {
        use super::*;

        #[rstest]
        #[case::valid("owner/repo", ("owner", "repo"))]
        #[case::with_dashes("my-org/my-repo", ("my-org", "my-repo"))]
        #[case::with_numbers("org123/repo456", ("org123", "repo456"))]
        #[case::with_dots("org.name/repo.name", ("org.name", "repo.name"))]
        fn test_valid(#[case] input: &str, #[case] expected: (&str, &str)) {
            let result = parse_repo(input).unwrap();
            assert_eq!(result, (expected.0.to_string(), expected.1.to_string()));
        }

        #[rstest]
        #[case::no_slash("ownerrepo")]
        #[case::empty("")]
        #[case::only_slash("/")]
        #[case::empty_owner("/repo")]
        #[case::empty_repo("owner/")]
        fn test_invalid(#[case] input: &str) {
            let result = parse_repo(input);
            assert!(result.is_err());
            let err = result.unwrap_err();
            assert!(
                err.downcast_ref::<GitError>()
                    .is_some_and(|e| matches!(e, GitError::InvalidInput(_)))
            );
        }

        #[test]
        fn test_multiple_slashes_takes_first() {
            let result = parse_repo("org/repo/extra").unwrap();
            assert_eq!(result, ("org".to_string(), "repo/extra".to_string()));
        }
    }

    mod get_repo_owner_and_name_tests {
        use super::*;

        #[rstest]
        #[case::simple("owner/repo")]
        #[case::real_repo("fohte/armyknife")]
        #[case::with_special_chars("my-org/my_repo.rs")]
        fn test_with_arg_returns_parsed(#[case] repo: &str) {
            let (owner, name) = get_repo_owner_and_name(Some(repo)).unwrap();
            let expected: Vec<&str> = repo.splitn(2, '/').collect();
            assert_eq!(owner, expected[0]);
            assert_eq!(name, expected[1]);
        }

        #[rstest]
        #[case::no_slash("invalid")]
        #[case::empty("")]
        fn test_invalid_format(#[case] input: &str) {
            let result = get_repo_owner_and_name(Some(input));
            assert!(result.is_err());
        }
    }
}
