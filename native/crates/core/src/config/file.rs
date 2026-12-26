//! `config.json`: read field by field, each falling back to its default. What this version does
//! not know is kept and written back.

use std::fmt;

use indexmap::IndexMap;

use crate::records::Json;
use crate::stores::settings::{
    Appearance, Behaviour, Notifications, Settings, parse_keybinds, strings_to_json,
};

const VERSION: u32 = 1;

/// Keys that were settings once, and why they are not any more.
const STALE: [(&str, &str, &str); 3] = [
    ("appearance", "fontScale", "replaced by appearance.fontSize"),
    ("appearance", "density", "there is one message layout now"),
    (
        "appearance",
        "showAvatarsInCompact",
        "replaced by appearance.showAvatars (its value was carried over)",
    ),
];

/// Settings that do not belong in the file.
const ELSEWHERE: [(&str, &str); 3] = [
    ("connection", "is private and is never read from a file"),
    ("customCss", "lives in custom.css"),
    ("customThemes", "live in the themes folder"),
];

const MANAGED: [&str; 6] = [
    "version",
    "appearance",
    "notifications",
    "behaviour",
    "keybinds",
    "plugins",
];

type Fields = IndexMap<String, Json>;

/// The settings `config.json` holds.
#[derive(Clone, PartialEq)]
pub struct Sections {
    pub appearance: Appearance,
    pub notifications: Notifications,
    pub behaviour: Behaviour,
    pub keybinds: IndexMap<String, String>,
    /// The plugins the user has toggled.
    pub plugin_enabled: IndexMap<String, bool>,
}

impl fmt::Debug for Sections {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sections").finish_non_exhaustive()
    }
}

impl From<&Settings> for Sections {
    fn from(settings: &Settings) -> Self {
        let plugins = settings.plugins.iter();
        Self {
            appearance: settings.appearance.clone(),
            notifications: settings.notifications,
            behaviour: settings.behaviour,
            keybinds: settings.keybinds.clone(),
            plugin_enabled: plugins
                .filter_map(|(id, entry)| Some((id.clone(), entry.enabled?)))
                .collect(),
        }
    }
}

/// `theirs`, with what `ours` changed since `base` laid over it.
fn three_way<V: Clone + PartialEq>(
    base: &IndexMap<String, V>,
    ours: &IndexMap<String, V>,
    theirs: &IndexMap<String, V>,
) -> IndexMap<String, V> {
    let mut merged = theirs.clone();
    merged.retain(|key, _| ours.contains_key(key) || !base.contains_key(key));
    let changed = ours.iter().filter(|(key, v)| base.get(*key) != Some(v));
    merged.extend(changed.map(|(key, v)| (key.clone(), v.clone())));
    merged
}

impl Sections {
    /// These settings with every field that `ours` changed since `base`, so that neither side of
    /// a change made at the same time is lost.
    #[must_use]
    pub fn with_changes(&self, base: &Self, ours: &Self) -> Self {
        fn merge(base: &Json, ours: &Json, theirs: &Json) -> Json {
            match (base, ours, theirs) {
                (Json::Object(base), Json::Object(ours), Json::Object(theirs)) => {
                    Json::Object(three_way(base, ours, theirs))
                }
                _ => theirs.clone(),
            }
        }
        Self {
            appearance: Appearance::parse(&merge(
                &base.appearance.to_json(),
                &ours.appearance.to_json(),
                &self.appearance.to_json(),
            )),
            notifications: Notifications::parse(&merge(
                &base.notifications.to_json(),
                &ours.notifications.to_json(),
                &self.notifications.to_json(),
            )),
            behaviour: Behaviour::parse(&merge(
                &base.behaviour.to_json(),
                &ours.behaviour.to_json(),
                &self.behaviour.to_json(),
            )),
            keybinds: three_way(&base.keybinds, &ours.keybinds, &self.keybinds),
            plugin_enabled: three_way(
                &base.plugin_enabled,
                &ours.plugin_enabled,
                &self.plugin_enabled,
            ),
        }
    }
}

/// What the file holds that this version does not know, to be written back as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    top: Fields,
    appearance: Fields,
    notifications: Fields,
    behaviour: Fields,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub sections: Sections,
    pub extra: Extra,
    /// What the user should know: ignored keys, a newer file.
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("is not valid JSON")]
    NotJson,
    #[error("is not a JSON object")]
    NotAnObject,
}

fn is_plugin_id(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let rest = |b: u8| plain(b) || matches!(b, b'.' | b'_' | b'-');
    id.len() <= 64 && id.bytes().next().is_some_and(plain) && id.bytes().all(rest)
}

fn is_command_id(id: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-');
    (1..=100).contains(&id.len()) && id.bytes().all(fits)
}

/// The fields of section `name` that are not in `known`.
fn unknown(name: &str, section: &Json, known: &Json, notes: &mut Vec<String>) -> Fields {
    let mut extra = Fields::new();
    for (key, value) in section.as_object().into_iter().flatten() {
        if known.get(key).is_some() {
            continue;
        }
        let stale = STALE.iter().find(|(of, old, _)| (*of, *old) == (name, key));
        match stale {
            Some((_, _, why)) => notes.push(format!("Ignored {name}.{key}: {why}.")),
            None => {
                extra.insert(key.clone(), value.clone());
            }
        }
    }
    extra
}

/// Reads the text of `config.json`.
pub fn parse(text: &str) -> Result<Parsed, ParseError> {
    let root = Json::parse(text).ok_or(ParseError::NotJson)?;
    let fields = root.as_object().ok_or(ParseError::NotAnObject)?;
    let part = |key: &str| fields.get(key).unwrap_or(&Json::Null);
    let mut notes = Vec::new();
    if let Some(version) = part("version").as_f64().filter(|v| *v > f64::from(VERSION)) {
        notes.push(format!(
            "This file was written by a newer Snowdrop (version {}); settings this version does not know are kept as they are.",
            Json::Number(version)
        ));
    }
    let [appearance, notifications, behaviour] =
        ["appearance", "notifications", "behaviour"].map(part);
    let mut extra = Extra {
        top: Fields::new(),
        appearance: unknown(
            "appearance",
            appearance,
            &Appearance::default().to_json(),
            &mut notes,
        ),
        notifications: unknown(
            "notifications",
            notifications,
            &Notifications::default().to_json(),
            &mut notes,
        ),
        behaviour: unknown(
            "behaviour",
            behaviour,
            &Behaviour::default().to_json(),
            &mut notes,
        ),
    };
    let mut plugin_enabled = IndexMap::new();
    for (id, entry) in part("plugins").as_object().into_iter().flatten() {
        if !is_plugin_id(id) {
            notes.push(format!("Ignored the plugin \"{id}\": not a plugin id."));
        } else if let Some(enabled) = entry.get("enabled").and_then(Json::as_bool) {
            plugin_enabled.insert(id.clone(), enabled);
        }
    }
    let mut keybinds = parse_keybinds(part("keybinds"));
    keybinds.retain(|id, keys| is_command_id(id) && keys.encode_utf16().count() <= 64);
    for (key, value) in fields {
        if MANAGED.contains(&key.as_str()) {
            continue;
        }
        match ELSEWHERE.iter().find(|(name, _)| name == key) {
            Some((_, why)) => notes.push(format!("Ignored {key}: it {why}.")),
            None => {
                extra.top.insert(key.clone(), value.clone());
            }
        }
    }
    let sections = Sections {
        appearance: Appearance::parse(appearance),
        notifications: Notifications::parse(notifications),
        behaviour: Behaviour::parse(behaviour),
        keybinds,
        plugin_enabled,
    };
    Ok(Parsed {
        sections,
        extra,
        notes,
    })
}

/// The text of `config.json`.
pub fn serialise(sections: &Sections, extra: &Extra) -> String {
    let with = |extra: &Fields, known: Json| {
        let known = known.as_object().cloned().unwrap_or_default();
        let mut fields = extra.clone();
        fields.extend(known);
        Json::Object(fields)
    };
    let plugins = sections.plugin_enabled.iter();
    let plugins = plugins.map(|(id, on)| (id.as_str(), Json::object([("enabled", (*on).into())])));
    let file = [
        ("version", Json::from(VERSION)),
        (
            "appearance",
            with(&extra.appearance, sections.appearance.to_json()),
        ),
        (
            "notifications",
            with(&extra.notifications, sections.notifications.to_json()),
        ),
        (
            "behaviour",
            with(&extra.behaviour, sections.behaviour.to_json()),
        ),
        ("keybinds", strings_to_json(&sections.keybinds)),
        ("plugins", Json::object(plugins)),
    ];
    let file = file.map(|(key, value)| (key.to_owned(), value));
    let mut fields = Fields::from(file);
    // Unknown keys come after the known ones, and never take the place of one.
    fields.extend(extra.top.clone());
    let mut text = Json::Object(fields).pretty();
    text.push('\n');
    text
}
