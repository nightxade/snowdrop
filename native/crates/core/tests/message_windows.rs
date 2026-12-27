//! Message windows, against what the TypeScript store does with the same random events.

mod common;

use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::stores::messages::{Messages, Window};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ConversationId, Message, MessageId, Seq};

#[derive(Debug, Deserialize)]
struct Run {
    cap: usize,
    ops: Vec<Op>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Op {
    Replace {
        chat: ConversationId,
        messages: Vec<Message>,
        before: bool,
        after: bool,
    },
    Prepend {
        chat: ConversationId,
        messages: Vec<Message>,
        more: bool,
    },
    Append {
        chat: ConversationId,
        messages: Vec<Message>,
        more: bool,
    },
    Loading {
        chat: ConversationId,
        loading: bool,
    },
    Live {
        message: Message,
    },
    Edit {
        chat: ConversationId,
        id: MessageId,
        body: String,
        seq: Option<Seq>,
    },
    Remove {
        chat: ConversationId,
        ids: Vec<MessageId>,
    },
    Close {
        chat: ConversationId,
    },
    Reconcile {
        chat: ConversationId,
        nonce: String,
        message: Message,
    },
}

/// `[deleted, editedAt, pinned]`.
type More = (bool, Option<Millis>, Option<bool>);
type Row = (MessageId, Option<Seq>, String, Option<String>, More);

#[derive(Debug, PartialEq, Deserialize)]
struct Seen {
    messages: Vec<Row>,
    flags: [bool; 5],
}

#[derive(Debug, PartialEq, Deserialize)]
struct After {
    answer: Option<bool>,
    window: Option<Seen>,
    gone: Vec<MessageId>,
}

fn seen(window: &Window) -> Seen {
    let row = |m: &Rc<Message>| {
        let more = (m.deleted, m.edited_at, m.pinned);
        (m.id.clone(), m.seq, m.body.clone(), m.nonce.clone(), more)
    };
    Seen {
        messages: window.messages().iter().map(row).collect(),
        flags: [
            window.has_more_before,
            window.has_more_after,
            window.at_present,
            window.loading,
            window.loaded,
        ],
    }
}

fn apply(store: &mut Messages, op: Op) -> (ConversationId, Option<bool>) {
    match op {
        Op::Replace {
            chat,
            messages,
            before,
            after,
        } => {
            store.replace_window(&chat, messages, before, after);
            (chat, None)
        }
        Op::Prepend {
            chat,
            messages,
            more,
        } => {
            store.prepend_page(&chat, messages, more);
            (chat, None)
        }
        Op::Append {
            chat,
            messages,
            more,
        } => {
            store.append_page(&chat, messages, more);
            (chat, None)
        }
        Op::Loading { chat, loading } => {
            store.set_loading(&chat, loading);
            (chat, None)
        }
        Op::Live { message } => {
            let chat = message.conversation_id.clone();
            let kept = store.append_live(message);
            (chat, Some(kept))
        }
        Op::Edit {
            chat,
            id,
            body,
            seq,
        } => {
            store.update(&chat, &id, |m| {
                m.body = body;
                m.seq = seq.or(m.seq);
            });
            (chat, None)
        }
        Op::Remove { chat, ids } => {
            store.remove(&chat, &ids);
            (chat, None)
        }
        Op::Close { chat } => {
            store.close_window(&chat);
            (chat, None)
        }
        Op::Reconcile {
            chat,
            nonce,
            message,
        } => {
            store.reconcile(&chat, &nonce, message);
            (chat, None)
        }
    }
}

#[test]
fn windows_change_as_the_typescript_ones_do() {
    common::replay("message_windows", |run: &Run| {
        let mut store = Messages::with_cap(run.cap);
        run.ops
            .iter()
            .map(|op| {
                let (chat, answer) = apply(&mut store, op.clone());
                After {
                    answer,
                    window: store.window(&chat).map(seen),
                    gone: store.gone().to_vec(),
                }
            })
            .collect::<Vec<_>>()
    });
}
