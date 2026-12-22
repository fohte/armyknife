use std::path::Path;

use anyhow::Context as _;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct PostAttempt {
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) body: String,
}

impl PostAttempt {
    pub(crate) fn reuse_or_start(existing: Option<&Self>, body: &str) -> Self {
        existing
            .filter(|attempt| attempt.body == body)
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
