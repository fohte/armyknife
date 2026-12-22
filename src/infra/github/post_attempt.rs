use std::path::Path;

use anyhow::Context as _;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::commands::gh::body_compare::comment_bodies_equal;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct PostAttempt {
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) body: String,
}

impl PostAttempt {
    pub(crate) fn reuse_or_start(existing: Option<&Self>, body: &str) -> Self {
        existing
            .filter(|attempt| comment_bodies_equal(&attempt.body, body))
            .cloned()
            .unwrap_or_else(|| Self {
                started_at: Utc::now(),
                body: body.to_owned(),
            })
    }
}

pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> anyhow::Result<Option<T>> {
    match std::fs::read_to_string(path) {
        Ok(content) => serde_json::from_str(&content)
            .map(Some)
            .with_context(|| format!("Failed to parse post attempt record at {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error)
            .with_context(|| format!("Failed to read post attempt record at {}", path.display())),
    }
}

pub(crate) fn write<T: Serialize>(path: &Path, attempt: &T) -> anyhow::Result<()> {
    let serialized = serde_json::to_vec(attempt)?;
    let temp_path = path.with_file_name(format!(
        "{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::write(&temp_path, serialized)
        .with_context(|| format!("Failed to write post attempt record at {}", path.display()))?;
    std::fs::rename(&temp_path, path)
        .with_context(|| format!("Failed to save post attempt record at {}", path.display()))
}

pub(crate) fn remove(path: &Path) -> anyhow::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error)
            .with_context(|| format!("Failed to remove post attempt record at {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::PostAttempt;
    use chrono::{DateTime, Utc};
    use indoc::indoc;
    use rstest::rstest;

    #[rstest]
    #[case::same_body_reuses_the_attempt("reply", "reply", true, "reply")]
    #[case::same_body_with_trailing_newline_reuses_the_attempt(
        "reply",
        indoc! {"
            reply
        "},
        true,
        "reply",
    )]
    #[case::changed_body_starts_a_new_attempt("old reply", "edited reply", false, "edited reply")]
    fn reuse_or_start_preserves_the_original_start_for_equivalent_bodies(
        #[case] existing_body: &str,
        #[case] body: &str,
        #[case] reuses_existing: bool,
        #[case] expected_attempt_body: &str,
    ) {
        let existing = PostAttempt {
            started_at: DateTime::parse_from_rfc3339("2024-01-15T10:00:00Z")
                .expect("fixture timestamp should parse")
                .with_timezone(&Utc),
            body: existing_body.to_owned(),
        };
        let before = Utc::now();
        let attempt = PostAttempt::reuse_or_start(Some(&existing), body);
        let after = Utc::now();

        assert_eq!(
            (
                attempt.started_at == existing.started_at,
                attempt.started_at >= before && attempt.started_at <= after,
                attempt.body,
            ),
            (
                reuses_existing,
                !reuses_existing,
                expected_attempt_body.to_owned(),
            ),
        );
    }
}
