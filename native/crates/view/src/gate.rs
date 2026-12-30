//! What comes before the app: its data has to be protected once, and opened at every start.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use snowdrop_app::failures::{FALLBACK, of_call};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::old_app::{Brought, Copied, OldApp};
use snowdrop_core::storage::{
    LockedBy, Methods, Secret, Storage, StorageState, StorageStatus, Unlock, Unusable,
};
use snowdrop_core::{Runtime, Store};

/// How long to wait for a keyring before the user is asked for a passphrase.
const KEYRING_WITHIN: Duration = Duration::from_secs(10);

/// Opens the app, once its data can be read.
type OpenApp = Box<dyn Fn() -> LocalBoxFuture<'static, Result<(), Error>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Nothing is known yet, or the app is being opened.
    Wait,
    SetUp(StorageStatus),
    /// The data is protected. A recovery key is offered, once.
    OfferRecovery,
    Locked(StorageStatus),
    Unusable(Unusable),
    /// Everything was erased. These things could not be.
    Restart(Vec<String>),
    /// Why the storage can't be opened.
    Failed(String),
    /// There is another app to take over from, which can be unlocked so.
    BringOver(Methods),
    BroughtOver(Brought),
    /// The app is there.
    Open,
}

/// Why nothing was brought over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotBrought {
    /// Its key is not to be had without the user. They can type what opens it.
    AskForSecret,
    /// In words to show.
    Because(String),
}

/// Whether there is a keyring to keep the key in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyring {
    Looking,
    There,
    NotThere,
    /// It did not say.
    Unknown,
}

const STILL_OPEN: &str = "The other Snowdrop is still open. Quit it, also from its tray icon, then \
                          try again.";

fn is_about_the_keyring(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::KeyringUnavailable
            | ErrorKind::KeyringLocked
            | ErrorKind::KeyringCorrupt
            | ErrorKind::KeyringSecretMissing
            | ErrorKind::SlotMissing
            // The key in there opens nothing: it was made for another key file.
            | ErrorKind::AuthFailed
    )
}

/// signal-cli has no part in any of this yet, so it is not what the words blame.
fn words(error: &Error) -> String {
    of_call(error, FALLBACK)
}

/// Cheap to clone. Every failure comes in words to show.
#[derive(Clone)]
pub struct Gate(Rc<Inner>);

struct Inner {
    runtime: Runtime,
    storage: Rc<dyn Storage>,
    open: OpenApp,
    screen: Store<Screen>,
    keyring: Store<Keyring>,
    /// The status after setting up, for when the user is done with the recovery key.
    after_setup: RefCell<Option<StorageStatus>>,
    is_opening: Cell<bool>,
    old_app: RefCell<Option<Rc<dyn OldApp>>>,
    /// How far bringing over is.
    copied: Store<Copied>,
}

impl fmt::Debug for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gate").finish_non_exhaustive()
    }
}

impl Gate {
    pub fn new(
        runtime: Runtime,
        storage: Rc<dyn Storage>,
        open: impl Fn() -> LocalBoxFuture<'static, Result<(), Error>> + 'static,
    ) -> Self {
        Self(Rc::new(Inner {
            runtime,
            storage,
            open: Box::new(open),
            screen: Store::new(Screen::Wait),
            keyring: Store::new(Keyring::Looking),
            after_setup: RefCell::default(),
            is_opening: Cell::default(),
            old_app: RefCell::default(),
            copied: Store::default(),
        }))
    }

    /// Offers to bring over what `old_app` has, before the app opens.
    #[must_use]
    pub fn offering(self, old_app: Rc<dyn OldApp>) -> Self {
        self.0.old_app.replace(Some(old_app));
        self
    }

    pub fn screen(&self) -> &Store<Screen> {
        &self.0.screen
    }

    pub fn keyring(&self) -> &Store<Keyring> {
        &self.0.keyring
    }

    pub fn runtime(&self) -> &Runtime {
        &self.0.runtime
    }

    fn show(&self, screen: Screen) {
        self.0.screen.update(|now| *now = screen);
    }

    /// Goes where the storage is at. A keyring that has been unlocked meanwhile opens it.
    pub fn check(&self) -> impl Future<Output = Result<(), String>> + use<> {
        let this = self.clone();
        async move {
            let status = this.0.storage.status().await;
            let status = status.map_err(|error| words(&error))?;
            this.go(status).await;
            Ok(())
        }
    }

    /// The first look, or another after a failure: there is no other screen to say why it failed.
    pub fn begin(&self) -> impl Future<Output = ()> + use<> {
        let this = self.clone();
        async move {
            if let Err(why) = this.check().await {
                this.show(Screen::Failed(why));
            }
        }
    }

    async fn go(&self, status: StorageStatus) {
        let screen = match status.state {
            StorageState::Unlocked => return self.open().await,
            StorageState::Over => Screen::Restart(Vec::new()),
            StorageState::NeedsSetup => Screen::SetUp(status),
            StorageState::Locked(_) => Screen::Locked(status),
            StorageState::Unavailable(why) => Screen::Unusable(why),
        };
        self.show(screen);
    }

    async fn open(&self) {
        if self.0.is_opening.replace(true) {
            return;
        }
        self.show(Screen::Wait);
        // Once: with the next step the user has answered.
        let old_app = self.0.old_app.borrow().clone();
        if let Some(old_app) = old_app
            && let Some(ways) = old_app.look().await
        {
            self.0.is_opening.set(false);
            return self.show(Screen::BringOver(ways));
        }
        self.0.old_app.take();
        let opened = (self.0.open)().await;
        self.0.is_opening.set(false);
        self.show(match opened {
            Ok(()) => Screen::Open,
            Err(error) => {
                log::error!("the encrypted storage can't be opened: {error}");
                Screen::Failed(words(&error))
            }
        });
    }

    pub fn copied(&self) -> &Store<Copied> {
        &self.0.copied
    }

    /// Copies what the old app has, with its key from the keyring or what the user typed.
    pub fn bring_over(
        &self,
        ways: Methods,
        with: Option<Unlock>,
    ) -> impl Future<Output = Result<(), NotBrought>> + use<> {
        let this = self.clone();
        async move {
            let old_app = this.0.old_app.borrow().clone();
            let Some(old_app) = old_app else {
                return Ok(());
            };
            this.0.copied.update(|copied| *copied = Copied::default());
            let is_typed = with.is_some();
            let told = this.0.copied.clone();
            let on_progress = Box::new(move |now| told.update(|copied| *copied = now));
            match old_app.bring_over(with, on_progress).await {
                Ok(brought) => {
                    this.0.old_app.take();
                    this.show(Screen::BroughtOver(brought));
                    Ok(())
                }
                Err(error) if error.kind == ErrorKind::AlreadyRunning => {
                    Err(NotBrought::Because(STILL_OPEN.to_owned()))
                }
                Err(error)
                    if !is_typed
                        && (ways.recovery || ways.passphrase)
                        && is_about_the_keyring(error.kind) =>
                {
                    Err(NotBrought::AskForSecret)
                }
                Err(error) => Err(NotBrought::Because(words(&error))),
            }
        }
    }

    /// The app opens: the user is done with the old one, or goes without it.
    pub fn go_on(&self) -> impl Future<Output = ()> + use<> {
        let this = self.clone();
        async move {
            if let Some(old_app) = this.0.old_app.take() {
                old_app.leave();
            }
            this.open().await;
        }
    }

    /// Looks for a keyring. An answer that comes late still counts.
    pub fn look_for_keyring(&self) -> impl Future<Output = ()> + use<> {
        let this = self.clone();
        async move {
            let known = this.0.keyring.clone();
            let late = known.clone();
            let _giving_up = this.0.runtime.after(KEYRING_WITHIN, move || {
                late.update(|now| {
                    if *now == Keyring::Looking {
                        *now = Keyring::Unknown;
                    }
                });
            });
            let found = match this.0.storage.has_keyring().await {
                Ok(true) => Keyring::There,
                Ok(false) => Keyring::NotThere,
                Err(_) => Keyring::Unknown,
            };
            known.update(|now| *now = found);
        }
    }

    /// Protects the data, with a key in the keyring unless there is a passphrase.
    pub fn set_up(
        &self,
        passphrase: Option<Secret>,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        let this = self.clone();
        async move {
            let status = this.0.storage.set_up(passphrase).await;
            let status = status.map_err(|error| words(&error))?;
            this.0.after_setup.replace(Some(status));
            this.show(Screen::OfferRecovery);
            Ok(())
        }
    }

    pub fn create_recovery(&self) -> impl Future<Output = Result<Secret, String>> + use<> {
        let storage = Rc::clone(&self.0.storage);
        async move {
            let made = storage.create_recovery().await;
            made.map_err(|error| words(&error))
        }
    }

    /// The user has the key: it is written, and the app opens.
    pub fn confirm_recovery(&self) -> impl Future<Output = Result<(), String>> + use<> {
        let this = self.clone();
        async move {
            let status = this.0.storage.confirm_recovery().await;
            let status = status.map_err(|error| words(&error))?;
            this.0.after_setup.take();
            this.go(status).await;
            Ok(())
        }
    }

    pub fn skip_recovery(&self) -> impl Future<Output = ()> + use<> {
        let this = self.clone();
        async move {
            let status = this.0.after_setup.take();
            if let Some(status) = status {
                this.go(status).await;
            }
        }
    }

    pub fn unlock(
        &self,
        with: Unlock,
        remember: bool,
    ) -> impl Future<Output = Result<(), String>> + use<> {
        let this = self.clone();
        async move {
            let status = this.0.storage.unlock(with, remember).await;
            let status = status.map_err(|error| words(&error))?;
            this.go(status).await;
            Ok(())
        }
    }

    /// Erases everything and starts again. If something is left, the user reads that first.
    pub fn start_fresh(&self) -> impl Future<Output = Result<(), String>> + use<> {
        let this = self.clone();
        async move {
            let left = this.0.storage.erase_all().await;
            let left = left.map_err(|error| words(&error))?;
            let is_all_gone = left.is_empty();
            this.show(Screen::Restart(left));
            if is_all_gone {
                // The screen has a button for it.
                if let Err(error) = this.0.storage.restart().await {
                    log::error!("starting again after erasing failed: {error}");
                }
            }
            Ok(())
        }
    }

    /// Answers only if it did not work.
    pub fn restart(&self) -> impl Future<Output = Result<(), String>> + use<> {
        let storage = Rc::clone(&self.0.storage);
        async move { storage.restart().await.map_err(|error| words(&error)) }
    }
}

/// What the user can do about locked storage, most wanted first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Type a recovery key or a passphrase, or try again.
    Unlock,
    /// Try again, or start fresh.
    TryAgain,
    /// Start fresh, or, if the keyring may still have the key, try again.
    StartFresh { or_again: bool },
}

impl Offer {
    pub const fn of(status: &StorageStatus) -> Self {
        if status.methods.recovery || status.methods.passphrase {
            return Self::Unlock;
        }
        match status.state {
            StorageState::Locked(LockedBy::KeyringLocked | LockedBy::KeyringUnavailable) => {
                Self::TryAgain
            }
            StorageState::Locked(LockedBy::KeyringSecretMissing) => {
                Self::StartFresh { or_again: true }
            }
            _ => Self::StartFresh { or_again: false },
        }
    }
}
