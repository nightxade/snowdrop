//! Theme files are read, refused and written as the TypeScript does.

mod common;

use common::replay;
use serde::Deserialize;
use snowdrop_theme::custom::{
    self, CustomTheme, ImportError, MAX_FILE_BYTES, export_copy, export_theme,
};
use snowdrop_theme::{Theme, ThemeKind, builtin_themes, find_theme};

fn pairs<'a>(tokens: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<(String, String)> {
    tokens.map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
}

#[derive(Debug, PartialEq, Deserialize)]
struct ImportedTheme {
    id: String,
    name: String,
    kind: ThemeKind,
    tokens: Vec<(String, String)>,
    css: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Answer {
    ok: bool,
    #[serde(default)]
    errors: Vec<String>,
    #[serde(default)]
    warnings: Vec<String>,
    theme: Option<ImportedTheme>,
    exported: Option<String>,
}

fn answer(text: &str) -> Answer {
    match custom::parse_theme_json(text) {
        Err(rejected) => Answer {
            ok: false,
            errors: rejected.errors.iter().map(ToString::to_string).collect(),
            warnings: Vec::new(),
            theme: None,
            exported: None,
        },
        Ok(imported) => {
            let t = &imported.theme;
            Answer {
                ok: true,
                errors: Vec::new(),
                warnings: imported.warnings.clone(),
                exported: Some(t.export()),
                theme: Some(ImportedTheme {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    kind: t.kind,
                    tokens: pairs(t.tokens.iter().map(|(k, v)| (k.as_str(), v.as_str()))),
                    css: t.css.clone(),
                }),
            }
        }
    }
}

#[test]
fn theme_files_are_judged_the_same() {
    replay("theme_file", |text: &String| answer(text));
}

#[derive(Debug, Deserialize)]
struct Stored {
    id: String,
    name: String,
    kind: ThemeKind,
    tokens: Vec<(String, String)>,
    css: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct ThemeOut {
    id: String,
    name: String,
    description: String,
    family: Option<String>,
    kind: ThemeKind,
    tokens: Vec<(String, String)>,
    css: String,
    preview: [String; 4],
}

fn out(t: &Theme) -> ThemeOut {
    ThemeOut {
        id: t.id.clone(),
        name: t.name.clone(),
        description: t.description.clone(),
        family: t.family.clone(),
        kind: t.kind,
        tokens: pairs(t.tokens.iter().map(|(k, v)| (k.name(), v))),
        css: t.css.clone(),
        preview: t.preview.clone(),
    }
}

#[derive(Debug, PartialEq, Deserialize)]
struct Loaded {
    theme: ThemeOut,
    exported: String,
    raw: String,
}

#[test]
fn stored_themes_are_checked_again_the_same() {
    replay("stored", |it: &Stored| {
        let mut data = CustomTheme {
            id: it.id.clone(),
            name: it.name.clone(),
            kind: it.kind,
            tokens: Vec::new(),
            css: it.css.clone(),
        };
        for (name, value) in &it.tokens {
            data.set_token(name, value);
        }
        let theme = data.to_theme();
        Loaded {
            theme: out(&theme),
            exported: export_theme(&theme),
            raw: data.export(),
        }
    });
}

#[test]
fn a_built_in_is_exported_in_full_the_same() {
    replay("export", |id: &String| export_copy(find_theme(id, &[])));
    assert_eq!(builtin_themes().len(), 23);
}

#[test]
fn a_token_block_is_read_the_same() {
    replay("token_block", |css: &String| {
        pairs(
            custom::parse_token_block(css)
                .iter()
                .map(|(k, v)| (k.name(), v)),
        )
    });
}

#[test]
fn a_theme_file_has_a_size_limit_and_may_start_with_a_byte_order_mark() {
    let file = "\u{feff}{\"name\":\"A\",\"tokens\":{}}";
    assert_eq!(
        custom::import_theme_file(file.as_bytes()).map(|i| i.theme.id),
        Ok("a".to_owned())
    );
    let large = vec![b' '; MAX_FILE_BYTES + 1];
    let errors = custom::import_theme_file(&large).map_err(|r| r.errors);
    assert_eq!(errors, Err(vec![ImportError::FileTooLarge]));
    assert_eq!(
        ImportError::FileTooLarge.to_string(),
        "That file is too large to be a theme (200 kB max)."
    );
}

#[test]
fn custom_themes_are_stored_in_the_shape_the_web_app_uses() {
    let json = r##"{"id":"x","name":"X","kind":"light","tokens":{"text":"#000","accent":"#111"},"css":""}"##;
    let theme: CustomTheme = serde_json::from_str(json).unwrap();
    assert_eq!(serde_json::to_string(&theme).unwrap(), json);
}
