//! A plugin's own settings: what there is to set, and what is set.

use snowdrop_core::Store;
use snowdrop_core::records::Json;
use snowdrop_core::stores::settings::Settings;

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Flag(bool),
    Text {
        default: &'static str,
        placeholder: &'static str,
        /// In UTF-16 units.
        longest: Option<usize>,
    },
    Number {
        default: f64,
        least: f64,
        most: f64,
        step: f64,
    },
    /// Value and label.
    Choice {
        default: &'static str,
        options: &'static [(&'static str, &'static str)],
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Setting {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    /// Kept with the others, but not for the user to change.
    pub is_hidden: bool,
    pub kind: Kind,
}

impl Setting {
    pub const fn new(key: &'static str, label: &'static str, kind: Kind) -> Self {
        Self {
            key,
            label,
            description: "",
            is_hidden: false,
            kind,
        }
    }

    #[must_use]
    pub const fn about(mut self, description: &'static str) -> Self {
        self.description = description;
        self
    }

    #[must_use]
    pub const fn hidden(mut self) -> Self {
        self.is_hidden = true;
        self
    }

    /// `stored` if it can be that, else the default: it may have been written by hand or by
    /// another version.
    pub fn read(&self, stored: Option<&Json>) -> Value {
        match self.kind {
            Kind::Flag(default) => Value::Flag(match stored {
                Some(Json::Bool(flag)) => *flag,
                _ => default,
            }),
            Kind::Text {
                default, longest, ..
            } => Value::Text(match stored {
                Some(Json::String(text)) => cut(text, longest).to_owned(),
                _ => default.to_owned(),
            }),
            Kind::Number {
                default,
                least,
                most,
                ..
            } => {
                let number = stored.and_then(Json::as_f64).filter(|n| n.is_finite());
                Value::Number(number.map_or(default, |number| number.clamp(least, most)))
            }
            Kind::Choice { default, options } => {
                let stored = match stored {
                    Some(Json::String(stored)) => stored,
                    _ => default,
                };
                let chosen = options.iter().find(|(value, _)| *value == stored);
                Value::Choice(chosen.map_or(default, |(value, _)| value))
            }
        }
    }
}

/// So many UTF-16 units, but no half characters.
fn cut(text: &str, longest: Option<usize>) -> &str {
    let mut left = longest.unwrap_or(usize::MAX);
    let end = text.char_indices().find(|(_, c)| {
        let fits = c.len_utf16() <= left;
        left = left.saturating_sub(c.len_utf16());
        !fits
    });
    end.map_or(text, |(at, _)| &text[..at])
}

#[derive(Clone, PartialEq)]
pub enum Value {
    Flag(bool),
    Text(String),
    Number(f64),
    Choice(&'static str),
}

/// What the user wrote may be about people they know.
impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Flag(flag) => write!(f, "Flag({flag})"),
            Self::Text(_) => f.write_str("Text"),
            Self::Number(number) => write!(f, "Number({number})"),
            Self::Choice(value) => write!(f, "Choice({value})"),
        }
    }
}

/// The settings of one plugin. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Own {
    pub plugin: &'static str,
    pub all: &'static [Setting],
    pub store: Store<Settings>,
}

impl Own {
    /// `None`: there is no such setting.
    pub fn get(&self, key: &str) -> Option<Value> {
        let setting = self.all.iter().find(|setting| setting.key == key)?;
        let settings = self.store.get();
        let stored = settings.plugins.get(self.plugin);
        Some(setting.read(stored.and_then(|entry| entry.settings.get(key))))
    }

    pub fn flag(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Value::Flag(true)))
    }

    pub fn text(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::Text(text)) => text,
            _ => String::new(),
        }
    }

    pub fn number(&self, key: &str) -> f64 {
        match self.get(key) {
            Some(Value::Number(number)) => number,
            _ => 0.0,
        }
    }

    pub fn choice(&self, key: &str) -> &'static str {
        match self.get(key) {
            Some(Value::Choice(value)) => value,
            _ => "",
        }
    }

    pub fn set(&self, key: &str, value: Json) {
        self.store
            .update(|settings| settings.set_plugin_setting(self.plugin, key, value));
    }
}
