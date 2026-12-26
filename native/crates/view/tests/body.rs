//! The text of a message is drawn in the pieces the TypeScript draws it in (`native/oracle`).

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_domain::{BodyRange, ContactId};
use snowdrop_view::body::{Body, Code, Drawing, Kind, Piece};

#[derive(Deserialize)]
struct Case {
    input: Input,
    output: Value,
}

#[derive(Deserialize)]
struct Input {
    body: String,
    ranges: Vec<BodyRange>,
    emoji: Vec<String>,
    links: bool,
}

fn say(piece: &Piece) -> Value {
    let look = piece.look;
    let picture = matches!(piece.kind, Kind::Emoji(_));
    let marks = [
        (look.code == Code::Block, "block"),
        (look.bold, "bold"),
        (look.code != Code::No, "code"),
        (look.italic, "italic"),
        (picture, "picture"),
        (look.strike, "strike"),
    ];
    let marks: Vec<_> = marks.iter().filter(|(on, _)| *on).map(|(_, m)| m).collect();
    let link = match &piece.kind {
        Kind::Link(href) => Some(href),
        _ => None,
    };
    let mention = match &piece.kind {
        Kind::Mention(id) => Some(if id.as_str() == "me" { "me" } else { "other" }),
        _ => None,
    };
    json!([piece.text, marks, link, look.spoiler, mention])
}

#[test]
fn a_message_is_drawn_as_the_typescript_draws_it() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/bodies.json");
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert!(!cases.is_empty());
    let name_of = |id: &ContactId| match id.as_str() {
        "me" => "Juniper".to_owned(),
        _ => "Ana".to_owned(),
    };
    for (at, Case { input, output }) in cases.iter().enumerate() {
        let drawing = Drawing {
            name_of: &name_of,
            has_emoji: &|name| input.emoji.iter().any(|known| known == name),
            links: input.links,
        };
        let body = Body::new(&input.body, &input.ranges, &drawing);
        let pieces: Vec<_> = body.pieces.iter().map(say).collect();
        let drawn = json!({ "jumbo": body.jumbo, "pieces": pieces });
        assert_eq!(
            &drawn, output,
            "case {at}: {:?} {:?}",
            input.body, input.ranges
        );
    }
}
