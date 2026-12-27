//! The disk and the log of this computer.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use snowdrop_core::computer::{Computer, DiskUse};
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_shell::applog;

use crate::worker::Worker;

/// How much of the log is given, in bytes.
const RECENT: usize = 65_536;

pub struct ThisComputer {
    worker: Worker,
    /// Where everything of the app is.
    data: PathBuf,
    logs: PathBuf,
    /// Shows a folder in the system's file manager.
    show: Rc<dyn Fn(&Path)>,
}

impl std::fmt::Debug for ThisComputer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThisComputer").finish_non_exhaustive()
    }
}

impl ThisComputer {
    pub fn new(worker: Worker, data: PathBuf, logs: PathBuf, show: Rc<dyn Fn(&Path)>) -> Self {
        Self {
            worker,
            data,
            logs,
            show,
        }
    }
}

/// The size of all files in `folder`. One that goes meanwhile counts nothing, and links are not
/// followed.
fn size_of(folder: &Path) -> io::Result<u64> {
    let mut size = 0;
    for entry in fs::read_dir(folder)?.flatten() {
        let Ok(about) = entry.metadata() else {
            continue;
        };
        size += if about.is_dir() {
            size_of(&entry.path()).unwrap_or_default()
        } else {
            about.len()
        };
    }
    Ok(size)
}

#[cfg(unix)]
fn free_at(folder: &Path) -> io::Result<u64> {
    let disk = rustix::fs::statvfs(folder)?;
    Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
}

#[cfg(not(unix))]
fn free_at(_: &Path) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}

fn disk_use(folder: &Path) -> io::Result<DiskUse> {
    let used = size_of(folder)?;
    Ok(DiskUse {
        used,
        available: used.saturating_add(free_at(folder)?),
    })
}

#[async_trait(?Send)]
impl Computer for ThisComputer {
    async fn disk_use(&self) -> Result<DiskUse> {
        let data = self.data.clone();
        let measured = self.worker.block(move || disk_use(&data)).await;
        measured.map_err(|error| Error::new(ErrorKind::Io, error.kind().to_string()))
    }

    async fn recent_log(&self) -> Result<String> {
        Ok(self.worker.block(|| applog::recent(RECENT)).await)
    }

    fn open_log_folder(&self) {
        (self.show)(&self.logs);
    }

    fn log_verbosely(&self, verbose: bool) {
        applog::set_verbose(verbose);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_in_folders_counts_and_links_do_not() {
        let folder = tempfile::tempdir().expect("a folder");
        let at = |name: &str| folder.path().join(name);
        fs::create_dir(at("inner")).expect("it is made");
        fs::write(at("one"), [0; 1000]).expect("it is written");
        fs::write(at("inner/two"), [0; 234]).expect("it is written");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/", at("elsewhere")).expect("it is linked");
        let linked = fs::symlink_metadata(at("elsewhere")).map_or(0, |link| link.len());
        let disk = disk_use(folder.path()).expect("it can be read");
        assert_eq!(disk.used, 1234 + linked);
        assert!(disk.available >= disk.used);
        assert!(disk_use(&at("nowhere")).is_err());
    }
}
