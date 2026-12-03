#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

/// Base cache directory for armyknife.
#[cfg(not(test))]
pub fn base_dir() -> Option<PathBuf> {
    super::dirs::armyknife_cache_dir()
}

/// Keep tests that use the default cache path away from user data.
#[cfg(test)]
pub fn base_dir() -> Option<PathBuf> {
    let temp_dir = std::env::temp_dir();
    Some(base_dir_with(
        super::dirs::cache_dir(),
        &temp_dir,
        std::process::id(),
    ))
}

#[cfg(test)]
fn base_dir_with(cache_home: Option<PathBuf>, temp_dir: &Path, process_id: u32) -> PathBuf {
    cache_home
        .filter(|path| is_in_temp_dir(path, temp_dir))
        .unwrap_or_else(|| temp_dir.join(format!("armyknife-test-cache-{process_id}")))
        .join("armyknife")
}

#[cfg(test)]
fn is_in_temp_dir(path: &Path, temp_dir: &Path) -> bool {
    let temp_root = temp_dir
        .ancestors()
        .find(|ancestor| {
            ancestor.file_name().is_some_and(|name| {
                name.eq_ignore_ascii_case("tmp") || name.eq_ignore_ascii_case("temp")
            })
        })
        .unwrap_or(temp_dir);

    let Some(path) = canonicalize_with_missing_suffix(path) else {
        return false;
    };

    [temp_root, Path::new("/tmp")].into_iter().any(|temp_root| {
        canonicalize_with_missing_suffix(temp_root)
            .is_some_and(|temp_root| path.starts_with(temp_root))
    })
}

#[cfg(test)]
fn canonicalize_with_missing_suffix(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut missing_suffix = Vec::new();

    loop {
        if let Ok(mut canonical_path) = existing.canonicalize() {
            for component in missing_suffix.into_iter().rev() {
                canonical_path.push(component);
            }
            return Some(canonical_path);
        }

        missing_suffix.push(existing.file_name()?.to_os_string());
        existing = existing.parent()?;
    }
}

/// Cache path for update check timestamp.
pub fn update_last_check() -> Option<PathBuf> {
    base_dir().map(|d| d.join("last_update_check"))
}

/// Cache path for wm prompt recovery.
pub fn wm_prompt(repo_name: &str) -> Option<PathBuf> {
    base_dir().map(|d| d.join("wm").join(repo_name).join("prompt.md"))
}

/// Cache directory for gh pr-review.
/// Falls back to the profile-specific directory under .cache when the home directory is unavailable.
pub fn pr_review_dir() -> PathBuf {
    base_dir()
        .unwrap_or_else(|| super::dirs::armyknife_cache_dir_or(PathBuf::from(".cache")))
        .join("gh-pr-review")
}

/// Cache directory for gh issue-agent.
/// Falls back to the profile-specific directory under .cache when the home directory is unavailable.
pub fn issue_agent_dir() -> PathBuf {
    base_dir()
        .unwrap_or_else(|| super::dirs::armyknife_cache_dir_or(PathBuf::from(".cache")))
        .join("gh-issue-agent")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rstest::rstest;

    use super::base_dir_with;

    #[rstest]
    #[case::xdg_cache_home(Some("/example/cache"))]
    #[case::home_cache(Some("/example/home/.cache"))]
    #[case::without_cache_home(None)]
    fn base_dir_uses_a_process_specific_temporary_directory_by_default(
        #[case] cache_home: Option<&str>,
    ) {
        let expected = PathBuf::from("/example/tmp")
            .join("armyknife-test-cache-42")
            .join("armyknife");

        assert_eq!(
            base_dir_with(
                cache_home.map(PathBuf::from),
                PathBuf::from("/example/tmp").as_path(),
                42,
            ),
            expected,
        );
    }

    #[test]
    fn base_dir_uses_an_explicit_temporary_cache_home() {
        let cache_home = tempfile::tempdir().expect("temporary cache home should be created");
        let expected = PathBuf::from(cache_home.path()).join("armyknife");

        assert_eq!(
            base_dir_with(
                Some(cache_home.path().to_path_buf()),
                std::env::temp_dir().as_path(),
                42,
            ),
            expected,
        );
    }

    #[test]
    fn base_dir_uses_a_nonexistent_cache_home_under_the_temporary_directory() {
        let temp_dir = tempfile::tempdir().expect("temporary directory should be created");
        let cache_home = temp_dir.path().join("nested").join("cache");
        let expected = cache_home.join("armyknife");

        assert_eq!(
            base_dir_with(Some(cache_home), std::env::temp_dir().as_path(), 42,),
            expected,
        );
    }
}
