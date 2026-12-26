//! `config.json`, against what the TypeScript reads and writes.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use serde::Deserialize;
use snowdrop_core::config::{Extra, ParseError, Sections, parse, serialise};
use snowdrop_core::stores::settings::Settings;

#[derive(Deserialize)]
struct Row {
    input: String,
    /// `None`: refused.
    output: Option<Answer>,
}

#[derive(Deserialize)]
struct Answer {
    notes: Vec<String>,
    written: String,
}

#[test]
fn it_is_read_and_written_back_as_the_typescript_does() {
    let rows: Vec<Row> = serde_json::from_str(include_str!("golden/config_file.json")).unwrap();
    assert!(rows.len() > 20);
    for Row { input, output } in rows {
        let ours = parse(&input).ok().map(|parsed| {
            let written = serialise(&parsed.sections, &parsed.extra);
            (parsed.notes, written)
        });
        let theirs = output.map(|o| (o.notes, o.written));
        assert_eq!(ours, theirs, "{input}");
    }
}

#[test]
fn the_defaults_come_back_and_nothing_private_is_written() {
    let mut settings = Settings::default();
    settings.connection.account = Some("+15551234567".to_owned());
    settings.custom_css = "a{}".to_owned();
    let sections = Sections::from(&settings);
    let text = serialise(&sections, &Extra::default());
    assert!(text.starts_with("{\n  \"version\": 1,\n"));
    for key in [
        "connection",
        "customCss",
        "customThemes",
        "account",
        "+1555",
    ] {
        assert!(!text.contains(key), "{key}");
    }
    let parsed = parse(&text).unwrap();
    assert!(parsed.notes.is_empty() && parsed.sections == sections);
}

#[test]
fn what_is_no_object_is_refused_with_a_reason() {
    assert_eq!(parse("{nope").unwrap_err(), ParseError::NotJson);
    assert_eq!(parse("[1]").unwrap_err(), ParseError::NotAnObject);
}
