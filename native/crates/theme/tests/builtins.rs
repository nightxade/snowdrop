//! The built-in themes, their palettes and the token table are the TypeScript's.

mod common;

use common::replay;
use serde::Deserialize;
use snowdrop_theme::palettes::palette_themes;
use snowdrop_theme::tokens::Token;
use snowdrop_theme::{
    ACCENT_PRESETS, DEFAULT_THEME_ID, STYLE_HOOKS, THEME_CREDITS, Theme, builtin_themes,
    group_by_family,
};

#[derive(Debug, PartialEq, Deserialize)]
struct ThemeOut {
    id: String,
    name: String,
    description: String,
    family: Option<String>,
    kind: String,
    tokens: Vec<(String, String)>,
    css: String,
    preview: [String; 4],
}

impl From<&Theme> for ThemeOut {
    fn from(t: &Theme) -> Self {
        Self {
            id: t.id.clone(),
            name: t.name.clone(),
            description: t.description.clone(),
            family: t.family.clone(),
            kind: t.kind.name().to_owned(),
            tokens: t
                .tokens
                .iter()
                .map(|(k, v)| (k.name().to_owned(), v.to_owned()))
                .collect(),
            css: t.css.clone(),
            preview: t.preview.clone(),
        }
    }
}

#[derive(Debug, PartialEq, Deserialize)]
struct Adjusted {
    token: String,
    from: String,
    to: String,
    against: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Meta {
    palette: Vec<String>,
    derived: Vec<String>,
    adjusted: Vec<Adjusted>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Credit {
    family: String,
    licence: String,
    copyright: Option<String>,
    sources: Vec<String>,
    licence_url: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Builtins {
    themes: Vec<ThemeOut>,
    families: Vec<(String, Vec<String>)>,
    palettes: Vec<(String, Meta)>,
    credits: Vec<Credit>,
    presets: Vec<(String, String)>,
    hooks: Vec<(String, String)>,
    default_id: String,
}

fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|&(a, b)| (a.to_owned(), b.to_owned()))
        .collect()
}

fn ours() -> Builtins {
    let name = |t: &Token| t.name().to_owned();
    Builtins {
        themes: builtin_themes().iter().map(ThemeOut::from).collect(),
        families: group_by_family(builtin_themes())
            .into_iter()
            .map(|(family, themes)| {
                let ids = themes.iter().map(|t| t.id.clone()).collect();
                (family.to_owned(), ids)
            })
            .collect(),
        palettes: palette_themes()
            .iter()
            .map(|p| {
                let adjusted = p.meta.adjusted.iter().map(|a| Adjusted {
                    token: name(&a.token),
                    from: a.from.clone(),
                    to: a.to.clone(),
                    against: a.against.clone(),
                });
                let meta = Meta {
                    palette: p.meta.palette.clone(),
                    derived: p.meta.derived.iter().map(name).collect(),
                    adjusted: adjusted.collect(),
                };
                (p.theme.id.clone(), meta)
            })
            .collect(),
        credits: THEME_CREDITS
            .iter()
            .map(|c| Credit {
                family: c.family.to_owned(),
                licence: c.licence.to_owned(),
                copyright: c.copyright.map(str::to_owned),
                sources: c.sources.iter().map(|&s| s.to_owned()).collect(),
                licence_url: c.licence_url.to_owned(),
            })
            .collect(),
        presets: owned(ACCENT_PRESETS),
        hooks: owned(STYLE_HOOKS),
        default_id: DEFAULT_THEME_ID.to_owned(),
    }
}

#[test]
fn themes_palettes_and_credits_are_the_same() {
    replay("builtins", |_: &String| ours());
}

/// The custom properties of the first block that starts with `selector`.
fn sheet(css: &str, selector: &str) -> Vec<(String, String)> {
    let mut plain = String::new();
    let mut rest = css;
    while let Some((before, comment)) = rest.split_once("/*") {
        plain.push_str(before);
        rest = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    plain.push_str(rest);
    let body = &plain[plain.find(&format!("{selector} {{")).expect("the block")..];
    let body = &body[body.find('{').expect("opened") + 1..body.find('}').expect("closed")];
    body.split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .filter_map(|(property, value)| {
            let name = property.trim().strip_prefix("--snowdrop-")?;
            let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
            let value = value.replace("( ", "(").replace(" )", ")");
            Some((name.to_owned(), value))
        })
        .collect()
}

fn table(value: impl Fn(Token) -> Option<&'static str>) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Token::ALL
        .iter()
        .filter_map(|&t| Some((t.name().to_owned(), value(t)?.to_owned())))
        .collect();
    rows.sort();
    rows
}

#[test]
fn the_token_table_matches_both_sheets() {
    let base = include_str!("../../../../src/ui/styles/tokens.css");
    let mut declared = sheet(base, ":root");
    declared.sort();
    assert_eq!(table(|t| Some(t.default_value())), declared);
    let tui = include_str!("../../../../src/ui/styles/tui/tokens.css");
    let mut declared = sheet(tui, ":root[data-shell='tui']");
    declared.sort();
    assert_eq!(table(Token::tui_value), declared);
}
