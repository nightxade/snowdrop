//! Shortcuts: read, written, shown and matched.
//!
//! They are stored as "Mod+Shift+K". `Mod` is Ctrl; it is kept apart from a literal `Ctrl` as
//! settings written on a Mac mean Cmd by it.

use std::fmt;
use std::str::FromStr;

use snowdrop_domain::text::trim;

/// A key press as the window hears it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "that is what modifiers are")]
pub struct KeyPress {
    /// The character it types ("k", "K", "?"), or the name of the key ("Escape", as the web
    /// has them).
    pub key: String,
    /// What the key types on a US keyboard without Shift, if it types anything there.
    pub physical: Option<char>,
    pub ctrl: bool,
    pub meta: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyPress {
    /// The character typed, if it is printable ASCII.
    pub(super) fn ascii(&self) -> Option<char> {
        let c = single(&self.key)?;
        (' '..='~').contains(&c).then_some(c)
    }

    pub(super) fn is_modifier(&self) -> bool {
        const NAMES: [&str; 6] = ["control", "meta", "alt", "shift", "os", "altgraph"];
        NAMES.contains(&self.key.to_lowercase().as_str())
    }
}

/// The only character of `text`.
pub(super) fn single(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "that is what modifiers are")]
pub struct Keybind {
    /// Lowercase: a character, or a name such as "arrowup".
    key: String,
    is_mod: bool,
    ctrl: bool,
    meta: bool,
    alt: bool,
    shift: bool,
}

fn normalised(key: &str) -> String {
    let lower = key.to_lowercase();
    let name = match lower.as_str() {
        "up" => "arrowup",
        "down" => "arrowdown",
        "left" => "arrowleft",
        "right" => "arrowright",
        "esc" => "escape",
        "space" | "spacebar" => " ",
        "del" => "delete",
        "return" => "enter",
        "comma" => ",",
        "slash" => "/",
        "period" => ".",
        "plus" => "+",
        "minus" => "-",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        _ => return lower,
    };
    name.to_owned()
}

/// "arrowup" as "Arrowup", "k" as "K".
fn capitalised(key: &str) -> String {
    let mut chars = key.chars();
    let first = chars.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(chars).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAKeybind;

impl fmt::Display for NotAKeybind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a keyboard shortcut")
    }
}

impl std::error::Error for NotAKeybind {}

impl FromStr for Keybind {
    type Err = NotAKeybind;

    fn from_str(text: &str) -> Result<Self, NotAKeybind> {
        let text = trim(text);
        // The key may be a plus itself: "Mod++".
        let (modifiers, key) = match text.strip_suffix("++") {
            Some(modifiers) => (Some(modifiers), "+"),
            None => match text.rsplit_once('+') {
                Some((modifiers, key)) => (Some(modifiers), trim(key)),
                None => (None, text),
            },
        };
        if key.is_empty() {
            return Err(NotAKeybind);
        }
        let mut keybind = Self {
            key: normalised(key),
            is_mod: false,
            ctrl: false,
            meta: false,
            alt: false,
            shift: false,
        };
        for modifier in modifiers.into_iter().flat_map(|m| m.split('+')) {
            let held = match trim(modifier).to_lowercase().as_str() {
                "mod" => &mut keybind.is_mod,
                "ctrl" | "control" => &mut keybind.ctrl,
                "cmd" | "meta" | "command" | "super" => &mut keybind.meta,
                "alt" | "option" | "opt" => &mut keybind.alt,
                "shift" => &mut keybind.shift,
                _ => return Err(NotAKeybind),
            };
            *held = true;
        }
        Ok(keybind)
    }
}

/// The stored form, which reads back as the same shortcut.
impl fmt::Display for Keybind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let modifiers = [
            (self.is_mod, "Mod"),
            (self.ctrl, "Ctrl"),
            (self.meta, "Meta"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ];
        for (_, name) in modifiers.iter().filter(|(held, _)| *held) {
            write!(f, "{name}+")?;
        }
        match self.key.as_str() {
            " " => f.write_str("Space"),
            "arrowup" => f.write_str("Up"),
            "arrowdown" => f.write_str("Down"),
            "arrowleft" => f.write_str("Left"),
            "arrowright" => f.write_str("Right"),
            "pageup" => f.write_str("PageUp"),
            "pagedown" => f.write_str("PageDown"),
            key => f.write_str(&capitalised(key)),
        }
    }
}

impl Keybind {
    /// What a press records, `None` for a modifier by itself. The press matches what it
    /// recorded, on any keyboard layout.
    pub fn from_press(press: &KeyPress) -> Option<Self> {
        if press.is_modifier() {
            return None;
        }
        let key = match (press.ascii(), press.physical) {
            (None, Some(physical)) => physical.to_string(),
            _ => normalised(&press.key),
        };
        Some(Self {
            key,
            is_mod: press.ctrl,
            ctrl: false,
            meta: press.meta,
            alt: press.alt,
            shift: press.shift,
        })
    }

    pub fn matches(&self, press: &KeyPress) -> bool {
        if press.ctrl != (self.ctrl || self.is_mod)
            || press.meta != self.meta
            || press.alt != self.alt
            || press.shift != self.shift
        {
            return false;
        }
        // The key's place counts only where the layout types nothing in ASCII there. A key that
        // does is what the user meant: on Dvorak the key at "/" types "z", and Ctrl+Z is not
        // Ctrl+/.
        normalised(&press.key) == self.key
            || press.ascii().is_none()
                && press
                    .physical
                    .is_some_and(|physical| single(&self.key) == Some(physical))
    }

    /// "Ctrl+Shift+K", for people.
    pub fn label(&self) -> String {
        let modifiers = [
            (self.ctrl || self.is_mod, "Ctrl+"),
            (self.meta, "Win+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ];
        let held = modifiers.iter().filter(|(held, _)| *held);
        let mut label: String = held.map(|(_, name)| *name).collect();
        match self.key.as_str() {
            "arrowup" => label.push('↑'),
            "arrowdown" => label.push('↓'),
            "arrowleft" => label.push('←'),
            "arrowright" => label.push('→'),
            "escape" => label.push_str("Esc"),
            " " => label.push_str("Space"),
            "pagedown" => label.push_str("PgDn"),
            "pageup" => label.push_str("PgUp"),
            "delete" => label.push_str("Del"),
            key => label.push_str(&capitalised(key)),
        }
        label
    }

    pub(super) fn key(&self) -> &str {
        &self.key
    }

    pub(super) fn has_shift(&self) -> bool {
        self.shift
    }

    /// Whether Ctrl, Alt or the like is held: Shift alone still types.
    pub(super) fn has_modifier(&self) -> bool {
        self.is_mod || self.ctrl || self.meta || self.alt
    }
}
