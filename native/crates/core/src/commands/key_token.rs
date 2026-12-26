//! Key presses as Vim writes them: "j", "G", "<C-d>", "<Esc>".

use super::keybind::{KeyPress, single};

fn name(key: &str) -> Option<&'static str> {
    Some(match key {
        "Escape" | "Esc" => "Esc",
        "Enter" => "CR",
        "Backspace" => "BS",
        "Tab" => "Tab",
        "Delete" => "Del",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "PageUp",
        "PageDown" => "PageDown",
        "Insert" => "Insert",
        _ => return None,
    })
}

/// What a key types on a US keyboard.
fn typed_on_us(physical: char, shift: bool) -> Option<char> {
    if !shift {
        return Some(physical);
    }
    Some(match physical {
        'a'..='z' => physical.to_ascii_uppercase(),
        '/' => '?',
        ',' => '<',
        '.' => '>',
        '-' => '_',
        '=' => '+',
        ';' => ':',
        '\'' => '"',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        '`' => '~',
        ' ' => ' ',
        _ => return None,
    })
}

/// A press as Vim writes it, `None` for a modifier by itself.
///
/// The character typed counts if it is ASCII, so that Dvorak has its own letters, and the key's
/// place otherwise, so that "о" on a Russian keyboard is "j". Shift is written only in a chord.
pub fn key_token(press: &KeyPress) -> Option<String> {
    if press.is_modifier() || matches!(press.key.as_str(), "CapsLock" | "Fn") {
        return None;
    }
    let is_chord = press.ctrl || press.alt || press.meta;
    let mods = |shift: bool| {
        let held = [
            (press.ctrl, "C-"),
            (press.alt, "A-"),
            (press.meta, "D-"),
            (shift, "S-"),
        ];
        let held = held.iter().filter(|(held, _)| *held);
        held.map(|(_, name)| *name).collect::<String>()
    };
    if let Some(name) = name(&press.key) {
        let mods = if is_chord {
            mods(press.shift)
        } else {
            String::new()
        };
        return Some(format!("<{mods}{name}>"));
    }
    let typed = press
        .ascii()
        .or_else(|| typed_on_us(press.physical?, press.shift))
        .or_else(|| single(&press.key))?;
    if !is_chord {
        return Some(typed.to_string());
    }
    let mods = mods(press.shift && typed.is_ascii_alphabetic());
    Some(format!("<{mods}{}>", typed.to_lowercase()))
}

/// For people: "<C-d>" is "Ctrl+D".
pub fn format_key_token(token: &str) -> String {
    if token == " " {
        return "Space".to_owned();
    }
    let inner = token.strip_prefix('<').and_then(|t| t.strip_suffix('>'));
    let Some(inner) = inner.filter(|inner| !inner.is_empty()) else {
        return token.to_owned();
    };
    let (mods, key) = inner.rsplit_once('-').unwrap_or(("", inner));
    let mods = mods.split('-').filter(|m| !m.is_empty());
    let mods = mods.map(|m| match m {
        "C" => "Ctrl",
        "A" => "Alt",
        "D" => "Cmd",
        "S" => "Shift",
        other => other,
    });
    let key = match key {
        "CR" => "Enter".to_owned(),
        "BS" => "Backspace".to_owned(),
        key if single(key).is_some() => key.to_uppercase(),
        key => key.to_owned(),
    };
    mods.chain([key.as_str()]).collect::<Vec<_>>().join("+")
}

/// Splits keys written after each other: "gg" is "g", "g", and "<leader>s" is the leader, "s".
pub fn parse_key_sequence(keys: &str, leader: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = keys;
    while let Some(first) = rest.chars().next() {
        let named = rest.find('>').filter(|at| first == '<' && *at > 1);
        let (key, after) = rest.split_at(named.map_or(first.len_utf8(), |at| at + 1));
        rest = after;
        out.push(match key {
            "<Space>" => " ".to_owned(),
            _ if key.eq_ignore_ascii_case("<leader>") => leader.to_owned(),
            _ => key.to_owned(),
        });
    }
    out
}
