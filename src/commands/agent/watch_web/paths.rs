use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub(super) fn normalize_directory(path: &str, home: Option<&Path>) -> Result<PathBuf> {
    let candidate = if path == "~" || path.starts_with("~/") {
        let home = home.context("could not determine the home directory")?;
        if path == "~" {
            home.to_path_buf()
        } else {
            home.join(path.strip_prefix("~/").unwrap_or_default())
        }
    } else {
        PathBuf::from(path)
    };
    let canonical = candidate
        .canonicalize()
        .with_context(|| format!("directory is unavailable: {}", candidate.display()))?;
    if !canonical.is_dir() {
        bail!("directory must be an existing directory");
    }
    Ok(canonical)
}

/// `path` with the home directory written as `~`, for showing to the user.
pub(super) fn display_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rstest::rstest;

    use super::display_path;

    #[rstest]
    #[case::home("/home/example", Some("/home/example"), "~")]
    #[case::inside_home("/home/example/src/app", Some("/home/example"), "~/src/app")]
    #[case::sibling_of_home("/home/example-2/src", Some("/home/example"), "/home/example-2/src")]
    #[case::unknown_home("/home/example/src", None, "/home/example/src")]
    fn display_path_shortens_the_home_directory(
        #[case] path: &str,
        #[case] home: Option<&str>,
        #[case] expected: &str,
    ) {
        assert_eq!(display_path(Path::new(path), home.map(Path::new)), expected);
    }
}
