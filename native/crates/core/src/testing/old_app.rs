//! An app to take over from that does as told.

use std::cell::{Cell, RefCell};

use async_trait::async_trait;

use super::give_way;
use crate::error::{Error, ErrorKind, Result};
use crate::old_app::{Brought, Copied, OldApp};
use crate::storage::{Methods, Unlock};

#[derive(Debug, Default)]
pub struct FakeOldApp {
    pub ways: Cell<Option<Methods>>,
    /// The next try fails with this.
    pub broken: RefCell<Option<Error>>,
    pub brought: Cell<Brought>,
    /// The user went on without it.
    pub is_left: Cell<bool>,
}

impl FakeOldApp {
    /// Either of the ways to unlock it takes this.
    pub const SECRET: &str = "a made-up passphrase";
}

#[async_trait(?Send)]
impl OldApp for FakeOldApp {
    async fn look(&self) -> Option<Methods> {
        give_way().await;
        self.ways.get()
    }

    async fn bring_over(
        &self,
        with: Option<Unlock>,
        on_progress: Box<dyn Fn(Copied)>,
    ) -> Result<Brought> {
        give_way().await;
        if let Some(error) = self.broken.take() {
            return Err(error);
        }
        if let Some(Unlock::Passphrase(typed) | Unlock::Recovery(typed)) = with
            && typed.reveal() != Self::SECRET
        {
            return Err(Error::new(ErrorKind::AuthFailed, ""));
        }
        let brought = self.brought.get();
        on_progress(Copied {
            messages: brought.messages,
            of: brought.messages,
        });
        give_way().await;
        Ok(brought)
    }

    fn leave(&self) {
        self.is_left.set(true);
    }
}
