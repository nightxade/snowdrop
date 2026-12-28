//! Every key that does something, for the sheet that lists them.

use indexmap::IndexMap;
use snowdrop_app::Snowdrop;
use snowdrop_core::commands::core_ids as core;

/// What a set of keys does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub title: String,
    /// Each a way to do it: the keys pressed one after the other, as "Ctrl+Shift+K".
    pub ways: Vec<Vec<String>>,
    /// A way can be several keys in a row, so it has to be told where the next one begins.
    pub is_sequence: bool,
}

impl Shortcut {
    fn of(title: &str, ways: &[&str]) -> Self {
        Self {
            title: title.to_owned(),
            ways: ways.iter().map(|keys| vec![(*keys).to_owned()]).collect(),
            is_sequence: false,
        }
    }
}

/// The shortcuts by category, in the order the commands were registered, with the user's own keys.
pub fn shortcuts(app: &Snowdrop) -> IndexMap<String, Vec<Shortcut>> {
    let settings = app.stores.settings.get();
    let commands = app.commands.all();
    let mut groups: IndexMap<String, Vec<Shortcut>> = IndexMap::new();
    let mut can_zoom = false;
    for command in &commands {
        can_zoom |= command.id == core::ZOOM_IN;
        let keys = app.commands.shortcuts(&command.id, &settings.keybinds);
        if keys.is_empty() {
            continue;
        }
        let category = command.category.unwrap_or("Other").to_owned();
        groups.entry(category).or_default().push(Shortcut {
            title: command.title.clone(),
            ways: keys.iter().map(|keys| vec![keys.label()]).collect(),
            is_sequence: false,
        });
    }
    if can_zoom {
        // The wheel is no key, so it is no command either.
        let wheel = Shortcut::of("Zoom with the mouse wheel or a pinch", &["Ctrl+wheel"]);
        groups.entry("View".to_owned()).or_default().push(wheel);
    }
    let lists = vec![
        Shortcut::of("Move between items", &["↑", "↓"]),
        Shortcut::of("First / last item", &["Home", "End"]),
        Shortcut::of("Open item menu", &["Shift+F10"]),
        Shortcut::of("Open item menu (alternative)", &["Ctrl+Enter"]),
    ];
    groups.insert("Lists".to_owned(), lists);
    groups.extend(layered(app));
    groups
}

/// The keys of the plugins that take them before the app does.
fn layered(app: &Snowdrop) -> impl Iterator<Item = (String, Vec<Shortcut>)> {
    app.plugins.slots.keys.help().into_iter().map(|group| {
        let items = group.items.into_iter().map(|item| Shortcut {
            title: item.title,
            ways: item
                .keys
                .split('|')
                .map(|way| way.split(' ').map(str::to_owned).collect())
                .collect(),
            is_sequence: true,
        });
        (group.title, items.collect())
    })
}

/// The keys of Vim mode, while it is on.
pub fn vim_keys(app: &Snowdrop) -> Vec<(String, Vec<Shortcut>)> {
    let vims = layered(app).filter_map(|(title, keys)| {
        let title = title.strip_prefix("Vim · ")?;
        Some((title.to_owned(), keys))
    });
    vims.collect()
}
