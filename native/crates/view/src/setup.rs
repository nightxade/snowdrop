//! What there is to do before there are chats: to choose what to connect to, and to give that what
//! it needs.

use std::fmt;
use std::path::Path;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::failures::of_connection;
use snowdrop_core::error::Error;
use snowdrop_core::signal_cli::{Received, SignalCliCare};
use snowdrop_core::stores::session::Phase;
use snowdrop_core::{Store, Subscription};
use snowdrop_domain::text::trim;

const SIGNAL_CLI: &str = "signal-cli";
const DEMO: &str = "mock";

/// What the window shows in place of the chats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setup {
    /// Nothing was chosen yet.
    Welcome,
    /// signal-cli has no account.
    Link,
    /// signal-cli was started for one account, and does not say which.
    Account,
    /// There is no signal-cli yet.
    Download,
    /// The user said where signal-cli is, and it is not there. Why, if that is known.
    Missing(Option<String>),
    /// Signal refused the account, and the user links it again.
    Relink,
}

impl Setup {
    /// None: the chats.
    pub fn of(app: &Snowdrop) -> Option<Self> {
        let backend = app.app().backend.kind();
        let settings = app.stores.settings.get();
        let ui = app.stores.ui.get();
        // Signing out forgets the choice before it is done.
        let chosen = if ui.signing_out() {
            Some(backend)
        } else {
            settings.connection.backend.as_deref()
        };
        let Some(chosen) = chosen else {
            return Some(Self::Welcome);
        };
        if chosen == backend && backend == SIGNAL_CLI {
            let session = app.stores.session.get();
            match session.phase() {
                Phase::NeedsLink => return Some(Self::Link),
                Phase::NeedsAccount => return Some(Self::Account),
                Phase::NotInstalled => {
                    let path = &settings.connection.desktop.binary_path;
                    let can_download = trim(path).is_empty() && app.signal_cli.is_some();
                    return Some(if can_download {
                        Self::Download
                    } else {
                        Self::Missing(session.error().map(of_connection))
                    });
                }
                _ => {}
            }
        }
        ui.relinking().then_some(Self::Relink)
    }

    /// Calls `changed` whenever the answer may be another one.
    pub fn on_change(app: &Snowdrop, changed: impl Fn() + Clone + 'static) -> [Subscription; 3] {
        let stores = &app.stores;
        [
            stores.settings.subscribe(changed.clone()),
            stores.session.subscribe(changed.clone()),
            stores.ui.subscribe(changed),
        ]
    }
}

/// Whether the app can connect, or has to be told to what first.
pub fn is_chosen(app: &Snowdrop) -> bool {
    app.stores.settings.get().connection.backend.is_some()
}

/// What to do for a choice to come into force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// What was chosen is there already: `app.start()`.
    Start,
    /// The app is opened anew for it.
    StartOver,
}

/// Saves the change first, since the app may start over.
async fn save(app: &Rc<Snowdrop>) -> Result<(), String> {
    app.persist()
        .await
        .map_err(|error: Error| of_connection(&error))
}

async fn choose(app: Rc<Snowdrop>, kind: &'static str) -> Result<Next, String> {
    let settings = &app.stores.settings;
    settings.update(|settings| settings.connection.backend = Some(kind.to_owned()));
    save(&app).await?;
    Ok(if app.app().backend.kind() == kind {
        Next::Start
    } else {
        Next::StartOver
    })
}

pub fn use_signal(app: &Rc<Snowdrop>) -> impl Future<Output = Result<Next, String>> + use<> {
    choose(Rc::clone(app), SIGNAL_CLI)
}

pub fn use_demo(app: &Rc<Snowdrop>) -> impl Future<Output = Result<Next, String>> + use<> {
    choose(Rc::clone(app), DEMO)
}

/// What is wrong with where the user says signal-cli is.
pub fn path_problem(path: &str) -> Option<&'static str> {
    let is_whole = Path::new(trim(path)).is_absolute();
    (!is_whole).then_some("Enter the full path, starting with /.")
}

/// Uses the signal-cli that is there. The app has to start over after it.
pub fn use_program(
    app: &Rc<Snowdrop>,
    path: &str,
) -> impl Future<Output = Result<(), String>> + use<> {
    let (app, path) = (Rc::clone(app), trim(path).to_owned());
    async move {
        let settings = &app.stores.settings;
        settings.update(|settings| settings.connection.desktop.binary_path = path);
        save(&app).await
    }
}

fn is_uuid(text: &str) -> bool {
    let parts: Vec<_> = text.split('-').collect();
    let is_hex = |part: &&str| part.bytes().all(|b| b.is_ascii_hexdigit());
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(is_hex)
}

fn without_spacing(number: &str) -> String {
    let is_spacing = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | '-');
    number.chars().filter(|c| !is_spacing(*c)).collect()
}

/// What is wrong with the account the user gives.
pub fn account_problem(account: &str) -> Option<&'static str> {
    let account = trim(account);
    if account.is_empty() {
        return Some("Enter the phone number the daemon was started with.");
    }
    let number = without_spacing(account);
    let digits = number.strip_prefix('+').unwrap_or_default();
    let is_number = (7..=15).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    (!is_number && !is_uuid(account))
        .then_some("Use international format with a +, e.g. +44 7700 900123.")
}

/// Says whose the signal-cli is. The app has to start over after it: the connection takes the
/// account when it is opened.
pub fn use_account(
    app: &Rc<Snowdrop>,
    account: &str,
) -> impl Future<Output = Result<(), String>> + use<> {
    let account = trim(account);
    let account = if is_uuid(account) {
        account.to_lowercase()
    } else {
        without_spacing(account)
    };
    let app = Rc::clone(app);
    async move {
        let settings = &app.stores.settings;
        settings.update(|settings| settings.connection.account = Some(account));
        save(&app).await
    }
}

/// Back to the choice.
pub fn go_back(app: &Rc<Snowdrop>) -> impl Future<Output = Result<(), String>> + use<> {
    let app = Rc::clone(app);
    async move {
        let settings = &app.stores.settings;
        settings.update(|settings| settings.connection.backend = None);
        save(&app).await
    }
}

/// How far signal-cli is on its way here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arriving {
    NotYet,
    Downloading(Received),
    /// It is there, and the app connects through it.
    Starting,
    Failed {
        why: String,
        /// More of it, if there is any.
        detail: Option<String>,
    },
}

/// Gets signal-cli and connects through it. Cheap to clone.
#[derive(Clone)]
pub struct Download {
    app: Rc<Snowdrop>,
    care: Rc<dyn SignalCliCare>,
    pub now: Store<Arriving>,
}

impl fmt::Debug for Download {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Download")
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", ((bytes + 500_000) / 1_000_000).max(1))
}

/// "25 MB of 100 MB"
pub fn how_far(received: Received) -> String {
    let there = megabytes(received.bytes);
    match received.total {
        Some(total) => format!("{there} of {}", megabytes(total)),
        None => there,
    }
}

impl Download {
    /// None where the app can't.
    pub fn of(app: &Rc<Snowdrop>) -> Option<Self> {
        Some(Self {
            app: Rc::clone(app),
            care: Rc::clone(app.signal_cli.as_ref()?),
            now: Store::new(Arriving::NotYet),
        })
    }

    pub fn about(&self) -> String {
        let release = self.care.release().ok();
        let what = release.as_ref().map_or_else(
            || "it".to_owned(),
            |release| format!("signal-cli {}", release.version),
        );
        let from = release.as_ref().map_or("github.com/AsamK/signal-cli", |r| {
            let project = r.project.strip_prefix("https://");
            project.unwrap_or(&r.project)
        });
        let size = release.as_ref().and_then(|release| release.size);
        let size = size.map_or_else(|| "~123 MB".to_owned(), megabytes);
        format!(
            "Snowdrop talks to Signal through signal-cli, an independent, open-source program. It \
             isn’t included in Snowdrop itself — the app stays small, and signal-cli always comes \
             straight from its own authors — so the first time, Snowdrop downloads {what} from \
             {from} (about {size}). It only runs on this computer, as a separate program Snowdrop \
             starts and stops for you."
        )
    }

    pub fn start(&self) {
        let is_free = matches!(*self.now.get(), Arriving::NotYet | Arriving::Failed { .. });
        if !is_free {
            return;
        }
        self.show(Arriving::Downloading(Received::default()));
        let this = self.clone();
        let work = async move {
            let now = this.now.clone();
            let told = Box::new(move |received| {
                now.update(|now| {
                    if matches!(now, Arriving::Downloading(_)) {
                        *now = Arriving::Downloading(received);
                    }
                });
            });
            if let Err(error) = this.care.install(told).await {
                return this.fail(&error);
            }
            this.show(Arriving::Starting);
            // It mostly fails because there is no account yet, and then another screen comes.
            if let Err(error) = this.app.start().await {
                this.fail(&error);
            }
        };
        self.app.app().runtime.spawn(work).detach();
    }

    fn fail(&self, error: &Error) {
        log::warn!("signal-cli is not ready: {:?}", error.kind);
        let why = of_connection(error);
        let detail = Some(error.detail.clone()).filter(|more| !more.is_empty() && *more != why);
        self.show(Arriving::Failed { why, detail });
    }

    fn show(&self, now: Arriving) {
        self.now.update(|shown| *shown = now);
    }

    /// The download then ends as one that failed.
    pub fn cancel(&self) {
        self.care.cancel_install();
    }
}
