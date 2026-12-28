//! What keeps the app's data on this computer encrypted, and what opens it.

use std::fmt;

use async_trait::async_trait;

use crate::error::Result;

/// Where the key can be kept by the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyringKind {
    #[default]
    SecretService,
    MacKeychain,
    WindowsCredentials,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockedBy {
    KeyringUnavailable,
    KeyringLocked,
    KeyringSecretMissing,
    PassphraseRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unusable {
    NoRamDir,
    AlreadyRunning,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StorageState {
    #[default]
    NeedsSetup,
    Locked(LockedBy),
    Unlocked,
    Unavailable(Unusable),
    /// Erased or signed out: nothing goes on before a restart.
    Over,
}

/// Which ways there are to unlock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Methods {
    pub keyring: bool,
    pub recovery: bool,
    pub passphrase: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageStatus {
    pub state: StorageState,
    pub methods: Methods,
    pub keyring_kind: KeyringKind,
    /// signal-cli's own data is kept by something else, and not encrypted by the app.
    pub is_outside: bool,
}

/// Something the user must not lose and nobody else may see. It is never in a log, and is wiped
/// from memory after its last use.
pub struct Secret(zeroize::Zeroizing<String>);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(zeroize::Zeroizing::new(text.into()))
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// The encrypted storage of the desktop app. The demo has none.
#[async_trait(?Send)]
pub trait Storage {
    async fn status(&self) -> Result<StorageStatus>;

    /// Makes a recovery key. It is only written by [`Storage::confirm_recovery`], once the user
    /// has it somewhere safe: one that is there already works until then.
    async fn create_recovery(&self) -> Result<Secret>;
    async fn confirm_recovery(&self) -> Result<StorageStatus>;
    async fn remove_recovery(&self) -> Result<StorageStatus>;
    /// `None` takes it away.
    async fn set_passphrase(&self, passphrase: Option<Secret>) -> Result<StorageStatus>;
    /// Saves the key to the keyring that is there now.
    async fn enroll_keyring(&self) -> Result<StorageStatus>;

    /// Encrypts the file of an export.
    async fn seal_export(&self, passphrase: Secret, plain: Vec<u8>) -> Result<Vec<u8>>;

    /// Removes the keys, contacts and messages of signal-cli's account. The storage stays set up,
    /// but takes no more until the app has started again. The answer names what could not be
    /// deleted.
    async fn sign_out(&self) -> Result<Vec<String>>;
    /// Deletes everything the app keeps here. The answer names what could not be deleted.
    async fn erase_all(&self) -> Result<Vec<String>>;
    /// Closes the app and starts it again. Answers only if that did not work.
    async fn restart(&self) -> Result<()>;
}
