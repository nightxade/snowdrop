//! Contacts and groups, listed, as the TypeScript reads them.

#![allow(clippy::unwrap_used, reason = "a helper of a test fails on the spot")]

mod common;

use std::collections::BTreeMap;

use common::{replay, str_of};
use serde_json::{Value, json};
use snowdrop_domain::ContactId;
use snowdrop_signal_cli::normalise::directory::{
    to_contact, to_direct_conversation, to_group_conversation,
};
use snowdrop_signal_cli::wire;

fn answer(input: &Value) -> Value {
    if let Some(list) = input.get("contacts") {
        let me = ContactId::from(str_of(input, "selfId"));
        return wire::contacts(list)
            .iter()
            .map(|c| json!(to_contact(c, &me)))
            .collect();
    }
    if let Some(list) = input.get("groups") {
        let peers: BTreeMap<String, String> =
            serde_json::from_value(input["peers"].clone()).unwrap();
        let resolve = |id: &str| peers.get(id).cloned().unwrap_or_else(|| id.to_owned());
        let at = input["at"].as_i64().unwrap();
        return wire::groups(list)
            .iter()
            .map(|g| json!(to_group_conversation(g, &resolve, at)))
            .collect();
    }
    let me = ContactId::from("f0000000-0000-4000-8000-000000000000");
    let contact = wire::contact(&input["contact"]).and_then(|c| to_contact(&c, &me));
    json!(to_direct_conversation(
        &ContactId::from(str_of(input, "direct")),
        &me,
        contact.as_ref(),
        u32::try_from(input["timer"].as_u64().unwrap()).unwrap(),
        input["at"].as_i64().unwrap(),
    ))
}

#[test]
fn directory() {
    replay("directory", answer);
}
