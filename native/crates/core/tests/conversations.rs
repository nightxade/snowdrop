//! Conversations, views, message requests and the small stores, against the TypeScript.

mod common;

use std::collections::BTreeMap;
use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::backend::IdentityTrust;
use snowdrop_core::stores::contacts::Contacts;
use snowdrop_core::stores::conversations::{Conversations, Unread, compute_unread};
use snowdrop_core::stores::identities::{Identities, KnownTrust};
use snowdrop_core::stores::local::Local;
use snowdrop_core::stores::message_requests::{accept_for_outgoing, request_state};
use snowdrop_core::stores::removals::Removals;
use snowdrop_core::stores::views::{
    TitleOrder, attention_of, conversation_rows, next_mute_end, total_unread, unread_conversations,
};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{Conversation, MuteState};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId, Seq};

#[derive(Clone, Copy, Debug, Deserialize)]
struct Badge {
    count: u32,
    mentions: u32,
}

impl From<Badge> for Unread {
    fn from(b: Badge) -> Self {
        Self {
            count: b.count,
            mentions: b.mentions,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Op {
    Upsert {
        conversations: Vec<Conversation>,
    },
    Remove {
        chats: Vec<ConversationId>,
    },
    Drop {
        chats: Vec<ConversationId>,
    },
    Bump {
        chat: ConversationId,
        at: Millis,
    },
    Cursors {
        chat: ConversationId,
        seq: Seq,
    },
    Unread {
        chat: ConversationId,
        unread: Badge,
    },
    Incoming {
        message: Message,
    },
    Removal {
        message: Message,
    },
    MarkRead {
        chat: ConversationId,
        #[serde(rename = "upTo")]
        up_to: Seq,
        read: Option<Badge>,
    },
    Latest {
        message: Message,
    },
    ReplaceLatest {
        chat: ConversationId,
        removed: MessageId,
        next: Option<Message>,
    },
}

#[derive(Debug, PartialEq, Deserialize)]
struct ChatSeen {
    count: u32,
    mentions: u32,
    cursor: Option<Seq>,
    last: Option<(MessageId, String, Option<Seq>)>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Seen {
    answer: Option<bool>,
    rows: Vec<(ConversationId, String, Millis)>,
    chats: Vec<ChatSeen>,
}

fn chats() -> [ConversationId; 3] {
    ["group:a", "group:b", "dm:c"].map(|id| ConversationId::parse(id).expect("an id"))
}

#[test]
fn conversations_change_as_the_typescript_ones_do() {
    let me = ContactId::from("me");
    common::replay("stores_conversations", |run: &Vec<Op>| {
        let mut store = Conversations::default();
        run.iter()
            .map(|op| {
                let mut answer = None;
                match op {
                    Op::Upsert { conversations } => store.upsert_many(conversations.clone()),
                    Op::Remove { chats } => store.remove_many(chats),
                    Op::Drop { chats } => store.drop_placeholders(chats),
                    Op::Bump { chat, at } => store.bump_activity(chat, *at),
                    Op::Cursors { chat, seq } => store.set_read_cursors([(chat.clone(), *seq)]),
                    Op::Unread { chat, unread } => store.set_unread(chat, (*unread).into()),
                    Op::Incoming { message } => store.apply_incoming(message, &me),
                    Op::Removal { message } => store.apply_removal(message, &me),
                    Op::MarkRead { chat, up_to, read } => {
                        answer = Some(store.mark_read(chat, *up_to, read.map(Into::into)));
                    }
                    Op::Latest { message } => store.note_latest(Rc::new(message.clone())),
                    Op::ReplaceLatest {
                        chat,
                        removed,
                        next,
                    } => store.replace_latest(chat, removed, next.clone().map(Rc::new)),
                }
                Seen {
                    answer,
                    rows: store
                        .all()
                        .map(|c| (c.id.clone(), c.title.clone(), c.last_activity_at))
                        .collect(),
                    chats: chats()
                        .iter()
                        .map(|chat| ChatSeen {
                            count: store.unread(chat).count,
                            mentions: store.unread(chat).mentions,
                            cursor: store.read_cursor(chat),
                            last: store
                                .last_message(chat)
                                .map(|m| (m.id.clone(), m.body.clone(), m.seq)),
                        })
                        .collect(),
                }
            })
            .collect::<Vec<_>>()
    });
}

#[derive(Debug, Deserialize)]
struct Recount {
    messages: Vec<Message>,
    cursor: Option<Seq>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Counted {
    count: u32,
    mentions: u32,
}

#[test]
fn messages_are_recounted_as_the_typescript_does() {
    common::replay("stores_recount", |case: &Recount| {
        let unread = compute_unread(&case.messages, &ContactId::from("me"), case.cursor);
        Counted {
            count: unread.count,
            mentions: unread.mentions,
        }
    });
}

#[derive(Debug, Deserialize)]
struct LocalOp {
    op: String,
    chat: ConversationId,
    on: bool,
    until: Millis,
}

#[derive(Debug, Deserialize)]
struct UnreadEntry {
    chat: ConversationId,
    #[serde(flatten)]
    badge: Badge,
}

#[derive(Debug, Deserialize)]
struct State {
    conversations: Vec<Conversation>,
    local: Vec<LocalOp>,
    unread: Vec<UnreadEntry>,
    ids: Vec<ConversationId>,
    now: Millis,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Total {
    count: u32,
    mentions: u32,
    has_unread: bool,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Views {
    #[serde(rename = "views")]
    rows: Vec<(ConversationId, bool, MuteState, bool, bool)>,
    attention: Vec<(u32, u32, bool, bool)>,
    total: Total,
    unread_ids: Vec<ConversationId>,
    all: Vec<ConversationId>,
    mute_end: Option<Millis>,
}

#[test]
fn views_show_what_the_typescript_ones_do() {
    let order = TitleOrder::new("en-GB").expect("a locale");
    common::replay("stores_views", |state: &State| {
        let mut conversations = Conversations::default();
        conversations.upsert_many(state.conversations.clone());
        for u in &state.unread {
            conversations.set_unread(&u.chat, u.badge.into());
        }
        let mut local = Local::default();
        for o in &state.local {
            match o.op.as_str() {
                "pinned" => local.set_pinned(&o.chat, o.on),
                "mute" if o.on => local.set_muted(&o.chat, MuteState::Forever),
                "mute" => local.set_muted(&o.chat, MuteState::Unmuted),
                "timed" => local.set_muted(&o.chat, MuteState::Until(o.until)),
                "archived" => local.set_archived(&o.chat, o.on),
                "marked" => local.set_marked_unread(&o.chat, o.on),
                _ => local.set_draft(&o.chat, if o.on { "x" } else { "" }),
            }
        }
        let entries = local.conversations();
        let total = total_unread(&conversations, entries, &state.ids, state.now);
        let mut attention = Vec::new();
        for chat in chats() {
            for muted in [false, true] {
                for marked in [false, true] {
                    let a = attention_of(conversations.unread(&chat), muted, marked);
                    attention.push((a.count, a.mentions, a.has_unread, a.is_needed()));
                }
            }
        }
        Views {
            rows: conversation_rows(&conversations, entries, &order)
                .into_iter()
                .map(|r| {
                    let l = r.local;
                    let id = r.conversation.id.clone();
                    (id, l.pinned, l.muted, l.archived, l.marked_unread)
                })
                .collect(),
            attention,
            total: Total {
                count: total.count,
                mentions: total.mentions,
                has_unread: total.has_unread,
            },
            unread_ids: unread_conversations(&conversations, entries, &state.ids, false),
            all: unread_conversations(&conversations, entries, &state.ids, true),
            mute_end: next_mute_end(entries, state.now),
        }
    });
}

#[derive(Debug, Deserialize)]
struct Request {
    #[serde(rename = "self")]
    me: Option<ContactId>,
    conversations: Vec<Conversation>,
    contacts: Vec<Contact>,
    accepted: Vec<ConversationId>,
    messages: Vec<Message>,
    ask: ConversationId,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Verdict {
    before: MessageRequestState,
    after: MessageRequestState,
    accepted: BTreeMap<ConversationId, Millis>,
}

#[test]
fn message_requests_are_decided_as_the_typescript_does() {
    common::replay("stores_requests", |case: &Request| {
        let mut contacts = Contacts::default();
        contacts.upsert_many(case.contacts.clone());
        let mut conversations = Conversations::default();
        conversations.upsert_many(case.conversations.clone());
        let mut local = Local::default();
        for chat in &case.accepted {
            local.mark_accepted(chat, 1);
        }
        let state = |local: &Local| {
            request_state(
                &conversations,
                &contacts,
                local,
                case.me.as_ref(),
                &case.ask,
            )
        };
        let before = state(&local);
        accept_for_outgoing(&mut local, case.me.as_ref(), &case.messages);
        let text =
            snowdrop_core::records::encode(&snowdrop_core::stores::local::LocalSchema, &local);
        let written: serde_json::Value = serde_json::from_str(&text).expect("a record");
        Verdict {
            before,
            after: state(&local),
            accepted: serde_json::from_value(written["data"]["acceptedChats"].clone())
                .expect("times"),
        }
    });
}

#[derive(Debug, Deserialize)]
struct Small {
    contacts: Vec<Contact>,
    one: Contact,
    who: ContactId,
    trust: Option<String>,
    removed: Vec<MessageId>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct SmallSeen {
    contacts: Vec<(ContactId, String)>,
    trust: BTreeMap<ContactId, Option<String>>,
    removed: Vec<MessageId>,
}

fn level(name: Option<&str>) -> KnownTrust {
    match name {
        None => KnownTrust::NoKey,
        Some("verified") => KnownTrust::Key(IdentityTrust::Verified),
        Some("untrusted") => KnownTrust::Key(IdentityTrust::Untrusted),
        Some(_) => KnownTrust::Key(IdentityTrust::Default),
    }
}

#[test]
fn the_small_stores_change_as_the_typescript_ones_do() {
    common::replay("stores_small", |run: &Vec<Small>| {
        let mut contacts = Contacts::default();
        let mut identities = Identities::default();
        let mut removals = Removals::default();
        run.iter()
            .map(|o| {
                contacts.upsert_many(o.contacts.clone());
                contacts.upsert(o.one.clone());
                identities.set_trust(&o.who, level(o.trust.as_deref()));
                removals.note(&o.removed);
                let trust = ["a", "b", "c"]
                    .iter()
                    .map(|id| ContactId::from(*id))
                    .filter_map(|id| {
                        let name = match identities.trust(&id)? {
                            KnownTrust::NoKey => None,
                            KnownTrust::Key(IdentityTrust::Verified) => Some("verified"),
                            KnownTrust::Key(IdentityTrust::Untrusted) => Some("untrusted"),
                            KnownTrust::Key(IdentityTrust::Default) => Some("default"),
                        };
                        Some((id, name.map(str::to_owned)))
                    })
                    .collect();
                SmallSeen {
                    contacts: contacts
                        .all()
                        .map(|c| (c.id.clone(), c.name.clone()))
                        .collect(),
                    trust,
                    removed: removals.ids().cloned().collect(),
                }
            })
            .collect::<Vec<_>>()
    });
}

#[test]
fn the_last_thousand_removals_are_remembered() {
    let mut removals = Removals::default();
    let id = |n: i64| MessageId::new(&ContactId::from("a"), n);
    removals.note(&(0..1005).map(id).collect::<Vec<_>>());
    removals.note(&[id(5)]);
    assert!(!removals.contains(&id(4)));
    assert_eq!(removals.ids().next(), Some(&id(5)));
    assert_eq!(removals.ids().count(), 1000);
}

#[test]
fn only_so_many_removals_of_a_chat_are_remembered() {
    let chat = ConversationId::group("a");
    let me = ContactId::from("me");
    let message = |n: u32| -> Message {
        serde_json::from_value(serde_json::json!({
            "id": format!("a:{n}"), "conversationId": "group:a", "authorId": "a", "sentAt": n,
            "receivedAt": n, "seq": n, "body": "", "ranges": [], "attachments": [],
            "reactions": [], "status": "read", "kind": "normal"
        }))
        .expect("a message")
    };
    let mut store = Conversations::default();
    store.set_unread(
        &chat,
        Unread {
            count: 1000,
            mentions: 0,
        },
    );
    for n in 0..501 {
        store.apply_removal(&message(n), &me);
    }
    store.apply_removal(&message(1), &me);
    assert_eq!(store.unread(&chat).count, 499, "still remembered");
    store.apply_removal(&message(0), &me);
    assert_eq!(
        store.unread(&chat).count,
        498,
        "forgotten, so counted again"
    );
}

#[test]
fn an_unnamed_person_still_has_a_label() {
    let contacts = Contacts::default();
    assert_eq!(
        contacts.display_name(&ContactId::from("x")),
        "Unknown contact"
    );
}
