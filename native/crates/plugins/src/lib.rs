//! What can be switched on and off: the plugins that come with Snowdrop, what they add to
//! ([`Slots`]), and what starts and stops them ([`Plugins`]).

mod builtin;
mod settings;
mod slots;

pub use builtin::clear_urls::{clean_url, strip_tracking};
pub use builtin::keyword_alerts::{find_keyword, keyword_spans};
pub use builtin::message_tools::count;
pub use builtin::note_badge::first_line;
pub use builtin::vim_mode::{Shown, VimMode};
pub use settings::{Kind, Own, Setting, Value};
pub use slots::{Badge, Said, Slash, Slots, Tool, ToolKind, parse_slash};

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use snowdrop_core::commands::Commands;
use snowdrop_core::services::Stores;
use snowdrop_core::services::inbox::News;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::{NewToast, ToastKind};
use snowdrop_core::{Emitter, Runtime, Subscription};

/// What a plugin holds while it runs. Dropping it takes back what the plugin did.
pub type Running = Vec<Box<dyn Any>>;

pub struct Plugin {
    /// Its settings are stored under it.
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub tags: &'static [&'static str],
    /// Before the user ever switched it.
    pub is_on_at_first: bool,
    pub settings: &'static [Setting],
    pub start: fn(&Host) -> Running,
}

impl fmt::Debug for Plugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Plugin").field(&self.id).finish()
    }
}

/// What a plugin can reach.
#[derive(Clone, Debug)]
pub struct Host {
    pub slots: Slots,
    pub stores: Stores,
    /// What arrives.
    pub news: Emitter<News>,
    pub commands: Commands,
    pub runtime: Runtime,
    pub settings: Own,
}

impl Host {
    pub fn toast(&self, message: String) {
        self.tell(ToastKind::Info, message);
    }

    pub fn tell(&self, kind: ToastKind, message: String) {
        let toast = NewToast {
            source: self.settings.plugin.to_owned(),
            ..NewToast::new(kind, message)
        };
        self.stores.ui.update(|ui| ui.push_toast(toast));
    }
}

/// In the order the settings list them.
pub static ALL: &[&Plugin] = &[
    &builtin::clear_urls::PLUGIN,
    &builtin::slash_basics::PLUGIN,
    &builtin::keyword_alerts::PLUGIN,
    &builtin::relative_timestamps::PLUGIN,
    &builtin::message_tools::PLUGIN,
    &builtin::note_badge::PLUGIN,
    &builtin::vim_mode::PLUGIN,
];

pub fn is_on(plugin: &Plugin, settings: &Settings) -> bool {
    let entry = settings.plugins.get(plugin.id);
    entry
        .and_then(|entry| entry.enabled)
        .unwrap_or(plugin.is_on_at_first)
}

struct Inner {
    slots: Slots,
    stores: Stores,
    news: Emitter<News>,
    commands: Commands,
    runtime: Runtime,
    running: RefCell<HashMap<&'static str, Running>>,
}

/// Keeps those running that are switched on.
pub struct Plugins {
    /// What they added.
    pub slots: Slots,
    inner: Rc<Inner>,
    _watching: Option<Subscription>,
}

impl fmt::Debug for Plugins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugins").finish_non_exhaustive()
    }
}

impl Plugins {
    /// `is_safe`: none starts, so that one that breaks the app can be switched off.
    pub fn start(
        slots: Slots,
        stores: &Stores,
        news: &Emitter<News>,
        commands: &Commands,
        runtime: &Runtime,
        is_safe: bool,
    ) -> Self {
        let inner = Rc::new(Inner {
            slots: slots.clone(),
            stores: stores.clone(),
            news: news.clone(),
            commands: commands.clone(),
            runtime: runtime.clone(),
            running: RefCell::default(),
        });
        let watching = (!is_safe).then(|| {
            let of = Rc::downgrade(&inner);
            let on = |settings: &Settings| -> Vec<bool> {
                ALL.iter().map(|plugin| is_on(plugin, settings)).collect()
            };
            stores.settings.watch(on, move |on| {
                if let Some(inner) = of.upgrade() {
                    inner.follow(on);
                }
            })
        });
        Self {
            slots,
            inner,
            _watching: watching,
        }
    }

    pub fn is_running(&self, plugin: &str) -> bool {
        self.inner.running.borrow().contains_key(plugin)
    }
}

impl Inner {
    fn follow(&self, on: &[bool]) {
        for (plugin, on) in ALL.iter().zip(on) {
            let is_running = self.running.borrow().contains_key(plugin.id);
            if is_running && !on {
                // Dropped when nothing is borrowed: it changes what others listen to.
                let gone = self.running.borrow_mut().remove(plugin.id);
                drop(gone);
            } else if *on && !is_running {
                let host = Host {
                    slots: self.slots.clone(),
                    stores: self.stores.clone(),
                    news: self.news.clone(),
                    commands: self.commands.clone(),
                    runtime: self.runtime.clone(),
                    settings: Own {
                        plugin: plugin.id,
                        all: plugin.settings,
                        store: self.stores.settings.clone(),
                    },
                };
                let running = (plugin.start)(&host);
                self.running.borrow_mut().insert(plugin.id, running);
            }
        }
    }
}
