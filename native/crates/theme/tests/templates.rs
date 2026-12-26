//! The templates for `HyDE`'s wallbash and for pywal (docs/integrations), filled in as those tools
//! do it and read as a theme file.

use std::collections::HashMap;

use snowdrop_theme::ThemeKind;
use snowdrop_theme::color::contrast_ratio;
use snowdrop_theme::custom::{CustomTheme, ENGINE_TOKENS, parse_theme_json};
use snowdrop_theme::engine::{Appearance, text_surfaces};
use snowdrop_theme::tokens::Token;

const WALLBASH: &str = include_str!("../../../../docs/integrations/hyde/snowdrop.dcol");
const PYWAL: &str = include_str!("../../../../docs/integrations/pywal/snowdrop.json");

type Palette = HashMap<String, String>;

/// Puts the palette's values where the template names them between `open` and `close`.
fn fill(template: &str, open: &str, close: &str, palette: &Palette) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, from)) = rest.split_once(open) {
        let (name, after) = from.split_once(close).expect("a name is closed");
        out.push_str(before);
        let value = palette.get(name);
        out.push_str(value.unwrap_or_else(|| panic!("the palette has no {name}")));
        rest = after;
    }
    out + rest
}

/// What the import makes of it. It must have nothing to say.
fn import(text: &str) -> CustomTheme {
    let imported = parse_theme_json(text).expect("the import takes it");
    assert_eq!(imported.warnings, Vec::<String>::new());
    let theme = imported.theme;
    for token in ENGINE_TOKENS {
        assert!(theme.tokens.iter().all(|(name, _)| name != token.name()));
    }
    theme
}

fn wallbash(palette: &str) -> CustomTheme {
    let palettes: HashMap<String, Palette> =
        serde_json::from_str(include_str!("wallbash-palettes.json")).expect("palettes");
    let (_, body) = WALLBASH.split_once('\n').expect("a target line first");
    import(&fill(body, "<wallbash_", ">", &palettes[palette]))
}

fn pywal([background, foreground, accent]: [&str; 3]) -> CustomTheme {
    let colours = [
        ("background", background),
        ("foreground", foreground),
        ("color4", accent),
    ];
    let palette = colours.map(|(name, value)| (name.to_owned(), value.to_owned()));
    // Python's formatting: a doubled brace is a brace.
    let template = PYWAL.replace("{{", "\u{1}").replace("}}", "\u{2}");
    let filled = fill(&template, "{", "}", &palette.into());
    import(&filled.replace('\u{1}', "{").replace('\u{2}', "}"))
}

fn token(theme: &CustomTheme, name: &str) -> String {
    let mut tokens = theme.tokens.iter();
    let found = tokens.find(|(token, _)| token == name);
    found.expect("the template sets it").1.to_lowercase()
}

/// How well `colour` reads on the worst of the surfaces text is on.
fn worst_contrast(theme: &CustomTheme, colour: &str) -> f64 {
    let surfaces = text_surfaces(&theme.to_theme());
    let ratios = surfaces.iter().map(|s| contrast_ratio(colour, s));
    ratios.fold(f64::INFINITY, f64::min)
}

fn accent_text(theme: &CustomTheme) -> String {
    let appearance = Appearance {
        theme_id: theme.id.clone(),
        extra_themes: vec![theme.to_theme()],
        ..Appearance::default()
    };
    let tokens = appearance.theme_tokens();
    tokens.get_or_default(Token::AccentText).to_lowercase()
}

#[test]
fn wallbash_writes_into_the_themes_folder_and_runs_nothing() {
    let target = WALLBASH.lines().next();
    let expected = "${XDG_CONFIG_HOME}/snowdrop/themes/wallbash.json";
    assert_eq!(target, Some(expected));
}

#[test]
fn both_make_themes_the_import_takes() {
    for (palette, kind) in [("dark", ThemeKind::Dark), ("light", ThemeKind::Light)] {
        let theme = wallbash(palette);
        assert_eq!((theme.id.as_str(), theme.kind), ("wallbash", kind));
        assert!(theme.tokens.len() > 15);
        assert!(
            worst_contrast(&theme, &token(&theme, "text")) >= 4.5,
            "{palette}"
        );
    }
    let dark = pywal(["#1d2021", "#d5c4a1", "#83a598"]);
    assert_eq!(dark.id, "pywal");
    assert!(worst_contrast(&dark, "#d5c4a1") >= 4.5);
    pywal(["#fdf6e3", "#586e75", "#268bd2"]);
}

#[test]
fn accent_text_is_made_readable_only_where_it_is_not() {
    let good = wallbash("dark");
    assert_eq!(accent_text(&good), token(&good, "accent"));

    let faint = wallbash("lowContrast");
    let (accent, text) = (token(&faint, "accent"), accent_text(&faint));
    assert!(worst_contrast(&faint, &accent) < 4.5);
    assert_ne!(text, accent);
    assert!(worst_contrast(&faint, &text) >= 4.5);
}
