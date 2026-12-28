//! The settings that live in plain files (docs/agents/ENCRYPTION.md, "Two tiers"), so that dotfiles
//! and theming tools can set Snowdrop's look: `config.json`, `custom.css` and `themes/*.json`.
//! Everything read from them is untrusted.

mod file;
mod sync;

use std::collections::BTreeMap;
use std::fmt;

use futures_util::future::LocalBoxFuture;

use crate::emitter::Emitter;
use crate::error::Result;

pub use file::{Extra, ParseError, Parsed, Sections, parse, serialise};
pub use sync::{ConfigSync, settings_in};

/// A file in the config folder. Shown as its path there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConfigPath {
    Config,
    Css,
    /// By file name, with its ending.
    Theme(String),
}

impl fmt::Display for ConfigPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config => f.write_str("config.json"),
            Self::Css => f.write_str("custom.css"),
            Self::Theme(name) => write!(f, "themes/{name}"),
        }
    }
}

/// One file as it was read. The default is one that is not there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigFile {
    /// What to use: the text, or the last good one while the file is bad.
    pub text: Option<String>,
    /// What is on disk: a write must still find it there.
    pub raw: Option<String>,
    /// Why it is bad: "is not valid JSON".
    pub error: Option<String>,
}

impl ConfigFile {
    pub fn good(text: &str) -> Self {
        Self {
            text: Some(text.to_owned()),
            raw: Some(text.to_owned()),
            error: None,
        }
    }
}

/// Every file at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigSnapshot {
    pub config: ConfigFile,
    pub css: ConfigFile,
    /// By file name.
    pub themes: BTreeMap<String, ConfigFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    Written,
    /// Someone else changed the file since: nothing was written, and this is there now.
    Conflict(ConfigFile),
}

/// The config folder, watched.
pub trait ConfigFiles {
    fn read(&self) -> ConfigSnapshot;

    /// Reports every change someone else makes, and not the ones made here.
    fn changes(&self) -> &Emitter<ConfigSnapshot>;

    /// Writes the file if it still holds `base`; `None` is a file that is not there.
    fn write(
        &self,
        path: ConfigPath,
        text: String,
        base: Option<String>,
    ) -> LocalBoxFuture<'static, Result<WriteOutcome>>;

    /// Removes the file if it still holds `base`.
    fn remove(
        &self,
        path: ConfigPath,
        base: Option<String>,
    ) -> LocalBoxFuture<'static, Result<WriteOutcome>>;
}
