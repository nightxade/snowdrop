//! Looking after the signal-cli that the app runs, or finds running.

use async_trait::async_trait;

use crate::error::Result;
use crate::stores::settings::DesktopConnection;

/// Where a signal-cli comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Built for Snowdrop, as a native program.
    PatchedNative,
    /// Built for Snowdrop, for Java.
    Patched,
    /// Snowdrop downloaded it.
    Downloaded,
    /// It came with Snowdrop.
    Bundled,
    /// The user said where it is.
    Configured,
    /// It is among the programs of the computer.
    Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub path: String,
    pub source: Source,
}

/// What a signal-cli answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probed {
    /// `None` if it does not say.
    pub accounts: Option<usize>,
    pub version: Option<String>,
    /// `None` for one that the user runs.
    pub source: Option<Source>,
}

/// The one Snowdrop downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub version: Option<String>,
    pub path: String,
}

/// The one Snowdrop would download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// The address of its project.
    pub project: String,
    /// In bytes, about.
    pub size: Option<u64>,
}

impl Release {
    /// Where it can be read about.
    pub fn page(&self) -> String {
        format!("{}/releases/tag/v{}", self.project, self.version)
    }
}

/// Where the signal-cli that Snowdrop runs keeps its things.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub data: String,
    pub log: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Received {
    pub bytes: u64,
    /// `None` until it is known.
    pub total: Option<u64>,
}

#[async_trait(?Send)]
pub trait SignalCliCare {
    /// Tries a configuration, and leaves the running signal-cli alone.
    async fn probe(&self, desktop: &DesktopConnection) -> Result<Probed>;
    /// The program that would run with this path, which is empty for any there is.
    async fn locate(&self, binary_path: &str) -> Result<Program>;
    async fn installed(&self) -> Option<Installed>;
    fn release(&self) -> Result<Release>;
    fn places(&self) -> Places;
    /// Downloads the release and installs it.
    async fn install(&self, on_progress: Box<dyn Fn(Received)>) -> Result<Installed>;
    /// Gives up the download that runs, which then ends with an error.
    fn cancel_install(&self);
}
