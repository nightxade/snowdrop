//! Changing shortcuts in Settings: what a press means there, and which shortcuts will not do.

use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;

use super::keybind::{KeyPress, Keybind, single};
use super::registry::{Command, Registered, keybind_conflicts, resolve_keybinds};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    Cancel,
    Unbind,
    Set(String),
}

/// What a press while recording means. `None`: a modifier by itself, so listening goes on.
pub fn record(press: &KeyPress) -> Option<Recorded> {
    let is_chord = press.ctrl || press.meta || press.alt;
    let is_plain = !is_chord && !press.shift;
    match press.key.as_str() {
        "Escape" if is_plain => Some(Recorded::Cancel),
        // Tab goes on moving the focus: a shortcut on it would trap people who use the keyboard.
        "Tab" if !is_chord => Some(Recorded::Cancel),
        "Backspace" | "Delete" if is_plain => Some(Recorded::Unbind),
        _ => Keybind::from_press(press).map(|keybind| Recorded::Set(keybind.to_string())),
    }
}

/// Moving around a page, or closing a dialog.
const NAVIGATION_KEYS: [&str; 9] = [
    "arrowup",
    "arrowdown",
    "arrowleft",
    "arrowright",
    "home",
    "end",
    "pageup",
    "pagedown",
    "escape",
];

/// Why these keys will not do for this command, if they will not.
pub fn keybind_problem(keys: &str, command: &Command) -> Option<&'static str> {
    let Ok(keybind) = keys.parse::<Keybind>() else {
        return Some("That key can’t be used as a shortcut.");
    };
    if keybind.has_modifier() {
        return None;
    }
    let is_printable = single(keybind.key()).is_some();
    if command.allow_in_inputs && is_printable {
        return Some(
            "Add Ctrl, Alt or Cmd: this shortcut also works while typing, so a plain key would \
             get in the way of writing.",
        );
    }
    let is_default = command
        .keybind
        .is_some_and(|own| own.parse() == Ok(keybind.clone()));
    if is_default {
        return None;
    }
    if is_printable || keybind.key() == "enter" {
        return Some(
            "Add Ctrl, Alt or Cmd: Enter, Space and plain keys are for pressing buttons and \
             typing.",
        );
    }
    if !keybind.has_shift() && NAVIGATION_KEYS.contains(&keybind.key()) {
        return Some(
            "Add Ctrl, Alt, Shift or Cmd: arrows, Home, End, PageUp, PageDown and Esc are for \
             moving around and closing dialogs.",
        );
    }
    None
}

/// The other commands with the same keys, for each that has any.
pub fn conflicts_by_command(
    commands: &[Rc<Registered>],
    overrides: &IndexMap<String, String>,
) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    for group in keybind_conflicts(&resolve_keybinds(commands, overrides)) {
        for id in &group {
            let others = group.iter().filter(|other| *other != id).cloned();
            out.insert(id.clone(), others.collect());
        }
    }
    out
}

/// The commands other than `except` that have these keys now.
pub fn bound_to(
    commands: &[Rc<Registered>],
    overrides: &IndexMap<String, String>,
    keys: &str,
    except: &str,
) -> Vec<String> {
    let Ok(wanted) = keys.parse::<Keybind>() else {
        return Vec::new();
    };
    let bound = resolve_keybinds(commands, overrides).into_iter();
    bound
        .filter(|(id, keybind)| id != except && *keybind == wanted)
        .map(|(id, _)| id)
        .collect()
}

/// What to store when a command takes `keys` from the commands that had them: `None` is back to
/// its default, and an empty text is no keys.
pub fn plan_reassign(
    command: &Command,
    keys: &str,
    owners: &[String],
) -> Vec<(String, Option<String>)> {
    let own = (command.keybind != Some(keys)).then(|| keys.to_owned());
    let taken = owners.iter().map(|id| (id.clone(), Some(String::new())));
    std::iter::once((command.id.clone(), own))
        .chain(taken)
        .collect()
}
