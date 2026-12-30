//! Snowdrop's state and services: everything but the wire and the window.
//!
//! All of it runs on one thread, as local futures on a [`runtime::Runtime`]. Slow work (the
//! database, encryption, the network) happens on other threads behind the traits it calls.

pub mod archive;
pub mod backend;
pub mod closing;
pub mod commands;
pub mod computer;
pub mod config;
pub mod data_url;
pub mod emitter;
pub mod error;
pub mod list;
pub mod old_app;
pub mod records;
pub mod runtime;
pub mod services;
pub mod signal_cli;
pub mod storage;
pub mod store;
pub mod stores;
#[cfg(feature = "testing")]
pub mod testing;
pub mod turns;
pub use archive::Archive;
pub use closing::Closing;
pub use emitter::{Emitter, Subscription};
pub use error::{Error, ErrorKind, Outcome, Result};
pub use list::List;
pub use runtime::{Runtime, Task, Timer};
pub use snowdrop_working as working;
pub use store::Store;
