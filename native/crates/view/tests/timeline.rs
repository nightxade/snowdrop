//! The rows of an open chat are those of the TypeScript (`native/oracle`), through the same
//! changes.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use common::app::app_of;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use snowdrop_core::backend::Feature;
use snowdrop_core::services::Stores;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{ConversationKind, MessageId, Millis, Seq};
use snowdrop_domain::message::MessageStatus;
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message};
use snowdrop_view::body::Body;
use snowdrop_view::{
    Line, MessageRow, OpenChat, Quoted, Said, Shows, Snippet, SystemButton, SystemIcon, SystemRow,
};

const NOW: Millis = 1_790_727_600_000;

#[derive(Deserialize)]
struct Case {
    input: Vec<Op>,
    output: Vec<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Op {
    Open {
        messages: Vec<Message>,
        more: bool,
    },
    Older {
        messages: Vec<Message>,
        more: bool,
    },
    Live {
        message: Box<Message>,
    },
    Change {
        id: MessageId,
        patch: Map<String, Value>,
    },
    Sent {
        nonce: String,
        message: Box<Message>,
    },
    Remove {
        id: MessageId,
    },
    Marker {
        seq: Option<Seq>,
    },
    Clock {
        on: bool,
    },
    Receipts {
        on: bool,
    },
    Blocked {
        on: bool,
    },
    Name {
        id: String,
        name: String,
    },
}

fn chat() -> ConversationId {
    ConversationId::group("g1")
}

fn person(id: &str, name: &str) -> Contact {
    let color = format!("var(--snowdrop-avatar-{})", id.len() + 1);
    serde_json::from_value(json!({ "id": id, "name": name, "color": color })).unwrap()
}

fn group(blocked: bool) -> Conversation {
    serde_json::from_value(json!({
        "id": chat(), "kind": ConversationKind::Group, "title": "Trip",
        "memberIds": ["me", "ana", "bo"], "adminIds": [], "expireTimerSec": 0,
        "lastActivityAt": 0, "blocked": blocked,
    }))
    .unwrap()
}

fn apply(stores: &Stores, op: Op) {
    let chat = chat();
    let messages = &stores.messages;
    match op {
        Op::Open {
            messages: page,
            more,
        } => {
            messages.update(|m| m.replace_window(&chat, page, more, false));
        }
        Op::Older {
            messages: page,
            more,
        } => {
            messages.update(|m| m.prepend_page(&chat, page, more));
        }
        Op::Live { message } => messages.update(|m| {
            m.append_live(*message);
        }),
        Op::Change { id, patch } => messages.update(|m| {
            m.update(&chat, &id, |message| {
                let mut value = serde_json::to_value(&*message).unwrap();
                value.as_object_mut().unwrap().extend(patch);
                *message = serde_json::from_value(value).unwrap();
            });
        }),
        Op::Sent { nonce, message } => messages.update(|m| m.reconcile(&chat, &nonce, *message)),
        Op::Remove { id } => messages.update(|m| m.remove(&chat, &[id])),
        Op::Marker { seq } => stores.ui.update(|ui| ui.set_unread_marker(&chat, seq)),
        Op::Clock { on } => stores.settings.update(|s| s.appearance.clock24h = on),
        Op::Receipts { on } => stores
            .settings
            .update(|s| s.behaviour.show_read_receipts = on),
        Op::Blocked { on } => stores.conversations.update(|c| c.upsert_many([group(on)])),
        Op::Name { id, name } => stores.contacts.update(|c| c.upsert(person(&id, &name))),
    }
}

fn text_of(body: &Body) -> String {
    body.pieces
        .iter()
        .map(|piece| piece.text.as_str())
        .collect()
}

fn quote(quote: &Quoted) -> Value {
    let words = match &quote.snippet {
        Snippet::Sticker(emoji) => format!("{} Sticker", emoji.as_deref().unwrap_or_default()),
        Snippet::File(file) => format!(" {file}"),
        other => other.words().to_owned(),
    };
    let plain = matches!(quote.snippet, Snippet::Text(_));
    json!([quote.label(), words, !plain, quote.color])
}

fn message(row: &MessageRow) -> Value {
    let flags = [
        (!row.opens, "continuation"),
        (row.mentions_me, "mention"),
        (row.pending, "pending"),
        (row.failed, "failed"),
    ];
    let flags: Vec<_> = flags
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, f)| *f)
        .collect();
    let status = row.status.map(|status| match status {
        MessageStatus::Pending => "Sending",
        MessageStatus::Sent => "Sent",
        MessageStatus::Delivered => "Delivered",
        MessageStatus::Read => "Read",
        MessageStatus::Failed => "Failed",
    });
    let marks = [
        status.map(|status| (status, status)),
        row.disappears
            .as_deref()
            .map(|when| ("Disappearing message", when)),
        row.pinned.then_some(("Pinned", "Pinned")),
    ];
    let deleted = match &row.said {
        Said::Deleted(text) => Some(text),
        _ => None,
    };
    let tag = row.edited.as_ref().filter(|_| deleted.is_none());
    let body = match &row.said {
        Said::Text(body) => {
            let edited = if tag.is_some() { "(edited)" } else { "" };
            let pending = if row.pending { "Sending" } else { "" };
            Some(format!("{}{edited}{pending}", text_of(&body.plain)))
        }
        _ => None,
    };
    let mut notes = String::new();
    let mut warnings = Vec::new();
    if let Some(tag) = tag.filter(|_| body.is_none()) {
        notes.push_str("(edited)");
        warnings.push(tag.as_str());
    }
    if let Some(unsent) = &row.problems.unsent {
        notes.push_str(unsent.copy.status);
        warnings.extend(unsent.copy.warning);
        if unsent.review.is_some() {
            notes.push_str("·Review safety number");
        }
        if unsent.can_retry {
            notes = notes + "·" + unsent.copy.button;
        }
        notes.push_str("·Delete");
    }
    if let Some((text, who)) = &row.problems.undelivered {
        notes.push_str(text);
        warnings.push(who);
    }
    json!({
        "label": row.label(),
        "flags": flags.join(" "),
        "author": row.opens.then(|| json!([row.name, row.color])),
        "time": [if row.opens { &row.time } else { &row.clock }, row.sent],
        "marks": marks.into_iter().flatten().collect::<Vec<_>>(),
        "body": body,
        "deleted": deleted,
        "edited": tag,
        "notes": (!notes.is_empty()).then_some(notes),
        "warnings": warnings,
        "quote": row.quote.as_ref().map(quote),
        "reactions": row.reactions.iter().map(|p| json!([p.label(), p.mine])).collect::<Vec<_>>(),
    })
}

fn system(row: &SystemRow) -> Value {
    let icon = match row.icon {
        SystemIcon::Safety => "shield-alert",
        SystemIcon::Pin => "pin",
        SystemIcon::Timer => "timer",
        SystemIcon::Joined => "user-plus",
        SystemIcon::Left => "user-minus",
        SystemIcon::Changed => "pen-line",
        SystemIcon::Other => "info",
    };
    let button = row.button.as_ref().map(|button| match button {
        SystemButton::SafetyNumber(_) => "View Safety Number",
        SystemButton::Message { gone: true, .. } => "Message no longer available",
        SystemButton::Message { .. } => "Go to message",
    });
    json!({ "text": row.text, "icon": format!("lucide-{icon}"), "button": button, "time": row.clock })
}

fn shown(open: &OpenChat, line: &Line) -> Value {
    let row = match &line.shows {
        Shows::Day(text) => json!(text),
        Shows::New => json!("New messages below"),
        Shows::System(id) => system(&open.system(id).unwrap()),
        Shows::Message { id, opens } => message(&open.message(id, *opens).unwrap()),
    };
    json!([line.key, row])
}

fn opened(time: &TestRuntime) -> (Stores, OpenChat) {
    let spaces = json!({ "spaces": {}, "order": [], "assignments": {} });
    let (app, _) = app_of(time, &spaces, [Feature::SafetyNumbers]);
    let stores = app.stores.clone();
    let me = person("me", "Juniper");
    stores.session.update(|s| s.me = Some(me.clone()));
    stores
        .contacts
        .update(|c| c.upsert_many([me, person("ana", "Ana"), person("bo", "Bo")]));
    stores
        .conversations
        .update(|c| c.upsert_many([group(false)]));
    let zone = jiff::tz::TimeZone::UTC;
    let dates = Rc::new(DateFormat::new(zone, "en-GB").unwrap());
    let open = OpenChat::new(&app, dates, chat());
    (stores, open)
}

#[test]
fn an_open_chat_shows_what_the_typescript_one_does() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/timeline.json");
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert!(!cases.is_empty());
    for (at, Case { input, output }) in cases.into_iter().enumerate() {
        let mut time = TestRuntime::starting_at(NOW);
        let (stores, open) = opened(&time);
        for (n, (op, expected)) in input.into_iter().zip(output).enumerate() {
            let done = format!("{op:?}");
            apply(&stores, op);
            time.settle();
            let rows: Vec<_> = open.lines.get().iter().map(|l| shown(&open, l)).collect();
            let expected = expected.as_array().unwrap();
            for (row, expected) in rows.iter().zip(expected) {
                assert_eq!(row, expected, "case {at}, step {n}: {done}");
            }
            assert_eq!(rows.len(), expected.len(), "case {at}, step {n}: {done}");
        }
    }
}

#[test]
fn times_that_count_from_now_are_told_again_every_minute() {
    let mut time = TestRuntime::starting_at(NOW);
    let (_stores, open) = opened(&time);
    let told = Rc::new(std::cell::Cell::new(0));
    let count = Rc::clone(&told);
    let _watching = open.on_change(move || count.set(count.get() + 1));
    time.advance(Duration::from_secs(150));
    assert_eq!(told.get(), 2);
}
