//! The plugins answer as the TypeScript does.

use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use snowdrop_domain::text::utf16_len;
use snowdrop_plugins::{clean_url, find_keyword, keyword_spans, parse_slash, strip_tracking};

#[derive(Deserialize)]
struct Case<I, O> {
    input: I,
    output: O,
}

fn cases<I: DeserializeOwned, O: DeserializeOwned>(name: &str) -> Vec<Case<I, O>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let json = std::fs::read_to_string(file).expect("a golden file");
    let cases: Vec<_> = serde_json::from_str(&json).expect("a golden file in the expected shape");
    assert!(cases.len() > 300, "{name} has too few cases");
    cases
}

#[derive(Deserialize)]
struct Links {
    text: String,
    extra: String,
}

#[test]
fn links_lose_what_tracks() {
    for case in cases::<Links, String>("urls") {
        let Links { text, extra } = case.input;
        assert_eq!(clean_url(&text, &extra), case.output, "{text:?} {extra:?}");
    }
    for case in cases::<Links, String>("prose") {
        let Links { text, extra } = case.input;
        assert_eq!(strip_tracking(&text, &extra), case.output, "{text:?}");
    }
}

#[derive(Deserialize)]
struct Word {
    text: String,
    keyword: String,
}

#[derive(Deserialize)]
struct Words {
    text: String,
    keywords: String,
}

#[test]
fn keywords_are_found() {
    for case in cases::<Word, Vec<(usize, usize)>>("keyword_spans") {
        let Word { text, keyword } = case.input;
        let place = |at: usize| utf16_len(&text[..at]);
        let spans: Vec<_> = keyword_spans(&text, &keyword)
            .into_iter()
            .map(|span| (place(span.start), place(span.end)))
            .collect();
        assert_eq!(spans, case.output, "{keyword:?} in {text:?}");
    }
    for case in cases::<Words, Option<String>>("keywords") {
        let Words { text, keywords } = case.input;
        let found = find_keyword(&text, &keywords);
        assert_eq!(found, case.output.as_deref(), "{keywords:?} in {text:?}");
    }
}

#[derive(Deserialize, PartialEq, Eq, Debug)]
struct Command {
    name: String,
    args: String,
}

#[test]
fn slash_commands_are_read() {
    for case in cases::<String, Option<Command>>("slash") {
        let read = parse_slash(&case.input).map(|(name, args)| Command {
            name,
            args: args.to_owned(),
        });
        assert_eq!(read, case.output, "{:?}", case.input);
    }
}
