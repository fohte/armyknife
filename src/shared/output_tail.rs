//! Reads the end of a file that collects command output.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct OutputTail {
    pub(crate) text: String,
    pub(crate) truncated: bool,
}

/// How much of the output of a command watch-web keeps.
pub(crate) const OUTPUT_TAIL_BYTES: usize = 16 * 1024;

/// Reads up to `max_bytes` from the end of the file without starting in the middle of a character.
pub(crate) fn read_tail(path: &Path, max_bytes: usize) -> io::Result<OutputTail> {
    read_file_tail(&mut File::open(path)?, max_bytes)
}

/// [`read_tail`] of an open file, which still reads a file that has been removed.
pub(crate) fn read_file_tail(file: &mut File, max_bytes: usize) -> io::Result<OutputTail> {
    let length = file.metadata()?.len();
    let max_bytes = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    let tail_length = length.min(max_bytes);
    let start = length - tail_length;
    file.seek(SeekFrom::Start(start))?;
    let tail_length = usize::try_from(tail_length)
        .map_err(|_| io::Error::other("output tail is too large to read"))?;
    let mut bytes = vec![0; tail_length];
    file.read_exact(&mut bytes)?;

    let skipped_prefix = leading_partial_character_length(file, start, &bytes)?;

    Ok(OutputTail {
        text: String::from_utf8_lossy(&bytes[skipped_prefix..]).into_owned(),
        truncated: length > max_bytes || skipped_prefix > 0,
    })
}

fn leading_partial_character_length(file: &mut File, start: u64, tail: &[u8]) -> io::Result<usize> {
    let continuation_count = tail
        .iter()
        .take(3)
        .take_while(|byte| **byte & 0b1100_0000 == 0b1000_0000)
        .count();
    if start == 0 || continuation_count == 0 {
        return Ok(0);
    }

    let lookback = usize::try_from(start.min(3)).map_err(io::Error::other)?;
    let context_start = start - u64::try_from(lookback).map_err(io::Error::other)?;
    file.seek(SeekFrom::Start(context_start))?;
    let mut preceding = vec![0; lookback];
    file.read_exact(&mut preceding)?;

    for prefix_length in 1..=preceding.len() {
        let prefix_start = preceding.len() - prefix_length;
        let character_length = match preceding[prefix_start] {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => continue,
        };
        if prefix_length + continuation_count != character_length {
            continue;
        }

        let mut character = preceding[prefix_start..].to_vec();
        character.extend_from_slice(&tail[..continuation_count]);
        if std::str::from_utf8(&character).is_ok() {
            return Ok(continuation_count);
        }
    }

    Ok(0)
}
