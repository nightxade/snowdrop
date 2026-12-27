//! What is kept on this computer, and taking some of it away or along.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use futures_util::future::LocalBoxFuture;
use snowdrop_app::Snowdrop;
use snowdrop_app::failures::{FALLBACK, of_call};
use snowdrop_core::Store;
use snowdrop_core::backend::Media;
use snowdrop_core::computer::DiskUse;
use snowdrop_core::error::{Error, Result};
use snowdrop_core::runtime::Task;
use snowdrop_core::services::history_export::{Exported, export_history};
use snowdrop_core::storage::Secret;
use snowdrop_core::stores::session::HistoryImport;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_domain::attachments::format_space;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::numbers::Numbers;
use snowdrop_history::Usage;

const DAY: Millis = 24 * 60 * 60 * 1000;
const NO_LOG: &str = "No log lines yet.";

fn words(error: &Error) -> String {
    of_call(error, FALLBACK)
}

/// A number that can't be told, or not yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measured<T> {
    #[default]
    NotYet,
    Never,
    Is(T),
}

impl<T> Measured<T> {
    fn of<E>(result: Result<T, E>) -> Self {
        result.map_or(Self::Never, Self::Is)
    }
}

/// How full the disk is.
pub fn disk_words(disk: Measured<DiskUse>) -> String {
    match disk {
        Measured::NotYet => "Measuring…".to_owned(),
        Measured::Never => "Storage use isn’t available here.".to_owned(),
        Measured::Is(DiskUse { used, available }) => format!(
            "{} of about {} available to Snowdrop on this computer.",
            format_space(used),
            format_space(available)
        ),
    }
}

/// Asks how full the disk is.
pub fn disk_use(app: &Snowdrop) -> impl Future<Output = Measured<DiskUse>> + use<> {
    let computer = app.computer.clone();
    async move {
        match computer {
            Some(computer) => Measured::of(computer.disk_use().await),
            None => Measured::Never,
        }
    }
}

/// The last lines of the log, to paste somewhere.
pub fn recent_log(app: &Snowdrop) -> impl Future<Output = Result<String>> + use<> {
    let computer = app.computer.clone();
    async move {
        let log = match computer {
            Some(computer) => computer.recent_log().await?,
            None => String::new(),
        };
        Ok(if log.is_empty() {
            NO_LOG.to_owned()
        } else {
            log
        })
    }
}

/// Which photos to go through, by when they were sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Age {
    Month,
    #[default]
    Quarter,
    Year,
    All,
}

impl Age {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Month, "Older than 30 days"),
        (Self::Quarter, "Older than 90 days"),
        (Self::Year, "Older than a year"),
        (Self::All, "All of them"),
    ];

    const fn days(self) -> Option<Millis> {
        match self {
            Self::Month => Some(30),
            Self::Quarter => Some(90),
            Self::Year => Some(365),
            Self::All => None,
        }
    }

    const fn when(self) -> &'static str {
        match self {
            Self::Month => "more than 30 days ago",
            Self::Quarter => "more than 90 days ago",
            Self::Year => "more than a year ago",
            Self::All => "at any time",
        }
    }

    const fn none(self) -> &'static str {
        match self {
            Self::Month => "None older than 30 days.",
            Self::Quarter => "None older than 90 days.",
            Self::Year => "None older than a year.",
            Self::All => "There are none to free up.",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Idle,
    /// With the percent of the messages it went through.
    Checking(u8),
    /// It found these, and the user is asked.
    Asking(Usage),
    Freeing(u8),
}

impl Step {
    pub const fn percent(self) -> Option<u8> {
        match self {
            Self::Checking(percent) | Self::Freeing(percent) => Some(percent),
            Self::Idle | Self::Asking(_) => None,
        }
    }

    pub const fn button(self) -> &'static str {
        match self {
            Self::Checking(_) => "Checking…",
            Self::Freeing(_) => "Freeing…",
            Self::Idle | Self::Asking(_) => "Free up…",
        }
    }
}

/// The full-quality copies of the photos the user sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Photos {
    pub usage: Measured<Usage>,
    pub age: Age,
    pub step: Step,
    /// How it went, or why it did not.
    pub result: Option<Result<String, String>>,
}

impl Photos {
    pub fn about(&self) -> String {
        match self.usage {
            Measured::NotYet => "Measuring…".to_owned(),
            Measured::Never => "Not available here.".to_owned(),
            Measured::Is(Usage { photos: 0, .. }) => "None".to_owned(),
            Measured::Is(Usage { bytes, .. }) => format_space(bytes),
        }
    }

    fn is_none(&self) -> bool {
        matches!(self.usage, Measured::Is(Usage { photos: 0, .. }))
    }

    pub fn can_choose(&self) -> bool {
        self.step.percent().is_none() && !self.is_none()
    }

    pub fn can_start(&self) -> bool {
        self.can_choose() && self.usage != Measured::NotYet
    }

    /// What is asked before they go: a title and what it means.
    pub fn question(&self, found: Usage, numbers: &Numbers) -> (String, String) {
        let title = format!("Free up {}?", format_space(found.bytes));
        let body = format!(
            "This removes the full-quality copies of {} you sent {}. They will show at preview \
             quality from now on, everywhere in Snowdrop. It can't be undone.",
            photos(found.photos, numbers),
            self.age.when()
        );
        (title, body)
    }
}

fn photos(count: u64, numbers: &Numbers) -> String {
    numbers.count(usize::try_from(count).unwrap_or(usize::MAX), "photo")
}

/// Goes through the sent photos as long as it is there: with the page it stops, and what was
/// freed by then stays freed.
pub struct SentPhotos {
    app: Rc<Snowdrop>,
    numbers: Rc<Numbers>,
    pub now: Store<Photos>,
    work: RefCell<Option<Task>>,
}

impl fmt::Debug for SentPhotos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentPhotos").finish_non_exhaustive()
    }
}

impl SentPhotos {
    pub fn new(app: &Rc<Snowdrop>, numbers: &Rc<Numbers>) -> Rc<Self> {
        let this = Rc::new(Self {
            app: Rc::clone(app),
            numbers: Rc::clone(numbers),
            now: Store::default(),
            work: RefCell::default(),
        });
        let measured = this.measure();
        this.run(measured);
        this
    }

    fn run(&self, work: impl Future<Output = ()> + 'static) {
        let task = self.app.app().runtime.spawn(work);
        self.work.replace(Some(task));
    }

    fn measure(&self) -> impl Future<Output = ()> + use<> {
        let usage = self.app.sent_originals_usage(None, |_| ());
        let now = self.now.clone();
        async move {
            let usage = Measured::of(usage.await);
            now.update(|photos| photos.usage = usage);
        }
    }

    fn older_than(&self) -> Option<Millis> {
        let days = self.now.get().age.days()?;
        Some(self.app.app().runtime.now() - days * DAY)
    }

    pub fn choose(&self, age: Age) {
        self.now.update(|photos| {
            photos.age = age;
            photos.result = None;
        });
    }

    fn step(&self, step: fn(u8) -> Step) -> impl FnMut(u8) + 'static {
        let now = self.now.clone();
        now.update(|photos| photos.step = step(0));
        move |percent| now.update(|photos| photos.step = step(percent))
    }

    /// Looks for them. If there are some the step after is [`Step::Asking`].
    pub fn start(self: &Rc<Self>) {
        if !self.now.get().can_start() {
            return;
        }
        self.now.update(|photos| photos.result = None);
        let older_than = self.older_than();
        let found = self
            .app
            .sent_originals_usage(older_than, self.step(Step::Checking));
        let now = self.now.clone();
        self.run(async move {
            let found = found.await;
            now.update(|photos| match found {
                Ok(Usage { photos: 0, .. }) => {
                    photos.step = Step::Idle;
                    photos.result = Some(Ok(photos.age.none().to_owned()));
                }
                Ok(found) => photos.step = Step::Asking(found),
                Err(error) => {
                    photos.step = Step::Idle;
                    photos.result = Some(Err(failed(&error)));
                }
            });
        });
    }

    pub fn cancel(&self) {
        self.now.update(|photos| {
            if matches!(photos.step, Step::Asking(_)) {
                photos.step = Step::Idle;
            }
        });
    }

    /// The user agreed.
    pub fn free(self: &Rc<Self>) {
        let older_than = self.older_than();
        let on_progress = self.step(Step::Freeing);
        let app = Rc::clone(&self.app);
        let this: Weak<Self> = Rc::downgrade(self);
        self.run(async move {
            let dropped = app.drop_sent_originals(older_than, on_progress).await;
            let Some(this) = this.upgrade() else { return };
            let result = match dropped.map(|dropped| dropped.usage) {
                Ok(Usage { photos: 0, .. }) => Ok("Nothing was left to free up.".to_owned()),
                Ok(Usage {
                    photos: count,
                    bytes,
                }) => Ok(format!(
                    "Freed {} from {}.",
                    format_space(bytes),
                    photos(count, &this.numbers)
                )),
                Err(error) => Err(failed(&error)),
            };
            this.now.update(|photos| {
                photos.step = Step::Idle;
                photos.result = Some(result);
            });
            let measured = this.measure();
            drop(this);
            measured.await;
        });
    }
}

fn failed(error: &Error) -> String {
    format!("Couldn’t free up space: {}", words(error))
}

/// Writes a file of this name to where the user keeps what they save. Says why if it can't.
pub type SaveFile = Rc<dyn Fn(String, Media) -> LocalBoxFuture<'static, Result<(), String>>>;

/// Exports the history. It goes on, and ends with a toast, also when the page is left.
/// `doing` hears how far it is, and `None` at the end.
pub fn export(
    app: &Rc<Snowdrop>,
    numbers: &Rc<Numbers>,
    save: SaveFile,
    passphrase: Option<Secret>,
    doing: Store<Option<String>>,
) {
    doing.update(|doing| *doing = Some("Preparing…".to_owned()));
    let (told, numbers) = (Rc::clone(app), Rc::clone(numbers));
    let read = doing.clone();
    let exported = export_history(app.app(), Vec::new(), move |done, total| {
        let how_far = format!("Reading {done} of {total} conversations…");
        read.update(|doing| *doing = Some(how_far));
    });
    let sealing = doing.clone();
    let work = async move {
        let done = async {
            let exported = exported.await.map_err(|error| words(&error))?;
            let messages = exported.messages;
            let (name, media) = file_of(&told, exported, passphrase, &sealing).await?;
            save(name, media).await?;
            Ok::<_, String>(messages)
        };
        match done.await {
            Ok(count) => {
                let count = numbers.number(count);
                told.tell(ToastKind::Success, format!("Exported {count} messages"));
            }
            Err(why) => told.tell(ToastKind::Error, format!("Export failed: {why}")),
        }
        doing.update(|doing| *doing = None);
    };
    app.app().runtime.spawn(work).detach();
}

async fn file_of(
    app: &Snowdrop,
    exported: Exported<Vec<u8>>,
    passphrase: Option<Secret>,
    doing: &Store<Option<String>>,
) -> Result<(String, Media), String> {
    let Exported { out, day, .. } = exported;
    let media = |content_type: &str, bytes: Vec<u8>| Media {
        content_type: content_type.to_owned(),
        bytes: bytes.into(),
    };
    let Some(passphrase) = passphrase else {
        let name = format!("snowdrop-history-{day}.json");
        return Ok((name, media("application/json", out)));
    };
    doing.update(|doing| *doing = Some("Encrypting…".to_owned()));
    // It is never written in the open instead.
    let storage = app.storage.as_ref().ok_or(FALLBACK)?;
    let sealed = storage.seal_export(passphrase, out).await;
    let sealed = sealed.map_err(|error| words(&error))?;
    let name = format!("snowdrop-history-{day}.snowdrop-export");
    Ok((name, media("application/octet-stream", sealed)))
}

/// What there is to say about the import of the history the phone handed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub about: String,
    pub percent: Option<u8>,
    pub can_retry: bool,
}

pub fn import(import: &HistoryImport, numbers: &Numbers) -> Option<Import> {
    let (about, percent, can_retry) = match import {
        HistoryImport::Idle => return None,
        HistoryImport::Importing { percent, .. } => (
            format!("Importing your phone's message history into search — {percent}% so far."),
            Some(*percent),
            false,
        ),
        HistoryImport::Done { imported } => (
            format!(
                "Finished importing your phone's message history ({} messages).",
                numbers.number(usize::try_from(*imported).unwrap_or(usize::MAX))
            ),
            None,
            false,
        ),
        HistoryImport::Failed { error, .. } => (
            of_call(error, "Importing your phone's message history failed."),
            None,
            true,
        ),
    };
    Some(Import {
        about,
        percent,
        can_retry,
    })
}

/// Deletes every message kept here. The app has to start over after it.
pub fn clear(app: &Rc<Snowdrop>) -> impl Future<Output = Result<(), String>> + use<> {
    let app = Rc::clone(app);
    async move {
        let done = async {
            app.clear_history().await?;
            app.persist().await
        };
        let failed = |error: Error| format!("Couldn’t clear the history: {}", words(&error));
        done.await.map_err(failed)
    }
}

/// The look and the customisations go back to how they came.
pub fn reset(app: &Rc<Snowdrop>) -> impl Future<Output = Result<(), String>> + use<> {
    let app = Rc::clone(app);
    async move {
        app.stores.settings.update(Settings::reset);
        let kept = app.persist().await;
        kept.map_err(|error| format!("Couldn’t reload: {}", words(&error)))
    }
}
