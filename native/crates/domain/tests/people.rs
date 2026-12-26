//! Contacts, recipients and status wording answer as the TypeScript does.

mod common;

use common::replay;
use serde::Deserialize;
use serde_json::json;
use snowdrop_domain::ContactId;
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::contacts::{NameOrder, composable_contacts};
use snowdrop_domain::profile::normalize_profile_text;
use snowdrop_domain::recipient::{
    classify_recipient_input, parse_phone_input, parse_username_input,
};
use snowdrop_domain::timeline_lines::{
    RequestAnswer, pinned_text, profile_change_text, request_answer_text,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Composing {
    locale: String,
    self_id: Option<ContactId>,
    contacts: Vec<Contact>,
}

#[test]
fn contacts_to_write_to_are_the_same() {
    replay("composable_contacts", |it: &Composing| {
        let order = NameOrder::new(&it.locale).expect("a locale");
        composable_contacts(&it.contacts, it.self_id.as_ref(), &order)
            .into_iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>()
    });
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Typed {
    text: String,
    self_number: Option<String>,
}

#[test]
fn typed_recipients_are_read_the_same() {
    replay("recipient", |it: &Typed| {
        let me = it.self_number.as_deref();
        let found = classify_recipient_input(&it.text, me);
        json!({
            "phone": parse_phone_input(&it.text, me),
            "username": parse_username_input(&it.text),
            "classified": {
                "phone": found.phone,
                "username": found.username,
                "needsCountryCode": found.needs_country_code,
            },
        })
    });
}

#[derive(Debug, Deserialize)]
struct Line {
    actor: String,
    old: String,
    now: String,
    saved: Option<String>,
    answer: RequestAnswer,
    group: bool,
}

#[test]
fn wording_is_the_same() {
    replay("profile_text", |text: &String| normalize_profile_text(text));
    replay("timeline_lines", |it: &Line| {
        let saved = it.saved.as_deref();
        json!({
            "pinned": pinned_text(&it.actor),
            "profile": profile_change_text(&it.old, &it.now, saved),
            "request": request_answer_text(it.answer, it.group, saved),
        })
    });
    replay("avatar_key", |avatar: &AvatarRef| avatar.key());
}
