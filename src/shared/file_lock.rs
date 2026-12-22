use std::fs::File;
use std::ops::Deref;

/// A child may keep this open file description alive until exec, so close alone does not unlock it.
#[derive(Debug)]
pub(crate) struct LockedFile {
    file: File,
}

impl LockedFile {
    pub(crate) fn new(file: File) -> Self {
        Self { file }
    }
}

impl Deref for LockedFile {
    type Target = File;

    fn deref(&self) -> &Self::Target {
        &self.file
    }
}

impl Drop for LockedFile {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;

    use rstest::rstest;
    use tempfile::TempDir;

    use super::*;

    #[rstest]
    fn unlocks_while_a_cloned_file_descriptor_remains_open() {
        let temp_dir = TempDir::new().unwrap();
        let path = temp_dir.path().join("lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.lock().unwrap();
        let cloned_file = file.try_clone().unwrap();
        let locked_file = LockedFile::new(file);
        drop(locked_file);

        let probe = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        assert_eq!(
            probe
                .try_lock()
                .map_err(|error| std::io::Error::from(error).kind()),
            Ok(()),
        );

        drop(cloned_file);
    }
}
