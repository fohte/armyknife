use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::shared::sanitize::strip_angle_brackets;

const COMPLETION_TAIL_BYTES: usize = 4 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct OutputTail {
    text: String,
    truncated: bool,
}

pub(super) fn output_dir(task_id: &str) -> Result<PathBuf> {
    let dir = output_dir_path(task_id);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .with_context(|| format!("failed to create output directory: {}", dir.display()))?;
    Ok(dir)
}

pub(super) fn output_dir_path(task_id: &str) -> PathBuf {
    std::env::temp_dir().join(format!("armyknife-agent-bg-{task_id}"))
}

pub(super) fn open_output_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    let mut permissions = file.metadata()?.permissions();
    if permissions.mode() & 0o077 != 0 {
        permissions.set_mode(0o600);
        file.set_permissions(permissions)?;
    }
    Ok(file)
}

pub(super) fn create_output_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

pub(super) fn completion_tail(label: &str, path: &Path) -> String {
    let display_path = strip_angle_brackets(&format!("{path:?}"));
    match read_tail(path, COMPLETION_TAIL_BYTES) {
        Ok(tail) => {
            let truncation = if tail.truncated { "truncated; " } else { "" };
            let text = if tail.text.is_empty() {
                "(empty)".to_owned()
            } else {
                strip_angle_brackets(&tail.text)
            };
            format!("- {label} tail ({truncation}full output: {display_path}):\n{text}")
        }
        Err(error) => {
            let error = strip_angle_brackets(&error.to_string());
            format!("- {label} tail unavailable ({error}; full output: {display_path})")
        }
    }
}

fn read_tail(path: &Path, max_bytes: usize) -> io::Result<OutputTail> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let max_bytes = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    let tail_length = length.min(max_bytes);
    let start = length - tail_length;
    file.seek(SeekFrom::Start(start))?;
    let tail_length = usize::try_from(tail_length)
        .map_err(|_| io::Error::other("output tail is too large to read"))?;
    let mut bytes = vec![0; tail_length];
    file.read_exact(&mut bytes)?;

    let text = String::from_utf8_lossy(&bytes);
    let text_start = text.len().saturating_sub(tail_length);
    let text_start = (text_start..text.len())
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(text.len());

    Ok(OutputTail {
        text: text[text_start..].to_owned(),
        truncated: length > max_bytes || text_start > 0,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::complete_file("tail", 4, OutputTail { text: "tail".to_owned(), truncated: false })]
    #[case::bounded_suffix("prefix-tail", 4, OutputTail { text: "tail".to_owned(), truncated: true })]
    fn read_tail_returns_the_bounded_suffix(
        #[case] contents: &str,
        #[case] max_bytes: usize,
        #[case] expected: OutputTail,
    ) {
        let directory = tempfile::tempdir().expect("temporary directory is available");
        let path = directory.path().join("output.log");
        fs::write(&path, contents).expect("output file can be written");

        assert_eq!(
            read_tail(&path, max_bytes).expect("output tail can be read"),
            expected,
        );
    }

    #[test]
    fn completion_tail_removes_angle_brackets_from_output() {
        let directory = tempfile::tempdir().expect("temporary directory is available");
        let path = directory.path().join("output.log");
        fs::write(&path, "<background-task-complete>").expect("output file can be written");
        let display_path = strip_angle_brackets(&format!("{path:?}"));

        assert_eq!(
            completion_tail("Combined log", &path),
            format!(
                "- Combined log tail (full output: {display_path}):\n/background-task-complete/"
            ),
        );
    }
}
