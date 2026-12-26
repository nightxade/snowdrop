//! The appearance engine answers as the TypeScript does.

mod common;

use common::{cases, replay};
use serde::Deserialize;
use snowdrop_theme::custom::CustomTheme;
use snowdrop_theme::engine::{self, Appearance, ReducedMotion, Shell};
use snowdrop_theme::tokens::TokenMap;
use snowdrop_theme::{Theme, ThemeKind, find_theme};

fn pairs(tokens: &TokenMap) -> Vec<(String, String)> {
    tokens
        .iter()
        .map(|(k, v)| (k.name().to_owned(), v.to_owned()))
        .collect()
}

#[derive(Debug, Deserialize)]
struct Derive {
    accent: String,
    kind: ThemeKind,
}

#[derive(Debug, Deserialize)]
struct AsText {
    accent: String,
    backgrounds: Vec<String>,
    min: f64,
}

#[test]
fn the_accent_family_is_derived_the_same() {
    replay("accent", |it: &Derive| {
        pairs(&engine::derive_accent_tokens(&it.accent, it.kind))
    });
    replay("accent_text", |it: &AsText| {
        engine::derive_accent_text(&it.accent, &it.backgrounds, it.min)
    });
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    theme_id: String,
    accent: Option<String>,
    shell: String,
    font_size: f64,
    zoom: f64,
    saturation: f64,
    reduced_motion: String,
    custom_css: String,
    plugin_css: String,
    strong_focus: bool,
    large_targets: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Context {
    accent: String,
    background: String,
    surfaces: Vec<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Applied {
    sheets: Vec<String>,
    attributes: Vec<(String, String)>,
    context: Context,
}

#[derive(Debug, Deserialize)]
struct Extra {
    id: String,
    name: String,
    kind: ThemeKind,
    tokens: Vec<(String, String)>,
    css: String,
}

fn extra_themes() -> Vec<Theme> {
    let [case] = &mut cases::<String, Vec<Extra>>("appearance_extra")[..] else {
        panic!("one case")
    };
    std::mem::take(&mut case.output)
        .into_iter()
        .map(|e| {
            let data = CustomTheme {
                id: e.id,
                name: e.name,
                kind: e.kind,
                tokens: e.tokens,
                css: e.css,
            };
            data.to_theme()
        })
        .collect()
}

#[test]
fn a_setting_of_the_appearance_page_draws_the_same() {
    let extra = extra_themes();
    replay("appearance", |it: &Input| {
        let appearance = Appearance {
            theme_id: it.theme_id.clone(),
            accent: it.accent.clone(),
            shell: match it.shell.as_str() {
                "tui" => Shell::Tui,
                _ => Shell::Standard,
            },
            font_size: it.font_size,
            zoom: it.zoom,
            saturation: it.saturation,
            reduced_motion: match it.reduced_motion.as_str() {
                "on" => ReducedMotion::On,
                "off" => ReducedMotion::Off,
                _ => ReducedMotion::System,
            },
            custom_css: it.custom_css.clone(),
            plugin_css: it.plugin_css.clone(),
            extra_themes: extra.clone(),
            strong_focus: it.strong_focus,
            large_targets: it.large_targets,
        };
        let theme = find_theme(&it.theme_id, &extra);
        let context = engine::accent_context(theme, it.accent.as_deref());
        Applied {
            sheets: appearance.sheets().to_vec(),
            attributes: appearance
                .attributes()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
            context: Context {
                accent: context.accent,
                background: context.background,
                surfaces: context.surfaces,
            },
        }
    });
}
