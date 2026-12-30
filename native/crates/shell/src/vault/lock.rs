//! The single-instance lock (docs/agents/ENCRYPTION.md, "Restore", step 1):
//! `<app data>/snowdrop.lock`, taken exclusively and non-blocking so a
//! second Snowdrop instance fails fast instead of waiting on the first.
//!
//! This is the standard library's file lock, on Linux a plain `flock`, deliberately not the OFD `fcntl`
//! lock `copy.rs` uses for signal-cli's own files: `copy.rs` wants to
//! interoperate with `FileChannel.lock`'s per-open-file-description
//! semantics, while this lock only ever needs to ask "is some process
//! already holding this file open", which `flock` answers directly.

use std::fs;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::error::{Error, ErrorKind};

use super::{create_secure_dir, io_err};

const LOCK_FILE_NAME: &str = "snowdrop.lock";

/// An exclusive, non-blocking hold on `<app data>/snowdrop.lock`. Held for
/// as long as this value lives. The kernel releases it as well when the
/// process ends, however it ends.
#[derive(Debug)]
pub struct InstanceLock {
    file: fs::File,
}

impl InstanceLock {
    /// Acquires the lock, creating `app_data_dir` (mode `0700`) if needed.
    /// Never blocks: if another process (or, within one process, another
    /// open file description — see the tests below) already holds it, this
    /// returns [`ErrorKind::AlreadyRunning`] immediately.
    pub fn acquire(app_data_dir: &Path) -> Result<Self, Error> {
        create_secure_dir(app_data_dir)?;
        let path = app_data_dir.join(LOCK_FILE_NAME);
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| io_err(&path, e))?;

        Self::hold(file, &path)
    }

    /// The lock of another app, whose folder is left as it is: `None` where it never had one.
    pub fn acquire_existing(app_data_dir: &Path) -> Result<Option<Self>, Error> {
        let path = app_data_dir.join(LOCK_FILE_NAME);
        match fs::File::open(&path) {
            Ok(file) => Self::hold(file, &path).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_err(&path, error)),
        }
    }

    fn hold(file: fs::File, path: &Path) -> Result<Self, Error> {
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(fs::TryLockError::WouldBlock) => Err(Error::new(
                ErrorKind::AlreadyRunning,
                "Snowdrop is already running (another instance holds snowdrop.lock).",
            )),
            Err(fs::TryLockError::Error(err)) => Err(io_err(path, err)),
        }
    }
}

impl Drop for InstanceLock {
    /// Closing the file is not enough while something else has a copy of it, as a program that is
    /// just being started has.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Removed on drop (rather than left under `/tmp/snowdrop-*` forever).
    fn temp_dir(name: &str) -> TempDir {
        tempfile::Builder::new()
            .prefix(&format!(
                "snowdrop-vault-lock-test-{}-{name}-",
                std::process::id()
            ))
            .tempdir()
            .unwrap()
    }

    #[test]
    fn first_acquisition_succeeds() {
        let dir = temp_dir("first");
        let dir = dir.path();
        let _lock = InstanceLock::acquire(dir).unwrap();
        assert!(dir.join(LOCK_FILE_NAME).exists());
    }

    /// `flock` is scoped per *open file description*, not per process or per
    /// inode: two separate `open()` calls on the same path — exactly what
    /// two `acquire` calls produce — contend with each other even from the
    /// same process, which is what makes this test meaningful.
    #[test]
    fn a_second_acquisition_with_the_first_still_held_fails() {
        let dir = temp_dir("contended");
        let dir = dir.path();
        let _first = InstanceLock::acquire(dir).unwrap();
        let err = InstanceLock::acquire(dir).unwrap_err();
        assert_eq!(err.kind, ErrorKind::AlreadyRunning);
    }

    #[test]
    fn the_lock_of_another_app_is_taken_without_leaving_a_trace() {
        let dir = temp_dir("existing");
        let dir = dir.path();
        assert!(InstanceLock::acquire_existing(dir).unwrap().is_none());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
        let first = InstanceLock::acquire(dir).unwrap();
        let err = InstanceLock::acquire_existing(dir).unwrap_err();
        assert_eq!(err.kind, ErrorKind::AlreadyRunning);
        drop(first);
        let held = InstanceLock::acquire_existing(dir).unwrap();
        assert!(held.is_some());
        let err = InstanceLock::acquire(dir).unwrap_err();
        assert_eq!(err.kind, ErrorKind::AlreadyRunning);
    }

    #[test]
    fn the_lock_is_released_on_drop() {
        let dir = temp_dir("released");
        let dir = dir.path();
        {
            let _first = InstanceLock::acquire(dir).unwrap();
        }
        // The first lock's fd closed when it dropped, releasing the flock.
        let _second = InstanceLock::acquire(dir).unwrap();
    }

    #[test]
    fn three_sequential_contentions_all_fail_while_held() {
        let dir = temp_dir("triple");
        let dir = dir.path();
        let _held = InstanceLock::acquire(dir).unwrap();
        for _ in 0..3 {
            assert_eq!(
                InstanceLock::acquire(dir).unwrap_err().kind,
                ErrorKind::AlreadyRunning
            );
        }
    }

    /// A program that is being started has a copy of every open file until it runs.
    #[test]
    fn dropping_it_releases_it_whoever_still_has_the_file_open() {
        let dir = temp_dir("copied");
        let dir = dir.path();
        let lock = InstanceLock::acquire(dir).unwrap();
        let copy = lock.file.try_clone().unwrap();
        drop(lock);
        InstanceLock::acquire(dir).unwrap();
        drop(copy);
    }
}
