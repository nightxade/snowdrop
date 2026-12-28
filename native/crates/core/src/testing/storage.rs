//! Encrypted storage in memory, as the desktop's behaves.

use std::cell::{Cell, RefCell};

use async_trait::async_trait;

use super::give_way;
use crate::error::{Error, ErrorKind, Result};
use crate::storage::{Methods, Secret, Storage, StorageState, StorageStatus};

/// Unlocked, with the key in the keyring, until told otherwise.
#[derive(Debug)]
pub struct FakeStorage {
    pub status: Cell<StorageStatus>,
    /// The next call fails with this.
    pub broken: RefCell<Option<Error>>,
    /// What cannot be deleted.
    pub stays: RefCell<Vec<String>>,
    pub passphrase: RefCell<Option<Secret>>,
    asked: RefCell<Vec<&'static str>>,
    is_staged: Cell<bool>,
}

impl Default for FakeStorage {
    fn default() -> Self {
        let status = StorageStatus {
            state: StorageState::Unlocked,
            methods: Methods {
                keyring: true,
                ..Methods::default()
            },
            ..StorageStatus::default()
        };
        Self {
            status: Cell::new(status),
            broken: RefCell::default(),
            stays: RefCell::default(),
            passphrase: RefCell::default(),
            asked: RefCell::default(),
            is_staged: Cell::default(),
        }
    }
}

impl FakeStorage {
    /// The key every fake makes.
    pub const KEY: &str = "0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ-7K2M";

    /// The calls since this was last asked.
    pub fn take_asked(&self) -> Vec<&'static str> {
        self.asked.take()
    }

    async fn call(&self, name: &'static str) -> Result<()> {
        self.asked.borrow_mut().push(name);
        give_way().await;
        self.broken.take().map_or(Ok(()), Err)
    }

    /// The way that would leave none is refused.
    fn change(&self, change: impl Fn(&mut Methods)) -> Result<StorageStatus> {
        let mut status = self.status.get();
        change(&mut status.methods);
        if status.methods == Methods::default() {
            return Err(Error::new(ErrorKind::LastUnlockMethod, ""));
        }
        self.status.set(status);
        Ok(status)
    }
}

#[async_trait(?Send)]
impl Storage for FakeStorage {
    async fn status(&self) -> Result<StorageStatus> {
        self.call("status").await?;
        Ok(self.status.get())
    }

    async fn create_recovery(&self) -> Result<Secret> {
        self.call("create recovery").await?;
        self.is_staged.set(true);
        Ok(Secret::new(Self::KEY))
    }

    async fn confirm_recovery(&self) -> Result<StorageStatus> {
        self.call("confirm recovery").await?;
        if !self.is_staged.take() {
            return Err(Error::new(ErrorKind::Config, "There is no new key."));
        }
        self.change(|methods| methods.recovery = true)
    }

    async fn remove_recovery(&self) -> Result<StorageStatus> {
        self.call("remove recovery").await?;
        self.change(|methods| methods.recovery = false)
    }

    async fn set_passphrase(&self, passphrase: Option<Secret>) -> Result<StorageStatus> {
        self.call("set passphrase").await?;
        let status = self.change(|methods| methods.passphrase = passphrase.is_some())?;
        self.passphrase.replace(passphrase);
        Ok(status)
    }

    async fn enroll_keyring(&self) -> Result<StorageStatus> {
        self.call("enroll keyring").await?;
        self.change(|methods| methods.keyring = true)
    }

    async fn seal_export(&self, _: Secret, plain: Vec<u8>) -> Result<Vec<u8>> {
        self.call("seal export").await?;
        Ok([b"sealed ", &*plain].concat())
    }

    async fn sign_out(&self) -> Result<Vec<String>> {
        self.call("sign out").await?;
        let status = self.status.get();
        self.status.set(StorageStatus {
            state: StorageState::Over,
            ..status
        });
        Ok(self.stays.take())
    }

    async fn erase_all(&self) -> Result<Vec<String>> {
        self.call("erase all").await?;
        self.status.set(StorageStatus {
            state: StorageState::Over,
            ..StorageStatus::default()
        });
        Ok(self.stays.take())
    }

    async fn restart(&self) -> Result<()> {
        self.call("restart").await
    }
}
