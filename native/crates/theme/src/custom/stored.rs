//! A custom theme as the settings keep it.

use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{File, write};
use crate::builtin::{Theme, ThemeKind};
use crate::sanitize::sanitize_user_css;
use crate::tokens::{Token, TokenMap};
use crate::values::is_valid_token_value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub kind: ThemeKind,
    /// Names as stored, which may be anything: [`CustomTheme::to_theme`] checks them again.
    #[serde(serialize_with = "serialize", deserialize_with = "deserialize")]
    pub tokens: Vec<(String, String)>,
    pub css: String,
}

impl CustomTheme {
    /// Sets a token; one that is there keeps its place.
    pub fn set_token(&mut self, name: &str, value: &str) {
        match self.tokens.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => value.clone_into(&mut entry.1),
            None => self.tokens.push((name.to_owned(), value.to_owned())),
        }
    }

    /// The engine theme. Stored data is checked again: storage is untrusted too.
    pub fn to_theme(&self) -> Theme {
        let tokens: TokenMap = self
            .tokens
            .iter()
            .filter_map(|(name, value)| Some((Token::from_name(name)?, value.as_str())))
            .filter(|&(token, value)| is_valid_token_value(token, value))
            .collect();
        let light = self.kind == ThemeKind::Light;
        let preview = [
            (Token::BgRail, "#e4ded5", "#101114"),
            (Token::BgChat, "#faf8f4", "#1b1d22"),
            (Token::Text, "#26221f", "#e6e8eb"),
            (Token::Accent, "#2e7a5e", "#5fbf9f"),
        ]
        .map(|(token, on_light, on_dark)| {
            let fallback = if light { on_light } else { on_dark };
            tokens.get(token).unwrap_or(fallback).to_owned()
        });
        Theme {
            id: self.id.clone(),
            name: self.name.clone(),
            description: "Imported theme".to_owned(),
            family: None,
            kind: self.kind,
            tokens,
            css: sanitize_user_css(&self.css).css,
            preview,
        }
    }

    /// The import format.
    pub fn export(&self) -> String {
        write(&File {
            id: &self.id,
            name: &self.name,
            kind: self.kind,
            tokens: Pairs(&self.tokens),
            css: &self.css,
        })
    }
}

struct Pairs<'a>(&'a [(String, String)]);

impl Serialize for Pairs<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

fn serialize<S: Serializer>(tokens: &[(String, String)], s: S) -> Result<S::Ok, S::Error> {
    Pairs(tokens).serialize(s)
}

fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(String, String)>, D::Error> {
    struct Entries;
    impl<'de> Visitor<'de> for Entries {
        type Value = Vec<(String, String)>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object of strings")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(entry) = map.next_entry()? {
                out.push(entry);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Entries)
}
