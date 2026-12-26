//! What the user typed to start a chat: a phone number or a username.

use crate::text::{is_space, trim};

/// A recipient to look up with the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipientQuery {
    Phone(String),
    Username(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct RecipientInput {
    /// As E.164.
    pub phone: Option<String>,
    /// Without the `@`.
    pub username: Option<String>,
    /// Looks like a number, with no country code to read it by.
    pub needs_country_code: bool,
}

/// E.164 allows 15 digits; 7 is the shortest real number.
const MIN_DIGITS: usize = 7;
const MAX_DIGITS: usize = 15;

fn is_phone_like(text: &str) -> bool {
    let rest = text.strip_prefix('+').unwrap_or(text);
    !rest.is_empty()
        && rest
            .chars()
            .all(|c| c.is_ascii_digit() || is_space(c) || "().-".contains(c))
}

fn digits_of(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// A leading `00` counts as `+`. A national number is read as North American when the user's own
/// is, the only region that can be told without tables per country.
pub fn parse_phone_input(input: &str, self_number: Option<&str>) -> Option<String> {
    let text = trim(input);
    if !is_phone_like(text) {
        return None;
    }
    let mut digits = digits_of(text);
    let mut international = text.starts_with('+');
    if !international && digits.starts_with("00") {
        digits.drain(..2);
        international = true;
    }
    if !international {
        if !self_number.is_some_and(|own| own.starts_with("+1")) {
            return None;
        }
        // Area codes never start with 0 or 1.
        if digits.len() == 10 && !digits.starts_with(['0', '1']) {
            digits.insert(0, '1');
        } else if !(digits.len() == 11 && digits.starts_with('1')) {
            return None;
        }
    }
    let plausible = (MIN_DIGITS..=MAX_DIGITS).contains(&digits.len()) && !digits.starts_with('0');
    plausible.then(|| format!("+{digits}"))
}

/// `name.123`, with or without `@`.
pub fn parse_username_input(input: &str) -> Option<&str> {
    let text = trim(input);
    let text = text.strip_prefix('@').unwrap_or(text);
    let (name, number) = text.split_once('.')?;
    let named = (3..=32).contains(&name.len())
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    // Signal reserves 00, and a leading zero is only for a two-digit number.
    let numbered = number.len() >= 2
        && number.bytes().all(|b| b.is_ascii_digit())
        && !number.starts_with("00")
        && (!number.starts_with('0') || number.len() == 2);
    (named && numbered).then_some(text)
}

pub fn classify_recipient_input(input: &str, self_number: Option<&str>) -> RecipientInput {
    let phone = parse_phone_input(input, self_number);
    let username = match phone {
        Some(_) => None,
        None => parse_username_input(input).map(str::to_owned),
    };
    let text = trim(input);
    let needs_country_code = phone.is_none()
        && username.is_none()
        && is_phone_like(text)
        && !text.starts_with('+')
        && digits_of(text).len() >= 5;
    RecipientInput {
        phone,
        username,
        needs_country_code,
    }
}
