use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::infra::process::process_start_time_matches;

const LOCK_FILE_MAGIC: &str = "armyknife-review-lock-v1";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct LockRecord {
    pub(super) id: String,
    pub(super) pids: Vec<u32>,
    pub(super) process_start_times: BTreeMap<u32, String>,
}

impl LockRecord {
    pub(super) fn serialize(&self) -> Vec<u8> {
        let mut contents = String::new();
        contents.push_str(LOCK_FILE_MAGIC);
        contents.push('\n');
        contents.push_str("id=");
        contents.push_str(&self.id);
        contents.push('\n');
        for pid in &self.pids {
            contents.push_str("pid=");
            contents.push_str(&pid.to_string());
            contents.push('\n');
        }
        for (pid, start_time) in &self.process_start_times {
            contents.push_str("process_start=");
            contents.push_str(&pid.to_string());
            contents.push(':');
            contents.push_str(start_time);
            contents.push('\n');
        }
        contents.into_bytes()
    }

    pub(super) fn parse(contents: &[u8]) -> Option<Self> {
        if !contents.ends_with(b"\n") {
            return None;
        }

        let contents = std::str::from_utf8(contents).ok()?;
        let mut lines = contents.lines();
        if lines.next()? != LOCK_FILE_MAGIC {
            return None;
        }

        let id = lines.next()?.strip_prefix("id=")?.to_string();
        if id.is_empty() {
            return None;
        }

        let mut pids = Vec::new();
        let mut process_start_times = BTreeMap::new();
        for line in lines {
            if let Some(value) = line.strip_prefix("pid=") {
                let pid = value.parse::<u32>().ok()?;
                if pid == 0 {
                    return None;
                }
                pids.push(pid);
            } else {
                let value = line.strip_prefix("process_start=")?;
                let (pid, start_time) = value.split_once(':')?;
                let pid = pid.parse::<u32>().ok()?;
                if pid == 0 || start_time.is_empty() {
                    return None;
                }
                process_start_times.insert(pid, start_time.to_string());
            }
        }

        if pids.is_empty() || process_start_times.keys().any(|pid| !pids.contains(pid)) {
            return None;
        }

        Some(Self {
            id,
            pids,
            process_start_times,
        })
    }

    /// The launcher acquires first; `CleanupGuard` appends review child PIDs.
    pub(super) fn review_child_pids(&self) -> impl Iterator<Item = u32> + '_ {
        self.pids.iter().copied().skip(1)
    }

    pub(super) fn has_live_holder(&self, mut is_alive: impl FnMut(u32) -> bool) -> bool {
        self.pids
            .iter()
            .copied()
            .any(|pid| self.holder_is_alive(pid, &mut is_alive))
    }

    pub(super) fn has_live_review_child(&self, mut is_alive: impl FnMut(u32) -> bool) -> bool {
        self.review_child_pids()
            .any(|pid| self.holder_is_alive(pid, &mut is_alive))
    }

    pub(super) fn holder_is_alive(&self, pid: u32, is_alive: &mut impl FnMut(u32) -> bool) -> bool {
        self.process_start_times.get(&pid).map_or_else(
            || is_alive(pid),
            |start_time| process_start_time_matches(pid, start_time),
        )
    }
}

pub(super) fn write_staging_record(lock_path: &Path, record: &LockRecord) -> io::Result<PathBuf> {
    let mut staging_path = lock_path.as_os_str().to_os_string();
    staging_path.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let staging_path = PathBuf::from(staging_path);
    let mut staging_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&staging_path)?;

    if let Err(error) = staging_file
        .write_all(&record.serialize())
        .and_then(|()| staging_file.sync_all())
    {
        let _ = fs::remove_file(&staging_path);
        return Err(error);
    }

    Ok(staging_path)
}
