use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

use crate::shared::worktree::LinkedWorktree;

use super::worktree_reuse_guard::WorktreeUsage;

pub(super) enum WorktreeAction {
    Force,
    Reuse(LinkedWorktree),
    ExistingBranch(String),
    NewBranch(String),
}

pub(super) struct PreparedReuse {
    pub(super) worktree: LinkedWorktree,
    pub(super) fast_forward_enabled: bool,
}

pub(super) enum PreparedWorktreeAction {
    Force,
    Reuse(PreparedReuse),
    ExistingBranch(String),
    NewBranch(String),
}

pub(super) fn select_worktree_action(
    name: &str,
    branch_prefix: &str,
    force: bool,
    mut branch_exists: impl FnMut(&str) -> bool,
    list_linked_worktrees: impl FnOnce() -> Result<Vec<LinkedWorktree>>,
) -> Result<WorktreeAction> {
    if force {
        return Ok(WorktreeAction::Force);
    }

    let exact_branch_exists = branch_exists(name);
    let name_no_prefix = name.strip_prefix(branch_prefix).unwrap_or(name);
    let prefixed_branch = format!("{branch_prefix}{name_no_prefix}");
    let prefixed_branch_exists = !exact_branch_exists && branch_exists(&prefixed_branch);
    let branch = if exact_branch_exists {
        Some(name.to_string())
    } else if prefixed_branch_exists {
        Some(prefixed_branch.clone())
    } else {
        None
    };

    if let Some(branch) = branch {
        return existing_branch_action(branch, list_linked_worktrees);
    }

    Ok(WorktreeAction::NewBranch(prefixed_branch))
}

pub(super) fn select_explicit_branch_action(
    branch: &str,
    mut branch_exists: impl FnMut(&str) -> bool,
    list_linked_worktrees: impl FnOnce() -> Result<Vec<LinkedWorktree>>,
) -> Result<WorktreeAction> {
    if !branch_exists(branch) {
        bail!("Branch '{branch}' was not found after fetching from origin");
    }

    existing_branch_action(branch.to_string(), list_linked_worktrees)
}

fn existing_branch_action(
    branch: String,
    list_linked_worktrees: impl FnOnce() -> Result<Vec<LinkedWorktree>>,
) -> Result<WorktreeAction> {
    if let Some(worktree) = list_linked_worktrees()?
        .into_iter()
        .find(|worktree| worktree.branch == branch)
    {
        return Ok(WorktreeAction::Reuse(worktree));
    }

    Ok(WorktreeAction::ExistingBranch(branch))
}

pub(super) fn prepare_worktree_action(
    action: WorktreeAction,
    explicit_branch: bool,
    validate_worktree: impl FnOnce(&Path) -> Result<PathBuf>,
    inspect_usage: impl FnOnce(&Path, &Path) -> Result<WorktreeUsage>,
    ensure_free: impl FnOnce(&Path, &Path) -> Result<()>,
) -> Result<PreparedWorktreeAction> {
    match action {
        WorktreeAction::Force => Ok(PreparedWorktreeAction::Force),
        WorktreeAction::ExistingBranch(branch) => {
            Ok(PreparedWorktreeAction::ExistingBranch(branch))
        }
        WorktreeAction::NewBranch(branch) => Ok(PreparedWorktreeAction::NewBranch(branch)),
        WorktreeAction::Reuse(worktree) => prepare_reused_worktree(
            worktree,
            explicit_branch,
            validate_worktree,
            inspect_usage,
            ensure_free,
        )
        .map(PreparedWorktreeAction::Reuse),
    }
}

fn prepare_reused_worktree(
    worktree: LinkedWorktree,
    explicit_branch: bool,
    validate_worktree: impl FnOnce(&Path) -> Result<PathBuf>,
    inspect_usage: impl FnOnce(&Path, &Path) -> Result<WorktreeUsage>,
    ensure_free: impl FnOnce(&Path, &Path) -> Result<()>,
) -> Result<PreparedReuse> {
    let git_dir = validate_worktree(&worktree.path)?;
    let fast_forward_enabled = if explicit_branch {
        should_fast_forward_reused_worktree(inspect_usage(&worktree.path, &git_dir), &worktree.path)
    } else {
        ensure_free(&worktree.path, &git_dir)?;
        false
    };

    Ok(PreparedReuse {
        worktree,
        fast_forward_enabled,
    })
}

fn should_fast_forward_reused_worktree(usage: Result<WorktreeUsage>, worktree_path: &Path) -> bool {
    match usage {
        Ok(WorktreeUsage::Free) => true,
        Ok(WorktreeUsage::InUse(_)) => {
            tracing::info!(
                event = "agent.new.worktree_fast_forward_skipped",
                worktree = %worktree_path.display(),
                reason = "session_in_use",
                "skipped fast-forward for a reused worktree"
            );
            false
        }
        Ok(WorktreeUsage::LaunchInProgress) => {
            tracing::info!(
                event = "agent.new.worktree_fast_forward_skipped",
                worktree = %worktree_path.display(),
                reason = "launch_in_progress",
                "skipped fast-forward for a reused worktree"
            );
            false
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.new.worktree_usage_unavailable",
                worktree = %worktree_path.display(),
                error = %format!("{error:#}"),
                "skipped fast-forward because worktree usage could not be determined"
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::{fixture, rstest};
    use std::cell::Cell;

    #[fixture]
    fn linked_worktree() -> (tempfile::TempDir, LinkedWorktree) {
        let worktree_dir = tempfile::tempdir().unwrap();
        let linked_worktree = LinkedWorktree {
            name: "widget-worktree".to_string(),
            path: worktree_dir.path().to_path_buf(),
            branch: "team-widget".to_string(),
            commit: "abcdef0".to_string(),
        };
        (worktree_dir, linked_worktree)
    }

    #[rstest]
    #[case::exact_branch("team-widget", true, false, WorktreeActionKind::Reuse)]
    #[case::prefixed_branch("widget", false, true, WorktreeActionKind::Reuse)]
    fn selects_a_linked_worktree_for_an_existing_branch(
        linked_worktree: (tempfile::TempDir, LinkedWorktree),
        #[case] requested_name: &str,
        #[case] exact_branch_exists: bool,
        #[case] prefixed_branch_exists: bool,
        #[case] expected: WorktreeActionKind,
    ) {
        let (_worktree_dir, linked_worktree) = linked_worktree;
        let action = select_worktree_action(
            requested_name,
            "team-",
            false,
            |branch| {
                (exact_branch_exists && branch == requested_name)
                    || (prefixed_branch_exists && branch == "team-widget")
            },
            || Ok(vec![linked_worktree.clone()]),
        )
        .unwrap();

        let actual = match action {
            WorktreeAction::Reuse(_) => WorktreeActionKind::Reuse,
            WorktreeAction::ExistingBranch(_) => WorktreeActionKind::ExistingBranch,
            WorktreeAction::NewBranch(_) => WorktreeActionKind::NewBranch,
            WorktreeAction::Force => WorktreeActionKind::Force,
        };

        assert_eq!(actual, expected);
    }

    #[rstest]
    fn does_not_reuse_the_main_worktree_checkout(
        linked_worktree: (tempfile::TempDir, LinkedWorktree),
    ) {
        let (_worktree_dir, mut linked_worktree) = linked_worktree;
        linked_worktree.branch = "team-trunk".to_string();
        let action = select_worktree_action(
            "trunk",
            "team-",
            false,
            |branch| branch == "trunk" || branch == "team-trunk",
            || Ok(vec![linked_worktree.clone()]),
        )
        .unwrap();

        let selected_branch = match action {
            WorktreeAction::ExistingBranch(branch) => Some(branch),
            _ => None,
        };

        assert_eq!(selected_branch, Some("trunk".to_string()));
    }

    #[rstest]
    fn force_selects_creation_even_when_branch_has_a_linked_worktree(
        linked_worktree: (tempfile::TempDir, LinkedWorktree),
    ) {
        let (_worktree_dir, linked_worktree) = linked_worktree;
        let action = select_worktree_action(
            "widget",
            "team-",
            true,
            |_| true,
            || Ok(vec![linked_worktree.clone()]),
        )
        .unwrap();

        let action_kind = match action {
            WorktreeAction::Force => WorktreeActionKind::Force,
            WorktreeAction::Reuse(_) => WorktreeActionKind::Reuse,
            WorktreeAction::ExistingBranch(_) => WorktreeActionKind::ExistingBranch,
            WorktreeAction::NewBranch(_) => WorktreeActionKind::NewBranch,
        };

        assert_eq!(action_kind, WorktreeActionKind::Force);
    }

    #[rstest]
    fn selects_a_new_prefixed_branch_when_no_candidate_exists() {
        let action =
            select_worktree_action("widget", "team-", false, |_| false, || Ok(vec![])).unwrap();

        let new_branch = match action {
            WorktreeAction::NewBranch(branch) => Some(branch),
            _ => None,
        };

        assert_eq!(new_branch, Some("team-widget".to_string()));
    }

    #[rstest]
    #[case::free(Ok(WorktreeUsage::Free), true)]
    #[case::in_use(Ok(WorktreeUsage::InUse(vec!["fixture-session".to_string()])), false)]
    #[case::launch_in_progress(Ok(WorktreeUsage::LaunchInProgress), false)]
    #[case::unknown(Err("session store unavailable"), false)]
    fn explicit_branch_reuses_the_worktree_and_fast_forwards_only_when_free(
        linked_worktree: (tempfile::TempDir, LinkedWorktree),
        #[case] usage: std::result::Result<WorktreeUsage, &'static str>,
        #[case] expected_fast_forward: bool,
    ) {
        let (_worktree_dir, linked_worktree) = linked_worktree;
        let expected_path = linked_worktree.path.clone();
        let usage_inspected = Cell::new(false);
        let free_guard_called = Cell::new(false);
        let action = select_explicit_branch_action(
            "team-widget",
            |branch| branch == "team-widget",
            || Ok(vec![linked_worktree]),
        )
        .unwrap();
        let prepared = prepare_worktree_action(
            action,
            true,
            |_| Ok(PathBuf::from("/fixture/git-dir")),
            |_, _| {
                usage_inspected.set(true);
                usage.map_err(anyhow::Error::msg)
            },
            |_, _| {
                free_guard_called.set(true);
                bail!("busy worktree was rejected")
            },
        )
        .map(|action| match action {
            PreparedWorktreeAction::Reuse(prepared) => Some((
                prepared.worktree.branch,
                prepared.worktree.path,
                prepared.fast_forward_enabled,
            )),
            _ => None,
        })
        .map_err(|error| error.to_string());

        assert_eq!(
            (prepared, usage_inspected.get(), free_guard_called.get()),
            (
                Ok(Some((
                    "team-widget".to_string(),
                    expected_path,
                    expected_fast_forward,
                ))),
                true,
                false,
            ),
        );
    }

    #[rstest]
    fn fails_before_usage_inspection_when_the_linked_worktree_cannot_be_verified(
        linked_worktree: (tempfile::TempDir, LinkedWorktree),
    ) {
        let (_worktree_dir, linked_worktree) = linked_worktree;
        let usage_inspected = Cell::new(false);
        let free_guard_called = Cell::new(false);

        let result = prepare_worktree_action(
            WorktreeAction::Reuse(linked_worktree),
            true,
            |_| Err(anyhow::anyhow!("linked worktree is missing")),
            |_, _| {
                usage_inspected.set(true);
                Ok(WorktreeUsage::Free)
            },
            |_, _| {
                free_guard_called.set(true);
                Ok(())
            },
        )
        .err()
        .map(|error| format!("{error:#}"));

        assert_eq!(
            (result, usage_inspected.get(), free_guard_called.get()),
            (Some("linked worktree is missing".to_string()), false, false),
        );
    }

    #[rstest]
    fn ordinary_cli_reuse_keeps_the_busy_worktree_guard(
        linked_worktree: (tempfile::TempDir, LinkedWorktree),
    ) {
        let (_worktree_dir, linked_worktree) = linked_worktree;
        let usage_inspected = Cell::new(false);
        let free_guard_called = Cell::new(false);

        let result = prepare_worktree_action(
            WorktreeAction::Reuse(linked_worktree),
            false,
            |_| Ok(PathBuf::from("/fixture/git-dir")),
            |_, _| {
                usage_inspected.set(true);
                Ok(WorktreeUsage::Free)
            },
            |_, _| {
                free_guard_called.set(true);
                bail!("busy worktree")
            },
        )
        .err()
        .map(|error| error.to_string());

        assert_eq!(
            (result, usage_inspected.get(), free_guard_called.get()),
            (Some("busy worktree".to_string()), false, true),
        );
    }

    #[rstest]
    fn explicit_branch_selects_the_exact_existing_branch() {
        let action = select_explicit_branch_action(
            "fixture-topic",
            |branch| branch == "fixture-topic" || branch == "team-fixture-topic",
            || Ok(vec![]),
        )
        .unwrap();
        let selected_branch = match action {
            WorktreeAction::ExistingBranch(branch) => Some(branch),
            _ => None,
        };

        assert_eq!(selected_branch, Some("fixture-topic".to_string()));
    }

    #[rstest]
    fn explicit_branch_reuses_a_linked_worktree_for_the_exact_branch(
        linked_worktree: (tempfile::TempDir, LinkedWorktree),
    ) {
        let (_worktree_dir, linked_worktree) = linked_worktree;
        let expected = (
            linked_worktree.name.clone(),
            linked_worktree.path.clone(),
            linked_worktree.branch.clone(),
        );
        let action = select_explicit_branch_action(
            "team-widget",
            |branch| branch == "team-widget" || branch == "team-widget-extra",
            || Ok(vec![linked_worktree]),
        )
        .unwrap();
        let actual = match action {
            WorktreeAction::Reuse(worktree) => {
                Some((worktree.name, worktree.path, worktree.branch))
            }
            WorktreeAction::Force
            | WorktreeAction::ExistingBranch(_)
            | WorktreeAction::NewBranch(_) => None,
        };

        assert_eq!(actual, Some(expected));
    }

    #[rstest]
    fn explicit_branch_does_not_fall_back_to_a_prefixed_branch() {
        let result = select_explicit_branch_action(
            "widget",
            |branch| branch == "team-widget",
            || Ok(vec![]),
        );

        assert_eq!(
            result.err().map(|error| error.to_string()),
            Some("Branch 'widget' was not found after fetching from origin".to_string()),
        );
    }

    #[derive(Debug, PartialEq, Eq)]
    enum WorktreeActionKind {
        Force,
        Reuse,
        ExistingBranch,
        NewBranch,
    }
}
