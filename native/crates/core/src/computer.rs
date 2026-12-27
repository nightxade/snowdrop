//! What the app uses of the computer it runs on, beside its storage.

use async_trait::async_trait;

use crate::error::Result;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskUse {
    /// In bytes, by the app.
    pub used: u64,
    /// What it could use, with what it does already.
    pub available: u64,
}

#[async_trait(?Send)]
pub trait Computer {
    async fn disk_use(&self) -> Result<DiskUse>;
    /// The last part of the log. It holds nothing personal.
    async fn recent_log(&self) -> Result<String>;
    /// In the system's file manager.
    fn open_log_folder(&self);
    /// More goes into the log, or as usual.
    fn log_verbosely(&self, verbose: bool);
}
