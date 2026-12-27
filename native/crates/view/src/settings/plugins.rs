//! The page of the plugins: which of them are looked for.

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::settings::Settings;
use snowdrop_plugins::{ALL, Plugin, is_on};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Only {
    #[default]
    All,
    On,
    Off,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub query: String,
    pub only: Only,
    pub tag: Option<&'static str>,
}

impl Filter {
    pub fn lets_through(&self, plugin: &Plugin, is_on: bool) -> bool {
        let is_wanted = match self.only {
            Only::All => true,
            Only::On => is_on,
            Only::Off => !is_on,
        };
        if !is_wanted || self.tag.is_some_and(|tag| !plugin.tags.contains(&tag)) {
            return false;
        }
        let text = [plugin.name, plugin.description, &plugin.tags.join(" ")].join(" ");
        let text = text.to_lowercase();
        let query = self.query.to_lowercase();
        query.split_whitespace().all(|word| text.contains(word))
    }
}

/// Every tag there is, in order.
pub fn tags() -> Vec<&'static str> {
    let mut tags: Vec<_> = ALL.iter().flat_map(|plugin| plugin.tags).copied().collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

/// How many are on, and how many there are to see if those are not all.
pub fn count(settings: &Settings, shown: usize) -> String {
    let on = ALL.iter().filter(|plugin| is_on(plugin, settings)).count();
    let all = ALL.len();
    let of = format!("{on} of {all} on");
    if shown == all {
        of
    } else {
        format!("{of} · showing {shown}")
    }
}

pub fn has_settings(plugin: &Plugin) -> bool {
    plugin.settings.iter().any(|setting| !setting.is_hidden)
}

/// The settings the plugin keeps for itself: they are no change the user made, and stay.
fn hidden(plugin: &Plugin) -> Vec<&'static str> {
    let hidden = plugin.settings.iter().filter(|setting| setting.is_hidden);
    hidden.map(|setting| setting.key).collect()
}

/// Whether the user changed any of its settings.
pub fn is_customised(plugin: &Plugin, settings: &Settings) -> bool {
    let hidden = hidden(plugin);
    let entry = settings.plugins.get(plugin.id);
    entry.is_some_and(|entry| {
        entry
            .settings
            .keys()
            .any(|key| !hidden.contains(&key.as_str()))
    })
}

pub fn reset(app: &Snowdrop, plugin: &Plugin) {
    let settings = &app.stores.settings;
    settings.update(|settings| settings.reset_plugin_settings(plugin.id, &hidden(plugin)));
}
