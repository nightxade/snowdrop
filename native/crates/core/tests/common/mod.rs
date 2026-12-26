//! Replays what the TypeScript answered (`native/oracle`).

use std::fmt::Debug;
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::ConversationKind;

#[allow(dead_code, reason = "not every test replays")]
#[derive(Deserialize)]
struct Case<I, O> {
    input: I,
    output: O,
}

/// Asks `answer` every question in the golden file and compares.
#[allow(dead_code, reason = "not every test replays")]
pub fn replay<I, O>(name: &str, answer: impl Fn(&I) -> O)
where
    I: DeserializeOwned + Debug,
    O: DeserializeOwned + Debug + PartialEq,
{
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    let json = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let cases: Vec<Case<I, O>> =
        serde_json::from_str(&json).expect("a golden file in the expected shape");
    assert!(!cases.is_empty(), "{name} has no cases");
    for (at, case) in cases.iter().enumerate() {
        assert_eq!(
            answer(&case.input),
            case.output,
            "{name}, case {at}: {:?}",
            case.input
        );
    }
}

/// A direct chat with `peer`, as a backend lists it.
#[allow(dead_code, reason = "not every test that reads recordings needs one")]
pub fn direct(peer: &str) -> Conversation {
    chat(ConversationId::direct(&peer.into()), peer)
}

/// A group with nobody in it yet.
#[allow(dead_code, reason = "not every test that reads recordings needs one")]
pub fn group(id: &str) -> Conversation {
    chat(ConversationId::group(id), id)
}

#[allow(dead_code, reason = "not every test that reads recordings needs one")]
fn chat(id: ConversationId, title: &str) -> Conversation {
    Conversation {
        kind: id.parts().map_or(ConversationKind::Group, |(kind, _)| kind),
        id,
        title: title.to_owned(),
        description: None,
        avatar_url: None,
        avatar_version: None,
        member_ids: Vec::new(),
        admin_ids: Vec::new(),
        expire_timer_sec: 0,
        last_activity_at: 0,
        history_archived: false,
        history_has_messages: false,
        history_unreadable: false,
        blocked: false,
        left: false,
        pending_member_ids: None,
        requesting_member_ids: None,
        banned_ids: None,
        permissions: None,
        invite_link: None,
        member_labels: None,
    }
}
