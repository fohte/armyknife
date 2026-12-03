use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::shared::cache;

const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

fn should_check_for_update_with_path(path: &Path, now_secs: u64) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|contents| contents.trim().parse::<u64>().ok())
        .is_none_or(|last_check| now_secs.saturating_sub(last_check) >= CHECK_INTERVAL_SECS)
}

fn should_check_for_update() -> bool {
    let Some(path) = cache::update_last_check() else {
        return true;
    };
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return true;
    };
    should_check_for_update_with_path(&path, now.as_secs())
}

fn write_last_check_time(path: &Path, timestamp: u64) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, timestamp.to_string())
}

fn update_last_check_time() {
    let Some(path) = cache::update_last_check() else {
        return;
    };
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return;
    };
    if let Err(error) = write_last_check_time(&path, now.as_secs()) {
        eprintln!("Failed to write last update check time: {error}");
    }
}

pub(super) async fn auto_update() {
    if !should_check_for_update() {
        return;
    }
    update_last_check_time();

    let result = tokio::task::spawn_blocking(super::install::install_latest_silently).await;
    match result {
        Ok(Ok(Some(version))) => eprintln!("Updated to version {version}."),
        Ok(Ok(None)) => {}
        Ok(Err(error)) => eprintln!("Auto-update failed: {error}"),
        Err(error) => eprintln!("Auto-update task failed: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rstest::rstest;
    use tempfile::TempDir;

    use super::{should_check_for_update_with_path, write_last_check_time};

    const NOW: u64 = 1_000_000;

    #[rstest]
    #[case::missing_file(None, true)]
    #[case::invalid_content(Some("invalid"), true)]
    #[case::recent_check(Some("996400"), false)]
    #[case::just_over_interval(Some("913599"), true)]
    #[case::interval_elapsed(Some("913600"), true)]
    fn checks_update_interval(#[case] content: Option<&str>, #[case] expected: bool) {
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("last_update_check");
        if let Some(content) = content {
            fs::write(&path, content).unwrap();
        }
        assert_eq!(should_check_for_update_with_path(&path, NOW), expected);
    }

    #[test]
    fn writes_last_check_time_after_creating_parent_directories() {
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("nested").join("last_update_check");
        write_last_check_time(&path, 1_234_567).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "1234567");
    }
}
