//! The lock files that tell the processes of Kartaro which work is in progress.
//! Doc: docs/architecture/runtime.md

use std::fs::{File, TryLockError};
use std::ops::{Deref, DerefMut};
use std::path::Path;

/// An open lock file. The drop releases the lock. The close of the file is not sufficient: a program
/// that another thread starts has a copy of the open file for a moment, and the copy keeps the lock.
pub(crate) struct LockFile(File);

impl LockFile {
    pub(crate) fn new(file: File) -> Self {
        Self(file)
    }
}

impl Deref for LockFile {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl DerefMut for LockFile {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.0
    }
}

impl Drop for LockFile {
    fn drop(&mut self) {
        // Windows gives an error when this file has no lock.
        let _ = self.0.unlock();
    }
}

/// `true` when a process holds the lock of the file `path`. It takes the shared lock for a moment.
pub(crate) fn held(path: &Path) -> bool {
    let Ok(file) = File::open(path).map(LockFile::new) else { return false };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drop_releases_the_lock_of_a_copy() {
        let path = std::env::temp_dir().join(format!("kartaro-lock-{}", std::process::id()));
        let lock = LockFile::new(File::create(&path).unwrap());
        lock.lock().unwrap();
        let copy = lock.try_clone().unwrap();
        assert!(held(&path));
        drop(lock);
        assert!(!held(&path));
        drop(copy);
        std::fs::remove_file(&path).unwrap();
        assert!(!held(&path));
    }
}
