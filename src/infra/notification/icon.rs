use std::path::PathBuf;

use crate::shared::cache;

const ICON_BYTES: &[u8] = include_bytes!("../../../assets/claude-code-icon.png");

/// Returns the path to the notification icon, writing it to the cache directory if needed.
/// The filename includes a content hash so the cached file is replaced when the binary is
/// updated with a different icon.
/// Returns None if the cache directory is unavailable or the file cannot be written.
pub fn ensure_icon() -> Option<PathBuf> {
    let dir = cache::base_dir()?;
    ensure_icon_in(&dir)
}

fn ensure_icon_in(dir: &std::path::Path) -> Option<PathBuf> {
    // Use a truncated hash of the icon bytes to bust the cache on binary updates
    let hash = short_hash(ICON_BYTES);
    let filename = format!("claude-code-icon-{hash}.png");
    let path = dir.join(&filename);

    if path.exists() {
        return Some(path);
    }

    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&path, ICON_BYTES).ok()?;

    Some(path)
}

/// Returns the first 8 hex characters of the SHA-256 digest.
fn short_hash(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(data);
    crate::shared::hex::encode(&digest[..4])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_hash_returns_8_hex_chars() {
        let hash = short_hash(b"hello");
        assert_eq!(hash.len(), 8);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn short_hash_is_deterministic() {
        assert_eq!(short_hash(b"test"), short_hash(b"test"));
    }

    #[test]
    fn short_hash_differs_for_different_input() {
        assert_ne!(short_hash(b"aaa"), short_hash(b"bbb"));
    }

    #[test]
    fn ensure_icon_writes_file_to_cache_dir() {
        let dir = tempfile::tempdir().unwrap();
        let path = ensure_icon_in(dir.path()).unwrap();
        let path2 = ensure_icon_in(dir.path()).unwrap();
        let expected_path = dir
            .path()
            .join(format!("claude-code-icon-{}.png", short_hash(ICON_BYTES)));
        let contents = std::fs::read(&path).unwrap();

        assert_eq!(
            (path, path2, contents),
            (expected_path.clone(), expected_path, ICON_BYTES.to_vec()),
        );
    }
}
