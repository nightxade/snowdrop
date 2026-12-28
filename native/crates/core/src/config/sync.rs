//! Keeps the settings and the config files in step.
//!
//! - Edits made outside apply at once. A bad file keeps its last good values, and the user is told
//!   which file it is, once writes to it have settled.
//! - Changes in the app are written after a pause. If a file has changed since it was read, that
//!   change is taken in first and the user's own is laid over it, so neither is lost.
//! - The theme is a name in `config.json`. While its file is missing Dusk is shown, but the name
//!   stays in the file: the theme is back when its file is.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use snowdrop_theme::custom::{CustomTheme, parse_theme_json};
use snowdrop_theme::sanitize::sanitize_user_css;
use snowdrop_theme::{DEFAULT_THEME_ID, builtin_themes};

use super::file::{Extra, Sections, parse, serialise};
use super::{ConfigFile, ConfigFiles, ConfigPath, ConfigSnapshot, WriteOutcome};
use crate::emitter::Subscription;
use crate::error::Result;
use crate::runtime::{Runtime, Timer};
use crate::services::queue::Queue;
use crate::store::Store;
use crate::stores::settings::{PluginEntry, Settings};

/// How long a burst of changes in the app waits before it is written.
const PAUSE: Duration = Duration::from_millis(150);

/// How long after the last change outside a bad or missing file counts as really bad or missing:
/// a tool may be halfway through replacing it.
const SETTLE: Duration = Duration::from_millis(750);

/// How often a write is tried again when the file changes under it.
const ATTEMPTS: usize = 4;

/// What is known of the files, and what to tell the user of them.
struct State {
    /// Each file as last read or written; what a write must still find.
    files: HashMap<ConfigPath, ConfigFile>,
    /// The settings as the files have them.
    synced: Sections,
    synced_css: String,
    extra: Extra,
    /// The theme each file gave, by file name.
    themes: IndexMap<String, CustomTheme>,
    /// The theme `config.json` names.
    wanted: String,
    /// The theme in the settings: Dusk while the wanted one is missing.
    shown: String,
    /// The missing theme the user was told of.
    missing: Option<String>,
    /// Files of the wanted theme that are gone, their theme still kept.
    vanished: BTreeSet<String>,
    /// Problems to tell the user of if they are still there once writes have settled.
    waiting: IndexMap<ConfigPath, String>,
    /// What the user was told of a file, until it is fine again.
    told: HashMap<ConfigPath, String>,
    noted: HashSet<String>,
    /// To be told as soon as this is let go of.
    notices: Vec<String>,
    unsettled: bool,
}

fn is_there(id: &str, custom: &[CustomTheme]) -> bool {
    builtin_themes().iter().any(|t| t.id == id) || custom.iter().any(|t| t.id == id)
}

/// The settings as `config.json` is to have them: with the theme it names, not the one shown.
fn view(settings: &Settings, wanted: &str) -> Sections {
    let mut sections = Sections::from(settings);
    wanted.clone_into(&mut sections.appearance.theme_id);
    sections
}

fn put_sections(settings: &mut Settings, sections: Sections) {
    settings.appearance = sections.appearance;
    settings.notifications = sections.notifications;
    settings.behaviour = sections.behaviour;
    settings.keybinds = sections.keybinds;
    let mut enabled = sections.plugin_enabled;
    settings.plugins.retain(|id, entry| {
        entry.enabled = enabled.shift_remove(id);
        entry.enabled.is_some() || !entry.settings.is_empty()
    });
    for (id, on) in enabled {
        let entry = PluginEntry {
            enabled: Some(on),
            ..PluginEntry::default()
        };
        settings.plugins.insert(id, entry);
    }
}

/// What the files do not have yet.
#[derive(Clone, Copy)]
struct Unsaved {
    config: bool,
    css: bool,
    themes: bool,
}

impl Unsaved {
    fn any(self) -> bool {
        self.config || self.css || self.themes
    }
}

impl State {
    fn new(settings: &Settings) -> Self {
        let shown = settings.appearance.theme_id.clone();
        Self {
            files: HashMap::new(),
            synced: Sections::from(settings),
            synced_css: settings.custom_css.clone(),
            extra: Extra::default(),
            themes: IndexMap::new(),
            wanted: shown.clone(),
            shown,
            missing: None,
            vanished: BTreeSet::new(),
            waiting: IndexMap::new(),
            told: HashMap::new(),
            noted: HashSet::new(),
            notices: Vec::new(),
            unsettled: false,
        }
    }

    // From the files

    /// Remembers the file; `false` if it is as it was.
    fn is_news(&mut self, path: &ConfigPath, file: &ConfigFile) -> bool {
        let before = self.files.insert(path.clone(), file.clone());
        before.is_none_or(|b| (&b.raw, &b.error) != (&file.raw, &file.error))
    }

    fn tell(&mut self, path: &ConfigPath, message: String) {
        if self.told.get(path) != Some(&message) {
            self.told.insert(path.clone(), message.clone());
            self.notices.push(message);
        }
    }

    /// The file is bad, which may just be a write that has not finished.
    fn tell_later(&mut self, path: &ConfigPath, message: String) {
        if self.told.get(path) != Some(&message) {
            self.waiting.insert(path.clone(), message);
            self.unsettled = true;
        }
    }

    fn is_fine(&mut self, path: &ConfigPath) {
        self.told.remove(path);
        self.waiting.shift_remove(path);
    }

    fn take_all(&mut self, all: &ConfigSnapshot, settings: &mut Settings) {
        self.take_config(&all.config, settings);
        self.take_css(&all.css, settings);
        self.take_themes(all, settings);
        self.choose_theme(settings);
    }

    fn take_config(&mut self, file: &ConfigFile, settings: &mut Settings) {
        let path = ConfigPath::Config;
        if !self.is_news(&path, file) {
            return;
        }
        let read = match (&file.error, &file.text) {
            (Some(error), _) => Err(error.clone()),
            (None, None) => return,
            (None, Some(text)) => parse(text).map_err(|error| error.to_string()),
        };
        let parsed = match read {
            Ok(parsed) => parsed,
            Err(why) => {
                let message = format!("{path} {why}. Snowdrop keeps its last good settings.");
                self.tell_later(&path, message);
                return;
            }
        };
        self.is_fine(&path);
        for note in parsed.notes {
            if self.noted.insert(note.clone()) {
                self.notices.push(format!("{path}: {note}"));
            }
        }
        self.extra = parsed.extra;
        // What the user just changed and is not written yet stays.
        let ours = view(settings, &self.wanted);
        let mut merged = parsed.sections.with_changes(&self.synced, &ours);
        self.synced = parsed.sections;
        self.wanted.clone_from(&merged.appearance.theme_id);
        merged.appearance.theme_id.clone_from(&self.shown);
        put_sections(settings, merged);
    }

    fn take_css(&mut self, file: &ConfigFile, settings: &mut Settings) {
        let path = ConfigPath::Css;
        if !self.is_news(&path, file) {
            return;
        }
        if let Some(error) = &file.error {
            let message = format!("{path} {error}. Snowdrop keeps its last good CSS.");
            self.tell_later(&path, message);
            return;
        }
        self.is_fine(&path);
        let clean = sanitize_user_css(file.text.as_deref().unwrap_or_default()).css;
        self.synced_css.clone_from(&clean);
        settings.custom_css = clean;
    }

    fn take_themes(&mut self, all: &ConfigSnapshot, settings: &mut Settings) {
        let names = all.themes.keys().chain(self.themes.keys()).cloned();
        for name in names.collect::<BTreeSet<_>>() {
            match all.themes.get(&name) {
                Some(file) => self.take_theme(&name, file, &mut settings.custom_themes),
                None => self.theme_gone(&name, &mut settings.custom_themes),
            }
        }
    }

    fn theme_gone(&mut self, name: &str, custom: &mut Vec<CustomTheme>) {
        let path = ConfigPath::Theme(name.to_owned());
        self.files.remove(&path);
        self.is_fine(&path);
        if self.themes.get(name).is_some_and(|t| t.id == self.wanted) {
            // It may be about to be replaced: it stays on screen until writes have settled.
            self.vanished.insert(name.to_owned());
            self.unsettled = true;
        } else {
            self.drop_theme(name, custom);
        }
    }

    fn drop_theme(&mut self, name: &str, custom: &mut Vec<CustomTheme>) {
        if let Some(old) = self.themes.shift_remove(name) {
            custom.retain(|t| t.id != old.id);
        }
    }

    fn take_theme(&mut self, name: &str, file: &ConfigFile, custom: &mut Vec<CustomTheme>) {
        let path = ConfigPath::Theme(name.to_owned());
        if !self.is_news(&path, file) {
            return;
        }
        if let Some(error) = &file.error {
            let message = format!("{path} {error}. Snowdrop keeps the theme it had.");
            self.tell_later(&path, message);
            return;
        }
        let Some(text) = &file.text else { return };
        let theme = match parse_theme_json(text) {
            Ok(imported) => imported.theme,
            Err(rejected) => {
                let errors = rejected.errors.iter().map(ToString::to_string);
                let errors = errors.collect::<Vec<_>>().join(" ");
                let message = format!("{path}: {errors} Snowdrop keeps the theme it had.");
                self.tell_later(&path, message);
                return;
            }
        };
        let mut others = self.themes.iter().filter(|(other, _)| *other != name);
        if let Some((other, _)) = others.find(|(_, t)| t.id == theme.id) {
            let other = ConfigPath::Theme(other.clone());
            let id = &theme.id;
            self.tell(
                &path,
                format!("{path}: the theme id \"{id}\" is already used by {other}."),
            );
            return;
        }
        self.is_fine(&path);
        self.vanished.remove(name);
        let old = self.themes.insert(name.to_owned(), theme.clone());
        // It takes the place of the one it replaces, which may have had another id.
        let replaced = old.map_or_else(|| theme.id.clone(), |old| old.id);
        if replaced != theme.id {
            custom.retain(|t| t.id != theme.id);
        }
        match custom.iter_mut().find(|t| t.id == replaced) {
            Some(place) => *place = theme,
            None => custom.push(theme),
        }
    }

    /// The theme `config.json` names. While it is not there, what is showing stays until writes
    /// have settled: a tool that writes `config.json` before the theme never flashes Dusk.
    fn choose_theme(&mut self, settings: &mut Settings) {
        let custom = &settings.custom_themes;
        if is_there(&self.wanted, custom) {
            self.missing = None;
            self.shown.clone_from(&self.wanted);
        } else {
            self.unsettled = true;
            if !is_there(&self.shown, custom) {
                DEFAULT_THEME_ID.clone_into(&mut self.shown);
            }
        }
        settings.appearance.theme_id.clone_from(&self.shown);
    }

    /// No file changed for a while: what is still wrong is really wrong.
    fn settled(&mut self, settings: &mut Settings) {
        for (path, message) in std::mem::take(&mut self.waiting) {
            self.tell(&path, message);
        }
        for name in std::mem::take(&mut self.vanished) {
            self.drop_theme(&name, &mut settings.custom_themes);
        }
        if is_there(&self.wanted, &settings.custom_themes) {
            return;
        }
        if self.missing.as_ref() != Some(&self.wanted) {
            self.missing = Some(self.wanted.clone());
            self.notices.push(format!(
                "The theme \"{}\" named in {} is not available (its file is missing or invalid). Using Dusk.",
                self.wanted,
                ConfigPath::Config
            ));
        }
        DEFAULT_THEME_ID.clone_into(&mut self.shown);
        settings.appearance.theme_id.clone_from(&self.shown);
    }

    // To the files

    fn unsaved(&self, settings: &Settings) -> Unsaved {
        let custom = &settings.custom_themes;
        let is_saved = |theme: &CustomTheme| self.themes.values().any(|t| t == theme);
        Unsaved {
            config: view(settings, &self.wanted) != self.synced,
            css: settings.custom_css != self.synced_css,
            themes: custom.len() != self.themes.len() || !custom.iter().all(is_saved),
        }
    }

    /// What a write of the file must find there.
    fn base(&self, path: &ConfigPath) -> Option<String> {
        self.files.get(path)?.raw.clone()
    }

    fn written(&mut self, path: ConfigPath, text: &str) {
        self.is_fine(&path);
        self.files.insert(path, ConfigFile::good(text));
    }

    /// The file of a theme: the one it came from, or one named after it.
    fn file_for(&self, theme: &CustomTheme) -> String {
        if let Some((name, _)) = self.themes.iter().find(|(_, t)| t.id == theme.id) {
            return name.clone();
        }
        let plain = format!("{}.json", theme.id);
        if self.base(&ConfigPath::Theme(plain.clone())).is_none() {
            plain
        } else {
            format!("{}-theme.json", theme.id)
        }
    }
}

struct Inner {
    runtime: Runtime,
    settings: Store<Settings>,
    files: Rc<dyn ConfigFiles>,
    notify: Box<dyn Fn(String)>,
    state: RefCell<State>,
    write_soon: RefCell<Option<Timer>>,
    settle: RefCell<Option<Timer>>,
    /// The user was told that a write failed, and none has worked since.
    failed: Cell<bool>,
}

/// See the module. Dropping it ends it: nothing more is read or written.
pub struct ConfigSync {
    inner: Rc<Inner>,
    writes: Rc<Queue>,
    _watching: [Subscription; 2],
}

impl fmt::Debug for ConfigSync {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigSync").finish_non_exhaustive()
    }
}

/// The settings with what the files say, for a look at them before there is anything to keep in step.
pub fn settings_in(files: &ConfigSnapshot) -> Settings {
    let mut settings = Settings::default();
    let mut state = State::new(&settings);
    state.take_all(files, &mut settings);
    settings
}

impl ConfigSync {
    /// Applies the files to the settings, which have not been read by anything yet, and keeps the
    /// two in step. `notify` tells the user of a problem with a file.
    pub fn new(
        runtime: &Runtime,
        settings: &Store<Settings>,
        files: Rc<dyn ConfigFiles>,
        notify: impl Fn(String) + 'static,
    ) -> Self {
        let state = State::new(&settings.get());
        let inner = Rc::new(Inner {
            runtime: runtime.clone(),
            settings: settings.clone(),
            files,
            notify: Box::new(notify),
            state: RefCell::new(state),
            write_soon: RefCell::default(),
            settle: RefCell::default(),
            failed: Cell::default(),
        });
        inner.take(&inner.files.read());
        let writes = Rc::new(Queue::new(runtime));
        let (reading, changing) = (Rc::downgrade(&inner), Rc::downgrade(&inner));
        let queue = Rc::downgrade(&writes);
        let changed = move || {
            if let Some(inner) = changing.upgrade() {
                inner.note_chosen_theme();
                inner.write_later(&queue);
            }
        };
        // What the settings had before the files were read may be left to write.
        changed();
        let watching = [
            inner.files.changes().subscribe(move |snapshot| {
                if let Some(inner) = reading.upgrade() {
                    inner.take(snapshot);
                }
            }),
            settings.subscribe(changed),
        ];
        Self {
            inner,
            writes,
            _watching: watching,
        }
    }

    /// Writes what waits now. Resolves once it is written, or the user has been told that it can't
    /// be.
    pub fn flush(&self) -> impl Future<Output = ()> + use<> {
        self.inner.write_soon.take();
        push(&self.inner, &self.writes);
        self.writes.idle()
    }
}

fn push(inner: &Rc<Inner>, writes: &Queue) {
    let inner = Rc::clone(inner);
    writes.push("writing the config files", async move {
        inner.write().await;
        Ok(())
    });
}

impl Inner {
    /// Changes the state and the settings together, then says what there is to say.
    fn change(self: &Rc<Self>, change: impl FnOnce(&mut State, &mut Settings)) {
        let before = self.settings.get().clone();
        let mut after = before.clone();
        let (notices, unsettled) = {
            let mut state = self.state.borrow_mut();
            change(&mut state, &mut after);
            let notices = std::mem::take(&mut state.notices);
            (notices, std::mem::take(&mut state.unsettled))
        };
        if unsettled {
            let this = Rc::downgrade(self);
            let timer = self.runtime.after(SETTLE, move || {
                if let Some(this) = this.upgrade() {
                    this.settle.take();
                    this.change(State::settled);
                }
            });
            self.settle.replace(Some(timer));
        }
        if after != before {
            self.settings.update(|s| *s = after);
        }
        for notice in notices {
            (self.notify)(notice);
        }
    }

    fn take(self: &Rc<Self>, all: &ConfigSnapshot) {
        self.change(|state, settings| state.take_all(all, settings));
    }

    fn note_chosen_theme(&self) {
        let settings = self.settings.get();
        let mut state = self.state.borrow_mut();
        let chosen = &settings.appearance.theme_id;
        if *chosen != state.shown {
            state.shown.clone_from(chosen);
            state.wanted.clone_from(chosen);
        }
    }

    fn unsaved(&self) -> Unsaved {
        self.state.borrow().unsaved(&self.settings.get())
    }

    fn write_later(self: &Rc<Self>, writes: &Weak<Queue>) {
        if !self.unsaved().any() {
            return;
        }
        let (this, writes) = (Rc::downgrade(self), writes.clone());
        let timer = self.runtime.after(PAUSE, move || {
            if let (Some(this), Some(writes)) = (this.upgrade(), writes.upgrade()) {
                this.write_soon.take();
                push(&this, &writes);
            }
        });
        self.write_soon.replace(Some(timer));
    }

    async fn write(self: &Rc<Self>) {
        match self.write_unsaved().await {
            Ok(()) => self.failed.set(false),
            Err(error) => {
                log::error!("writing the config files failed: {error}");
                if !self.failed.replace(true) {
                    (self.notify)(format!(
                        "Snowdrop could not save its settings to the config folder ({}). It will try again.",
                        error.detail
                    ));
                }
            }
        }
    }

    async fn write_unsaved(self: &Rc<Self>) -> Result<()> {
        for _ in 0..ATTEMPTS {
            let unsaved = self.unsaved();
            let mut done = true;
            if unsaved.config {
                done &= self.write_config().await?;
            }
            if unsaved.css {
                done &= self.write_css().await?;
            }
            if unsaved.themes {
                done &= self.write_themes().await?;
            }
            if done {
                break;
            }
        }
        Ok(())
    }

    /// `false`: someone else had changed the file, and it is to be tried again.
    async fn write_config(self: &Rc<Self>) -> Result<bool> {
        let path = ConfigPath::Config;
        let (sections, text, base) = {
            let state = self.state.borrow();
            let sections = view(&self.settings.get(), &state.wanted);
            let text = serialise(&sections, &state.extra);
            (sections, text, state.base(&path))
        };
        let written = self.files.write(path.clone(), text.clone(), base).await?;
        match written {
            WriteOutcome::Written => {
                let mut state = self.state.borrow_mut();
                state.written(path, &text);
                state.synced = sections;
                Ok(true)
            }
            // A bad or removed file is then written over.
            WriteOutcome::Conflict(current) => {
                self.change(|state, settings| {
                    state.take_config(&current, settings);
                    state.choose_theme(settings);
                });
                Ok(false)
            }
        }
    }

    async fn write_css(&self) -> Result<bool> {
        let path = ConfigPath::Css;
        let text = self.settings.get().custom_css.clone();
        let base = self.state.borrow().base(&path);
        let written = self.files.write(path.clone(), text.clone(), base).await?;
        let mut state = self.state.borrow_mut();
        match written {
            WriteOutcome::Written => {
                state.written(path, &text);
                state.synced_css = text;
                Ok(true)
            }
            // The user's CSS is the newest: it goes over what is there now.
            WriteOutcome::Conflict(current) => {
                state.files.insert(path, current);
                Ok(false)
            }
        }
    }

    async fn write_themes(&self) -> Result<bool> {
        let mut done = true;
        let custom = self.settings.get().custom_themes.clone();
        let from_files: Vec<_> = {
            let state = self.state.borrow();
            let themes = state.themes.iter();
            themes.map(|(name, t)| (name.clone(), t.clone())).collect()
        };
        for (name, theme) in from_files {
            if custom.iter().any(|t| t.id == theme.id) {
                continue;
            }
            let path = ConfigPath::Theme(name.clone());
            let base = self.state.borrow().base(&path);
            let removed = self.files.remove(path.clone(), base).await?;
            let mut state = self.state.borrow_mut();
            match removed {
                WriteOutcome::Written => {
                    state.themes.shift_remove(&name);
                    state.files.remove(&path);
                    state.is_fine(&path);
                }
                WriteOutcome::Conflict(current) => {
                    state.files.insert(path, current);
                    done = false;
                }
            }
        }
        for theme in custom {
            let (name, path, base) = {
                let state = self.state.borrow();
                let name = state.file_for(&theme);
                if state.themes.get(&name) == Some(&theme) {
                    continue;
                }
                let path = ConfigPath::Theme(name.clone());
                let base = state.base(&path);
                (name, path, base)
            };
            let text = theme.export();
            let written = self.files.write(path.clone(), text.clone(), base).await?;
            let mut state = self.state.borrow_mut();
            match written {
                WriteOutcome::Written => {
                    state.written(path, &text);
                    state.themes.insert(name, theme);
                }
                WriteOutcome::Conflict(current) => {
                    state.files.insert(path, current);
                    done = false;
                }
            }
        }
        Ok(done)
    }
}
