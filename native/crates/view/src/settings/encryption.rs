//! What keeps the data on this computer encrypted, and what the user does about it.

use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::failures::of_connection;
use snowdrop_core::Store;
use snowdrop_core::error::Error;
use snowdrop_core::storage::{Methods, Secret, Storage, StorageStatus};

use crate::encryption::keyring_name;

/// What the user types before everything is erased.
pub const ERASE: &str = "ERASE";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    NotYet,
    /// Why it can't be told.
    Failed(String),
    Is(StorageStatus),
}

/// The part of the settings about the encryption. Every failure comes in words to show. Cheap to
/// clone.
#[derive(Clone)]
pub struct Encryption {
    app: Rc<Snowdrop>,
    storage: Rc<dyn Storage>,
    pub known: Store<Known>,
}

impl fmt::Debug for Encryption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Encryption")
            .field("known", &self.known)
            .finish_non_exhaustive()
    }
}

fn words(error: &Error) -> String {
    of_connection(error)
}

impl Encryption {
    /// Nothing where the app encrypts nothing.
    pub fn of(app: &Rc<Snowdrop>) -> Option<Self> {
        let this = Self {
            app: Rc::clone(app),
            storage: Rc::clone(app.storage.as_ref()?),
            known: Store::new(Known::NotYet),
        };
        let asking = this.clone();
        let ask = async move {
            let known = match asking.storage.status().await {
                Ok(status) => Known::Is(status),
                Err(error) => Known::Failed(words(&error)),
            };
            asking.known.update(|now| *now = known);
        };
        app.app().runtime.spawn(ask).detach();
        Some(this)
    }

    /// Shows what a change led to.
    async fn change(
        self,
        change: impl AsyncFnOnce(Rc<dyn Storage>) -> Result<StorageStatus, Error>,
    ) -> Result<(), String> {
        let changed = change(Rc::clone(&self.storage)).await;
        let status = changed.map_err(|error| words(&error))?;
        self.known.update(|known| *known = Known::Is(status));
        Ok(())
    }

    /// A key to show once. The one there is works until this one is confirmed.
    pub fn create_recovery(&self) -> impl Future<Output = Result<Secret, String>> + use<> {
        let storage = Rc::clone(&self.storage);
        async move {
            storage
                .create_recovery()
                .await
                .map_err(|error| words(&error))
        }
    }

    pub fn confirm_recovery(&self) -> impl Future<Output = Result<(), String>> + use<> {
        self.clone()
            .change(async |storage| storage.confirm_recovery().await)
    }

    pub fn remove_recovery(&self) -> impl Future<Output = Result<(), String>> + use<> {
        self.clone()
            .change(async |storage| storage.remove_recovery().await)
    }

    pub fn set_passphrase(
        &self,
        passphrase: Option<Secret>,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        self.clone()
            .change(async move |storage| storage.set_passphrase(passphrase).await)
    }

    pub fn enroll_keyring(&self) -> impl Future<Output = Result<(), String>> + use<> {
        self.clone()
            .change(async |storage| storage.enroll_keyring().await)
    }

    /// Answers with what could not be deleted. From then on nothing is saved any more, and only a
    /// restart is left to do.
    pub fn erase_all(&self) -> impl Future<Output = Result<Vec<String>, String>> + use<> {
        let this = self.clone();
        async move {
            // Settings go on being saved if this fails.
            let left = this
                .storage
                .erase_all()
                .await
                .map_err(|error| words(&error))?;
            this.app.stop_saving();
            Ok(left)
        }
    }

    pub fn restart(&self) -> impl Future<Output = Result<(), String>> + use<> {
        let storage = Rc::clone(&self.storage);
        async move { storage.restart().await.map_err(|error| words(&error)) }
    }
}

/// One way to unlock, as the settings tell it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    pub is_set: bool,
    pub about: &'static str,
    pub change: &'static str,
    /// It is the only one, and has to stay.
    pub is_last: bool,
}

/// Why the button that would take the last way away does nothing.
pub const IS_LAST: &str = "Add another unlock method before removing this one.";

pub fn how_it_unlocks(status: &StorageStatus) -> String {
    let Methods {
        keyring,
        passphrase,
        ..
    } = status.methods;
    if keyring {
        return format!("Key kept in {}.", keyring_name(status.keyring_kind));
    }
    let how = if passphrase {
        "Snowdrop asks for your passphrase at every launch."
    } else {
        "Unlocked for this session only — add a keyring or passphrase below so Snowdrop can \
         unlock automatically next time."
    };
    how.to_owned()
}

pub const fn recovery_key(methods: Methods) -> Way {
    let is_set = methods.recovery;
    let (about, change) = if is_set {
        (
            "Lets Snowdrop unlock your data if you switch keyrings or reinstall.",
            "Replace…",
        )
    } else {
        ("Not set up yet.", "Create recovery key")
    };
    Way {
        is_set,
        about,
        change,
        is_last: !methods.keyring && !methods.passphrase,
    }
}

pub const fn passphrase(methods: Methods) -> Way {
    let is_set = methods.passphrase;
    let is_last = !methods.keyring && !methods.recovery;
    let (about, change) = match (is_set, is_last) {
        (true, true) => (
            "This is the only way left to unlock Snowdrop — add a keyring or recovery key first \
             to remove it.",
            "Change…",
        ),
        (true, false) => (
            "Snowdrop asks for this passphrase at every launch, instead of (or alongside) the \
             keyring.",
            "Change…",
        ),
        (false, _) => (
            "Off. Add one to unlock with a passphrase instead of (or alongside) the keyring.",
            "Add passphrase",
        ),
    };
    Way {
        is_set,
        about,
        change,
        is_last,
    }
}
