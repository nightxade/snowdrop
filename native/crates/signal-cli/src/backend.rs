//! The backend itself: what outlives a connection, and connecting and disconnecting.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, WeakShared};
use serde_json::{Value, json};
use snowdrop_core::backend::{Event, Feature, Features, Media};
use snowdrop_core::error::ErrorKind;
use snowdrop_core::{Emitter, Error, Result, Runtime};
use snowdrop_domain::conversation::ConnectionStatus;

use crate::capabilities::{features_for_version, supports_history_sticker_pack};
use crate::errors::failure;
use crate::identity::is_uuid;
use crate::params::Params;
use crate::rpc::{self, Call};
use crate::session::Session;
use crate::storage_keys::BROUGHT_OVER_KEY;
use crate::transport::Transport;
use crate::wire;

const ACCOUNT_RETRY_SECS: [u64; 4] = [2, 5, 15, 30];

/// Where small things are kept between runs.
pub trait Values {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str);
}

/// A small preview of a picture we send, kept with the message.
#[derive(Clone, PartialEq, Eq)]
pub struct Thumbnail {
    /// A `data:` URL.
    pub url: String,
    /// Of the original.
    pub width: u32,
    pub height: u32,
}

impl fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Thumbnail({}x{})", self.width, self.height)
    }
}

pub type Thumbnailer = Rc<dyn Fn(Media) -> LocalBoxFuture<'static, Option<Thumbnail>>>;

/// Told the account that was picked or linked.
pub type AccountListener = Rc<dyn Fn(&str)>;

pub struct Options {
    /// The account to use, by number or ACI.
    pub account: Option<String>,
    /// Told the account that was picked or linked, to be remembered.
    pub on_account_selected: Option<AccountListener>,
    pub values: Rc<dyn Values>,
    pub thumbnailer: Option<Thumbnailer>,
}

impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Options")
    }
}

/// What every connection shares.
pub(crate) struct Env {
    pub runtime: Runtime,
    pub transport: Rc<dyn Transport>,
    pub options: Options,
    pub events: Emitter<Event>,
    pub status: Cell<ConnectionStatus>,
    pub features: Cell<Features>,
    pub preferred: RefCell<Option<String>>,
    /// Numbers the catch-ups, across connections.
    pub catch_up: Cell<u64>,
    /// The last version given to our own picture.
    pub avatar_version: Cell<i64>,
}

impl Env {
    pub fn set_status(&self, status: ConnectionStatus) {
        if self.status.replace(status) != status {
            self.events.emit(&Event::Status(status));
        }
    }

    pub fn set_features(&self, features: Features) {
        if self.features.replace(features) != features {
            self.events.emit(&Event::FeaturesChanged);
        }
    }

    pub fn prefer(&self, account: &str) {
        self.preferred.replace(Some(account.to_owned()));
        if let Some(told) = &self.options.on_account_selected {
            told(account);
        }
    }

    /// The name an account goes by here: its own id, unless what is stored for it is under its
    /// phone number.
    pub fn name_for(&self, id: Option<&str>, number: Option<&str>) -> String {
        let brought_over = self.options.values.get(BROUGHT_OVER_KEY);
        let preferred = self.preferred.borrow();
        let is_known_as = |number: &&str| {
            preferred.as_deref() == Some(number) || brought_over.as_deref() == Some(number)
        };
        let known = number.filter(is_known_as);
        known.or(id).or(number).unwrap_or_default().to_owned()
    }

    /// A call that takes no account.
    pub async fn call(&self, what: Call<'_>) -> Result<Value> {
        rpc::call(&self.runtime, &*self.transport, None, what).await
    }

    /// Whether the server is known to refuse the account in use. Unknown is no.
    pub async fn is_refused(&self) -> bool {
        let account = self.preferred.borrow().clone();
        let (Some(account), Some(relink)) = (account, self.transport.relink()) else {
            return false;
        };
        relink.refused(&account).await.unwrap_or_else(|error| {
            log::debug!("asking whether the account is refused failed: {error}");
            false
        })
    }
}

/// What it can do whatever signal-cli's version.
fn base_features() -> Features {
    [
        Feature::History,
        Feature::HistoryArchive,
        Feature::Pins,
        Feature::Polls,
        Feature::AdminDelete,
        Feature::ConversationSettings,
        Feature::Groups,
        Feature::Lookup,
        Feature::MessageRequests,
        Feature::Blocking,
        Feature::SafetyNumbers,
        Feature::Attachments,
        Feature::Avatars,
        Feature::Stickers,
        Feature::StickerImages,
        Feature::Profile,
        Feature::PhonePrivacyUpdate,
        Feature::ContactSync,
        Feature::DeviceLinking,
    ]
    .into_iter()
    .collect()
}

pub(crate) fn account_refused() -> Error {
    failure(
        ErrorKind::AccountRefused,
        "Signal no longer accepts this computer. It may have been removed from your linked devices.",
    )
}

type Connecting = LocalBoxFuture<'static, Result<()>>;

pub(crate) struct Inner {
    pub env: Rc<Env>,
    pub session: RefCell<Option<Rc<Session>>>,
    /// Weak: when every caller gives up, the attempt is dropped and nothing of it runs on.
    connecting: RefCell<Option<WeakShared<Connecting>>>,
}

impl Inner {
    fn end_session(&self) {
        let session = self.session.take();
        if let Some(session) = session {
            session.close();
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.end_session();
    }
}

/// Puts back what a connect that failed or was given up on had set.
struct Attempt {
    inner: Rc<Inner>,
    done: bool,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.inner.end_session();
        self.inner.env.set_features(base_features());
        if self.inner.env.status.get() != ConnectionStatus::Error {
            self.inner.env.set_status(ConnectionStatus::Offline);
        }
    }
}

/// signal-cli as a [`snowdrop_core::backend::ChatBackend`].
#[derive(Clone)]
pub struct SignalCliBackend(pub(crate) Rc<Inner>);

impl fmt::Debug for SignalCliBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SignalCliBackend({:?})", self.0.env.status.get())
    }
}

impl SignalCliBackend {
    pub fn new(runtime: Runtime, transport: Rc<dyn Transport>, options: Options) -> Self {
        let preferred = options.account.clone();
        Self(Rc::new(Inner {
            env: Rc::new(Env {
                runtime,
                transport,
                options,
                events: Emitter::default(),
                status: Cell::new(ConnectionStatus::Offline),
                features: Cell::new(base_features()),
                preferred: RefCell::new(preferred),
                catch_up: Cell::new(0),
                avatar_version: Cell::new(0),
            }),
            session: RefCell::default(),
            connecting: RefCell::default(),
        }))
    }

    /// The connection, for what needs an account.
    pub(crate) fn session(&self) -> Result<Rc<Session>> {
        self.0.session.borrow().clone().ok_or_else(|| {
            failure(
                ErrorKind::NoAccount,
                "Not connected to a signal-cli account",
            )
        })
    }

    fn attempt(&self) -> Option<Shared<Connecting>> {
        self.0.connecting.borrow().as_ref()?.upgrade()
    }

    pub(crate) async fn connect_shared(&self) -> Result<()> {
        // One that has ended is not joined.
        let running = self.attempt().filter(|a| a.peek().is_none());
        let attempt = running.unwrap_or_else(|| {
            let attempt = connect(Rc::clone(&self.0)).boxed_local().shared();
            self.0.connecting.replace(attempt.downgrade());
            attempt
        });
        attempt.await
    }

    pub(crate) async fn disconnect_now(&self) {
        if let Some(attempt) = self.attempt() {
            // Its caller gets the failure.
            let _ = attempt.await;
        }
        self.0.end_session();
        self.0.env.set_features(base_features());
        self.0.env.set_status(ConnectionStatus::Offline);
    }
}

async fn connect(inner: Rc<Inner>) -> Result<()> {
    let session = inner.session.borrow().clone();
    // Already connected, or the stream waits for its next try: "Retry" skips the wait.
    if let Some(session) = session
        && session.reconnect_now()
    {
        return Ok(());
    }
    inner.end_session();
    let env = Rc::clone(&inner.env);
    env.set_status(ConnectionStatus::Connecting);
    let mut attempt = Attempt {
        inner: Rc::clone(&inner),
        done: false,
    };
    match open(&inner).await {
        Ok(()) => {
            attempt.done = true;
            Ok(())
        }
        Err(error) => {
            inner.end_session();
            let refused = env.is_refused().await;
            env.set_status(ConnectionStatus::Error);
            Err(if refused { account_refused() } else { error })
        }
    }
}

async fn open(inner: &Rc<Inner>) -> Result<()> {
    let env = &inner.env;
    env.transport.check().await?;
    // `version` never fails a connect: without it, what it gates is not offered.
    let reply = env.call(Call::new("version", Params::new())).await;
    let version = reply
        .ok()
        .and_then(|reply| wire::version(&reply))
        .and_then(|v| v.version);
    let version = version.as_deref();
    let mut features = base_features().and(features_for_version(version));
    if !env.transport.delivers_notifications() {
        // A build that says when it has caught up cannot be waited on over this transport.
        features = features
            .without(Feature::CatchingUpSignal)
            .without(Feature::OrderedCatchingUp);
    }
    env.set_features(features);
    let account = discover(env).await?;
    let session = Session::new(
        Rc::clone(env),
        &account,
        supports_history_sticker_pack(version),
    );
    inner.session.replace(Some(Rc::clone(&session)));
    // The stream first: nothing sent to us while the directory loads is missed.
    session.open_stream();
    session.load_groups(true).await?;
    session.load_contacts_behind(true);
    session.back_off_groups();
    session.watch_for_refusal();
    Ok(())
}

pub(crate) struct Account {
    pub number: Option<String>,
    pub aci: Option<String>,
    /// The daemon serves several, so calls name theirs.
    pub multi: bool,
}

fn usable(list: &Value, preferred: Option<&str>) -> Option<Account> {
    let mut found = wire::accounts(list)
        .into_iter()
        .map(|a| Account {
            number: a.number.filter(|n| !n.is_empty()),
            aci: a.aci.filter(|a| !a.is_empty()),
            multi: true,
        })
        .filter(|a| a.number.is_some() || a.aci.is_some())
        .peekable();
    let first = found.peek().map(|a| (a.number.clone(), a.aci.clone()));
    let wanted = found.find(|a| {
        preferred.is_some_and(|p| a.number.as_deref() == Some(p) || a.aci.as_deref() == Some(p))
    });
    wanted.or_else(|| {
        first.map(|(number, aci)| Account {
            number,
            aci,
            multi: true,
        })
    })
}

async fn list_accounts(env: &Env) -> Result<Value> {
    let list = env.call(Call::new("listAccounts", Params::new())).await?;
    if list.is_array() {
        Ok(list)
    } else {
        Err(rpc::invalid_response("listAccounts", false))
    }
}

async fn discover(env: &Env) -> Result<Account> {
    let preferred = env.preferred.borrow().clone().filter(|p| !p.is_empty());
    let mut list = match list_accounts(env).await {
        Ok(list) => list,
        // Started for one account, the daemon does not list them.
        Err(error) if error.kind == ErrorKind::MethodNotFound => {
            let Some(account) = preferred else {
                return Err(failure(
                    ErrorKind::AccountRequired,
                    "This signal-cli daemon serves a single account (started with -a). \
                     Enter that phone number (or ACI) in Snowdrop to continue.",
                ));
            };
            let aci = is_uuid(&account);
            return Ok(Account {
                number: (!aci).then(|| account.clone()),
                aci: aci.then_some(account),
                multi: false,
            });
        }
        Err(error) => return Err(error),
    };
    let mut delays = ACCOUNT_RETRY_SECS.iter();
    loop {
        if let Some(account) = usable(&list, preferred.as_deref()) {
            return Ok(account);
        }
        if preferred.is_none() {
            return Err(failure(
                ErrorKind::NoAccount,
                "signal-cli has no account yet. Link this device to your phone to continue.",
            ));
        }
        if env.is_refused().await {
            return Err(account_refused());
        }
        let Some(&delay) = delays.next() else {
            return Err(failure(
                ErrorKind::AccountUnavailable,
                "signal-cli couldn't load the linked account. This is usually transient; \
                 Snowdrop will keep retrying.",
            ));
        };
        env.runtime.sleep(Duration::from_secs(delay)).await;
        if let Err(error) = env.transport.restart().await {
            log::debug!("restarting signal-cli failed: {error}");
        }
        list = list_accounts(env).await.unwrap_or_else(|_| json!([]));
    }
}
