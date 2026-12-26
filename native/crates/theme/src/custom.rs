//! Theme files: `{ id, name, kind?, tokens, css? }`.
//!
//! An imported file is untrusted. Only known token names with plain string values are taken, values
//! cannot leave their declaration, and the CSS goes through the same guard as Custom CSS.

mod json;
mod stored;

use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::{
    CodePointMapData,
    props::{GeneralCategory, GeneralCategoryGroup},
};
use regex::Regex;
use serde::Serialize;
use std::sync::LazyLock;
use thiserror::Error;

use crate::builtin::{Theme, ThemeKind, builtin_themes};
use crate::js;
use crate::sanitize::{removed_summary, sanitize_user_css};
use crate::tokens::{PREFIX, Token, TokenMap};
use crate::values::is_valid_token_value;
use json::Json;
pub use stored::CustomTheme;

/// Tokens the engine always sets itself, from settings or derived for contrast. A theme's value
/// would be overridden without a word, so imports drop them and say so, and exports leave them out.
pub const ENGINE_TOKENS: [Token; 4] = [
    Token::AccentText,
    Token::FontScale,
    Token::Zoom,
    Token::Saturation,
];

/// The most CSS a theme, or Custom CSS, may carry, in UTF-16 units.
pub const MAX_CSS: usize = 100_000;
/// The largest theme file, in bytes.
pub const MAX_FILE_BYTES: usize = 200_000;

/// Why a theme was refused, in the words the person is shown.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ImportError {
    #[error("That file is too large to be a theme (200 kB max).")]
    FileTooLarge,
    #[error("The file is not valid JSON.")]
    NotJson,
    #[error("A theme must be a JSON object.")]
    NotObject,
    #[error("The theme needs a \"name\".")]
    NoName,
    #[error("\"name\" must be at most 40 characters.")]
    LongName,
    #[error("\"id\" may only use lowercase letters, digits and dashes.")]
    BadId,
    #[error("\"{0}\" is a built-in theme id; pick another id.")]
    BuiltinId(String),
    #[error("\"kind\" must be \"dark\" or \"light\".")]
    BadKind,
    #[error("\"tokens\" must be an object of token names to CSS values.")]
    TokensNotObject,
    #[error("Unknown token \"{0}\".")]
    UnknownToken(String),
    #[error("Token \"{0}\" must be a string.")]
    NotString(String),
    #[error("Token \"{0}\" has an invalid value.")]
    BadValue(String),
    #[error("\"css\" must be a string.")]
    CssNotString,
    #[error("\"css\" is too large (100 kB max).")]
    CssTooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    pub theme: CustomTheme,
    pub warnings: Vec<String>,
}

/// Every problem with a refused file.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the theme file was refused")]
pub struct Rejected {
    pub errors: Vec<ImportError>,
}

impl From<ImportError> for Rejected {
    fn from(error: ImportError) -> Self {
        Self {
            errors: vec![error],
        }
    }
}

/// Reads a theme file from disk: the size limit, then the text as a browser decodes it.
pub fn import_theme_file(bytes: &[u8]) -> Result<Imported, Rejected> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(ImportError::FileTooLarge.into());
    }
    let text = String::from_utf8_lossy(bytes);
    parse_theme_json(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

pub fn parse_theme_json(text: &str) -> Result<Imported, Rejected> {
    let data: Json = serde_json::from_str(text).map_err(|_| ImportError::NotJson)?;
    validate(&data)
}

fn is_mark(c: char) -> bool {
    let category = CodePointMapData::<GeneralCategory>::new().get(c);
    GeneralCategoryGroup::Mark.contains(category)
}

/// An id made from a name.
fn slug(name: &str) -> String {
    let lower = name.to_lowercase();
    let plain: String = DecomposingNormalizerBorrowed::new_nfd()
        .normalize(&lower)
        .chars()
        .filter(|&c| !is_mark(c))
        .collect();
    plain
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(40)
        .collect()
}

fn is_id(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let mut bytes = id.bytes();
    bytes.next().is_some_and(plain) && id.len() <= 48 && bytes.all(|b| plain(b) || b == b'-')
}

fn trimmed<'a>(data: &'a Json, key: &str) -> &'a str {
    data.get(key).and_then(Json::as_str).map_or("", js::trim)
}

fn validate(data: &Json) -> Result<Imported, Rejected> {
    if !matches!(data, Json::Object(_)) {
        return Err(ImportError::NotObject.into());
    }
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let name = trimmed(data, "name");
    if name.is_empty() {
        errors.push(ImportError::NoName);
    }
    if js::length(name) > 40 {
        errors.push(ImportError::LongName);
    }
    let id = match trimmed(data, "id") {
        "" => slug(name),
        id => id.to_owned(),
    };
    // A missing name already explains a missing id.
    if !name.is_empty() && !is_id(&id) {
        errors.push(ImportError::BadId);
    }
    if builtin_themes().iter().any(|t| t.id == id) {
        errors.push(ImportError::BuiltinId(id.clone()));
    }
    let kind = match data.get("kind").map(Json::as_str) {
        None | Some(Some("dark")) => ThemeKind::Dark,
        Some(Some("light")) => ThemeKind::Light,
        Some(_) => {
            errors.push(ImportError::BadKind);
            ThemeKind::Dark
        }
    };
    let mut theme = CustomTheme {
        id,
        name: name.to_owned(),
        kind,
        tokens: Vec::new(),
        css: String::new(),
    };
    read_tokens(data.get("tokens"), &mut theme, &mut errors, &mut warnings);
    read_css(data.get("css"), &mut theme, &mut errors, &mut warnings);

    if errors.is_empty() {
        Ok(Imported { theme, warnings })
    } else {
        Err(Rejected { errors })
    }
}

fn read_tokens(
    tokens: Option<&Json>,
    theme: &mut CustomTheme,
    errors: &mut Vec<ImportError>,
    warnings: &mut Vec<String>,
) {
    let Some(Json::Object(entries)) = tokens else {
        errors.push(ImportError::TokensNotObject);
        return;
    };
    let mut ignored = Vec::new();
    for (key, value) in entries {
        // Both "accent" and "--snowdrop-accent" are accepted.
        let name = key.strip_prefix(PREFIX).unwrap_or(key);
        let Some(token) = Token::from_name(name) else {
            errors.push(ImportError::UnknownToken(key.clone()));
            continue;
        };
        let Some(value) = value.as_str() else {
            errors.push(ImportError::NotString(key.clone()));
            continue;
        };
        if !is_valid_token_value(token, value) {
            errors.push(ImportError::BadValue(key.clone()));
        } else if ENGINE_TOKENS.contains(&token) {
            ignored.push(format!("\"{key}\""));
        } else {
            theme.set_token(name, js::trim(value));
        }
    }
    if !ignored.is_empty() {
        let pronoun = if ignored.len() == 1 { "this" } else { "these" };
        warnings.push(format!(
            "Ignored {}: Snowdrop sets {pronoun} itself (text size, zoom and saturation come from your settings; accent text is derived for contrast).",
            ignored.join(", ")
        ));
    }
}

fn read_css(
    css: Option<&Json>,
    theme: &mut CustomTheme,
    errors: &mut Vec<ImportError>,
    warnings: &mut Vec<String>,
) {
    let Some(css) = css else { return };
    match css.as_str() {
        None => errors.push(ImportError::CssNotString),
        Some(css) if js::length(css) > MAX_CSS => errors.push(ImportError::CssTooLarge),
        Some(css) => {
            let clean = sanitize_user_css(css);
            if let Some(summary) = removed_summary(clean.removed.len()) {
                warnings.push(format!("{summary} from the theme CSS (privacy)."));
            }
            theme.css = clean.css;
        }
    }
}

#[derive(Serialize)]
struct File<'a, T: Serialize> {
    id: &'a str,
    name: &'a str,
    kind: ThemeKind,
    tokens: T,
    #[serde(skip_serializing_if = "str::is_empty")]
    css: &'a str,
}

/// The import format, indented by two spaces.
fn write<T: Serialize>(file: &File<'_, T>) -> String {
    #[allow(
        clippy::expect_used,
        reason = "strings and maps with string keys always serialise"
    )]
    let mut json = serde_json::to_string_pretty(file).expect("a theme serialises");
    json.push('\n');
    json
}

pub fn export_theme(theme: &Theme) -> String {
    write(&File {
        id: &theme.id,
        name: &theme.name,
        kind: theme.kind,
        tokens: &theme.tokens,
        css: &theme.css,
    })
}

/// A built-in exported as a copy (its id is reserved), with every value written out so that the
/// file describes the theme completely.
pub fn export_copy(theme: &Theme) -> String {
    let base = Token::ALL.iter().map(|&t| (t, t.default_value())).collect();
    export_theme(&Theme {
        id: format!("{}-copy", theme.id),
        name: format!("{} copy", theme.name),
        tokens: resolved_theme_tokens(&theme.tokens, &base),
        ..theme.clone()
    })
}

static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    let space =
        r"[\t-\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}]*";
    #[allow(
        clippy::expect_used,
        reason = "a constant pattern, compiled by every test"
    )]
    Regex::new(&format!(r"--snowdrop-([a-z0-9\-]+){space}:{space}([^;]+);"))
        .expect("a constant pattern")
});

/// The `--snowdrop-*` declarations of a stylesheet's first rule.
pub fn parse_token_block(css: &str) -> TokenMap {
    // Without a closing brace the TypeScript drops the last character.
    let end = css
        .find('}')
        .or_else(|| css.char_indices().next_back().map(|(at, _)| at));
    let block = &css[..end.unwrap_or(0)];
    DECLARATION
        .captures_iter(block)
        .filter_map(|c| {
            Some((
                Token::from_name(&c[1])?,
                js::trim(c.get(2)?.as_str()).to_owned(),
            ))
        })
        .collect()
}

/// Every value a theme ends up with: the base values with the theme's on top, without the engine's
/// own tokens and whatever an import would refuse.
pub fn resolved_theme_tokens(theme: &TokenMap, base: &TokenMap) -> TokenMap {
    Token::ALL
        .iter()
        .filter(|t| !ENGINE_TOKENS.contains(t))
        .filter_map(|&t| Some((t, theme.get(t).or_else(|| base.get(t))?)))
        .filter(|&(t, value)| is_valid_token_value(t, value))
        .collect()
}
