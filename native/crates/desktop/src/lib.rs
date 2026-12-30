//! Joins the shell to the app. The shell works on threads of its own and shares nothing with the
//! window; the app lives on the window's thread. What crosses goes through here: a [`Worker`] runs
//! the shell's work, and what the shell reports comes back over channels.

mod computer;
mod config;
mod connection;
mod error;
mod feed;
mod link_previews;
mod notifications;
mod old_app;
mod signal_cli;
mod storage;
mod transport;
mod worker;

pub use computer::ThisComputer;
pub use config::ConfigFolder;
pub use connection::SignalCli;
pub use error::to_core;
pub use feed::{Feed, Notice, Reports, reports};
pub use link_previews::FromTheWeb;
pub use notifications::{NotificationService, SystemNotifications};
pub use old_app::{OldStorage, Taken};
pub use signal_cli::SignalCliPrograms;
pub use storage::EncryptedStorage;
pub use transport::ShellTransport;
pub use worker::Worker;
