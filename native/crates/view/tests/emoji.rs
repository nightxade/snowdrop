//! The emoji picker shows and picks what the TypeScript one does (`native/oracle`).

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use serde::Deserialize;
use snowdrop_view::emoji::{EmojiPicker, Way};

#[derive(Deserialize)]
struct Case {
    input: Vec<Step>,
    output: Output,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    Look,
    Tone,
    Search(String),
    Key(String),
}

#[derive(Deserialize)]
struct Output {
    shown: Vec<Shown>,
    picked: Vec<String>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(untagged)]
enum Shown {
    InHand(String),
    All {
        status: String,
        tone: (String, String),
        categories: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

const COLUMNS: usize = 9;

fn all(picker: &EmojiPicker) -> Shown {
    let label = "Change skin tone";
    let texts = |row: &Vec<_>| {
        row.iter()
            .map(|emoji: &snowdrop_view::emoji::Emoji| emoji.text.to_owned())
            .collect()
    };
    Shown::All {
        status: picker.nothing().unwrap_or_default(),
        tone: (
            picker.tone().to_owned(),
            match picker.next_tone() {
                Some(tone) => format!("{label} ({tone})"),
                None => label.to_owned(),
            },
        ),
        categories: picker
            .groups()
            .iter()
            .map(|group| group.label.to_owned())
            .collect(),
        rows: picker.rows().iter().map(texts).collect(),
    }
}

fn in_hand(picker: &EmojiPicker) -> Shown {
    let emoji = picker.in_hand().and_then(|cell| picker.at(cell));
    Shown::InHand(
        emoji
            .map_or("Pick an emoji", |emoji| emoji.label)
            .to_owned(),
    )
}

#[test]
fn it_answers_as_the_typescript_does() {
    let cases: Vec<Case> = serde_json::from_str(include_str!("golden/emoji.json")).unwrap();
    assert!(cases.len() > 30);
    for (n, case) in cases.iter().enumerate() {
        // As in the test's browser, which draws nothing.
        let mut picker = EmojiPicker::new(COLUMNS, |_| false);
        let mut chosen = Vec::new();
        for (at, (step, shown)) in case.input.iter().zip(&case.output.shown).enumerate() {
            match step {
                Step::Look => {}
                Step::Tone => picker.change_tone(),
                Step::Search(text) => picker.search(text),
                Step::Key(key) => match key.as_str() {
                    "ArrowLeft" => picker.go(Way::Left),
                    "ArrowRight" => picker.go(Way::Right),
                    "ArrowUp" => picker.go(Way::Up),
                    "ArrowDown" => picker.go(Way::Down),
                    "Enter" => {
                        let emoji = picker.in_hand().and_then(|cell| picker.at(cell));
                        chosen.extend(emoji.map(|emoji| emoji.text.to_owned()));
                    }
                    key => panic!("no such key: {key}"),
                },
            }
            let now = match step {
                Step::Look => all(&picker),
                _ => in_hand(&picker),
            };
            assert_eq!(&now, shown, "case {n}, step {at}");
        }
        assert_eq!(chosen, case.output.picked, "case {n}");
    }
}

fn labels(picker: &EmojiPicker) -> Vec<&'static str> {
    let rows = picker.rows().iter().flatten();
    rows.map(|emoji| emoji.label).collect()
}

#[test]
fn what_the_system_cannot_draw_is_left_out() {
    // Up to version 15, and flags.
    let newer = ["🫩", "\u{1faea}"];
    let picker = EmojiPicker::new(COLUMNS, |emoji| !newer.contains(&emoji));
    let there = labels(&picker);
    assert!(there.contains(&"Shaking face"));
    assert!(!there.contains(&"Harp"));
    assert!(!there.contains(&"Orca"));
    assert!(there.contains(&"Flag: Iceland"));
    let picker = EmojiPicker::new(COLUMNS, |emoji| emoji != "🇪🇺");
    let there = labels(&picker);
    assert!(there.contains(&"Orca"));
    assert!(!there.contains(&"Flag: Iceland"));
    assert!(there.contains(&"Pirate flag"));
}
