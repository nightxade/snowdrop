use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;

use super::keybind::{KeyPress, Keybind};
use crate::emitter::Subscription;
use crate::error::Result;
use crate::list::{Entry, List};
use crate::runtime::Runtime;

/// Does it, and answers with what is still to be waited for, if anything.
pub type Run = Box<dyn Fn() -> Option<LocalBoxFuture<'static, Result<()>>>>;

pub struct Command {
    pub id: String,
    pub title: String,
    /// Its group in the palette.
    pub category: Option<&'static str>,
    /// Its default keys.
    pub keybind: Option<&'static str>,
    /// More default keys, until the user changes or removes the shortcut.
    pub aliases: &'static [&'static str],
    /// Its keys also work while typing.
    pub allow_in_inputs: bool,
    /// Its keys also work over a dialog.
    pub global: bool,
    /// Not in the palette.
    pub hidden: bool,
    /// Whether it can be run now. See [`Command::when`].
    pub enabled: Option<Box<dyn Fn() -> bool>>,
    pub run: Run,
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Command")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Command {
    /// One that is done at once.
    pub fn new(id: impl Into<String>, title: impl Into<String>, run: impl Fn() + 'static) -> Self {
        Self::with(id.into(), title.into(), move || {
            run();
            None
        })
    }

    /// One that takes a while, or can fail.
    pub fn slow<W>(
        id: impl Into<String>,
        title: impl Into<String>,
        run: impl Fn() -> W + 'static,
    ) -> Self
    where
        W: Future<Output = Result<()>> + 'static,
    {
        Self::with(id.into(), title.into(), move || Some(run().boxed_local()))
    }

    fn with(
        id: String,
        title: String,
        run: impl Fn() -> Option<LocalBoxFuture<'static, Result<()>>> + 'static,
    ) -> Self {
        Self {
            id,
            title,
            category: None,
            keybind: None,
            aliases: &[],
            allow_in_inputs: false,
            global: false,
            hidden: false,
            enabled: None,
            run: Box::new(run),
        }
    }

    /// Can be run only while `enabled` says so.
    #[must_use]
    pub fn when(self, enabled: impl Fn() -> bool + 'static) -> Self {
        Self {
            enabled: Some(Box::new(enabled)),
            ..self
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.as_ref().is_none_or(|enabled| enabled())
    }
}

#[derive(Debug)]
pub struct Registered {
    command: Command,
    /// Who registered it: a plugin's id, or "core".
    pub owner: String,
}

impl Deref for Registered {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.command
    }
}

/// A command with this id is there already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateCommand(pub String);

impl fmt::Display for DuplicateCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Command \"{}\" is already registered", self.0)
    }
}

impl std::error::Error for DuplicateCommand {}

/// What has the keyboard when a key is pressed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Focus {
    pub is_typing: bool,
    pub is_dialog_open: bool,
}

/// Cheap to clone: the clones share their commands.
#[derive(Clone, Debug)]
pub struct Commands {
    list: List<Registered>,
    runtime: Runtime,
}

impl Commands {
    pub fn new(runtime: Runtime) -> Self {
        Self {
            list: List::default(),
            runtime,
        }
    }

    /// Adds a command until the answer is dropped.
    pub fn register(&self, command: Command, owner: &str) -> Result<Entry, DuplicateCommand> {
        if self.get(&command.id).is_some() {
            return Err(DuplicateCommand(command.id));
        }
        Ok(self.list.add(Registered {
            command,
            owner: owner.to_owned(),
        }))
    }

    pub fn get(&self, id: &str) -> Option<Rc<Registered>> {
        self.all().into_iter().find(|c| c.id == id)
    }

    pub fn all(&self) -> Vec<Rc<Registered>> {
        self.list.all()
    }

    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.list.subscribe(listener)
    }

    /// Runs a command, to its end even if the answer is dropped. False if there is none, it
    /// cannot be run now, or it failed.
    pub fn execute(&self, id: &str) -> impl Future<Output = bool> + use<> {
        let command = self.get(id).filter(|c| c.is_enabled());
        let work = command.map(|command| ((command.run)(), command));
        let runtime = self.runtime.clone();
        // Begun by this call, not by the first poll.
        match work {
            None => std::future::ready(false).left_future(),
            Some((None, _)) => std::future::ready(true).left_future(),
            Some((Some(work), command)) => runtime
                .see_through(async move {
                    let done = work.await;
                    if let Err(error) = &done {
                        log::error!(
                            "command \"{}\" ({}) failed: {error}",
                            command.id,
                            command.owner
                        );
                    }
                    done.is_ok()
                })
                .right_future(),
        }
    }

    /// The keys that run a command, if any do.
    pub fn shortcut(&self, id: &str, overrides: &IndexMap<String, String>) -> Option<Keybind> {
        effective(&*self.get(id)?, overrides)
    }

    /// All the keys that run a command, its own first. The aliases of one without its own keys
    /// are not told.
    pub fn shortcuts(&self, id: &str, overrides: &IndexMap<String, String>) -> Vec<Keybind> {
        let Some(command) = self.get(id) else {
            return Vec::new();
        };
        let own = effective(&command, overrides);
        own.into_iter()
            .flat_map(|own| [own].into_iter().chain(aliases(&command, overrides)))
            .collect()
    }

    /// The command a key press is for. The window runs it, after closing any menu.
    pub fn for_press(
        &self,
        press: &KeyPress,
        focus: Focus,
        overrides: &IndexMap<String, String>,
    ) -> Option<Rc<Registered>> {
        self.all().into_iter().find(|command| {
            let mut keys = effective(command, overrides)
                .into_iter()
                .chain(aliases(command, overrides));
            keys.any(|keybind| keybind.matches(press))
                && (command.global || !focus.is_dialog_open)
                && (command.allow_in_inputs || !focus.is_typing)
                && command.is_enabled()
        })
    }
}

/// The user's keys for a command, or else its default ones. An empty override is none, and what
/// is not a shortcut is ignored.
fn effective(command: &Command, overrides: &IndexMap<String, String>) -> Option<Keybind> {
    let own = overrides.get(&command.id).map(String::as_str);
    own.or(command.keybind)?.parse().ok()
}

fn aliases(
    command: &Command,
    overrides: &IndexMap<String, String>,
) -> impl Iterator<Item = Keybind> {
    let is_default = !overrides.contains_key(&command.id);
    let aliases = command.aliases.iter().filter(move |_| is_default);
    aliases.filter_map(|keys| keys.parse().ok())
}

/// The keys in effect, by command.
pub fn resolve_keybinds(
    commands: &[Rc<Registered>],
    overrides: &IndexMap<String, String>,
) -> IndexMap<String, Keybind> {
    let bound = commands
        .iter()
        .filter_map(|c| Some((c.id.clone(), effective(c, overrides)?)));
    bound.collect()
}

/// Groups of commands with the same keys.
pub fn keybind_conflicts(bindings: &IndexMap<String, Keybind>) -> Vec<Vec<String>> {
    let mut by_keys: IndexMap<String, Vec<String>> = IndexMap::new();
    for (id, keybind) in bindings {
        let same = by_keys.entry(keybind.to_string()).or_default();
        same.push(id.clone());
    }
    by_keys.into_values().filter(|ids| ids.len() > 1).collect()
}
