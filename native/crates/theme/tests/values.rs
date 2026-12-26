//! Token values are accepted and refused as the TypeScript does.

mod common;

use common::replay;
use serde::Deserialize;
use snowdrop_theme::tokens::Token;
use snowdrop_theme::values::{self, TokenKind};

#[derive(Debug, Deserialize)]
struct Asked {
    token: String,
    value: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Answer {
    kind: String,
    ok: bool,
}

#[test]
fn token_values_are_judged_the_same() {
    replay("token_values", |it: &Asked| {
        let token = Token::from_name(&it.token).expect("a token");
        let kind = match values::token_kind(token) {
            TokenKind::Color => "color",
            TokenKind::Length => "length",
            TokenKind::Number => "number",
            TokenKind::FontFamily => "font-family",
            TokenKind::Shadow => "shadow",
            TokenKind::Easing => "easing",
            TokenKind::Duration => "duration",
        };
        Answer {
            kind: kind.to_owned(),
            ok: values::is_valid_token_value(token, &it.value),
        }
    });
}
