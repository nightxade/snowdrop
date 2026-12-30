//! The app this one takes over from. Its chats and settings can be brought over; it keeps its own.

use async_trait::async_trait;

use crate::error::Result;
use crate::storage::{Methods, Unlock};

/// How many of how many messages were copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    pub messages: u64,
    pub of: u64,
}

/// What was brought over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Brought {
    pub messages: u64,
    /// Messages that waited to be sent: they come back as not sent.
    pub waiting: u64,
    /// What could not be read. It stays where it was.
    pub unreadable: u64,
}

#[async_trait(?Send)]
pub trait OldApp {
    /// How its data can be unlocked, if there is some and this app has no chats of its own yet.
    async fn look(&self) -> Option<Methods>;
    /// Copies everything. Without what the user typed, its key comes from the keyring.
    /// After a failure this app is as it was before, and it can be tried again.
    async fn bring_over(
        &self,
        with: Option<Unlock>,
        on_progress: Box<dyn Fn(Copied)>,
    ) -> Result<Brought>;
    /// The user goes on without it: it is not to be found again in this run.
    fn leave(&self);
}
