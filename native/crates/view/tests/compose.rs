//! Writing a message, checked against what the TypeScript does (`native/oracle`).

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::ops::Range;
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use snowdrop_domain::text::{Utf16Text, utf16_len};
use snowdrop_view::compose::{Edit, Kind, Mark, Written, emoji_named, trigger_at};

#[derive(Deserialize)]
struct Case<I> {
    input: I,
    output: Value,
}

fn golden<I: DeserializeOwned>(name: &str) -> Vec<Case<I>> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let cases: Vec<_> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert!(!cases.is_empty());
    cases
}

/// From places in UTF-16 units to places in the text.
fn bytes(text: &str, units: Range<usize>) -> Range<usize> {
    let text = Utf16Text::new(text);
    text.slice(0, units.start).len()..text.slice(0, units.end).len()
}

#[derive(Deserialize)]
struct Step {
    at: usize,
    #[serde(default)]
    remove: usize,
    text: String,
    #[serde(default)]
    back: bool,
    pick: Option<String>,
}

#[test]
fn mentions_stay_with_their_text() {
    for (nth, Case { input, output }) in golden::<Vec<Step>>("mentions").into_iter().enumerate() {
        let mut written = Written::default();
        let steps = input.into_iter().map(|step| {
            let place = bytes(written.text(), step.at..step.at + step.remove);
            written.edit(Edit {
                at: place.start,
                removed: place.len(),
                inserted: &step.text,
                brings_back: step.back,
            });
            if let Some(who) = step.pick {
                written.pick(place.start, step.text.trim_end(), &who.as_str().into());
            }
            let (text, ids) = written.outgoing();
            // What was kept with the draft makes the same of it.
            let again = Written::of(written.text().to_owned(), &written.kept());
            assert_eq!(again.outgoing(), (text.clone(), ids.clone()));
            json!({ "text": text, "mentionIds": ids })
        });
        let steps: Vec<_> = steps.collect();
        let expected = output.as_array().unwrap().iter();
        let expected =
            expected.map(|step| json!({ "text": step["text"], "mentionIds": step["mentionIds"] }));
        assert_eq!(steps, expected.collect::<Vec<_>>(), "story {nth}");
    }
}

#[test]
fn what_is_typed_at_the_caret() {
    for Case { input, output } in golden::<String>("triggers") {
        let found = trigger_at(&input, true).map(|trigger| {
            json!({
                "kind": match trigger.kind {
                    Kind::Mention => "mention",
                    Kind::Emoji => "emoji",
                    Kind::Command => "slash",
                },
                "query": trigger.query,
                "start": utf16_len(&input[..trigger.start]),
                "end": utf16_len(&input),
            })
        });
        assert_eq!(json!(found), output, "{input}");
    }
}

#[derive(Deserialize)]
struct Press {
    key: String,
    shift: bool,
    value: String,
    start: usize,
    end: usize,
}

#[test]
fn a_mark_goes_around_what_is_selected_and_off_again() {
    for Case { input, output } in golden::<Press>("marks") {
        let mark = match (input.key.to_lowercase().as_str(), input.shift) {
            ("b", false) => Mark::Bold,
            ("i", false) => Mark::Italic,
            ("x", true) => Mark::Struck,
            _ => {
                assert_eq!(output, Value::Null);
                continue;
            }
        };
        let selected = bytes(&input.value, input.start..input.end);
        let replace = mark.around(&input.value, selected);
        let mut text = input.value;
        text.replace_range(replace.place, &replace.with);
        let units = |at: usize| utf16_len(&text[..at]);
        let selected = [replace.selected.start, replace.selected.end].map(units);
        assert_eq!(json!({ "text": text, "selected": selected }), output);
    }
}

#[test]
fn emoji_are_found_by_their_names() {
    for Case { input, output } in golden::<String>("emoji_names") {
        assert_eq!(json!(emoji_named(&input, 8)), output, "{input}");
    }
}
