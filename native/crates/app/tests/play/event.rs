//! Events as the TypeScript's backends report them.

use serde_json::Value;
use snowdrop_core::backend::{
    ClearedChat, DeletedForMe, Edited, Event, MessageRef, PhoneAnswer, ReceiptKind,
};
use snowdrop_domain::message::PollVote;

use super::{maybe, of};

fn message_ref(from: &Value, author: &str, sent_at: &str) -> MessageRef {
    MessageRef {
        author: of(from, author),
        sent_at: of(from, sent_at),
    }
}

fn refs(from: &Value) -> Vec<MessageRef> {
    let all = from.as_array().into_iter().flatten();
    all.map(|m| message_ref(m, "authorId", "sentAt")).collect()
}

pub fn read(name: &str, e: &Value) -> Event {
    let server_at = maybe(e, "serverAt");
    match name {
        "status" => Event::Status(serde_json::from_value(e.clone()).expect("a status")),
        "messageEdited" => Event::Edited(Box::new(Edited {
            chat: of(e, "conversationId"),
            target: message_ref(e, "authorId", "targetSentAt"),
            body: of(e, "body"),
            ranges: of(e, "ranges"),
            edited_at: of(e, "editedAt"),
            server_at,
            previews: Vec::new(),
        })),
        "messageDeleted" => Event::Deleted {
            chat: of(e, "conversationId"),
            target: message_ref(e, "authorId", "targetSentAt"),
            by_admin: maybe(e, "deletedBy"),
        },
        "messagePinned" => Event::Pinned {
            chat: of(e, "conversationId"),
            target: message_ref(e, "targetAuthorId", "targetSentAt"),
            pinned: of(e, "pinned"),
            by: of(e, "by"),
            at: of(e, "at"),
        },
        "reaction" => Event::Reaction {
            chat: of(e, "conversationId"),
            target: message_ref(e, "targetAuthorId", "targetSentAt"),
            reaction: of(e, "reaction"),
            remove: of(e, "remove"),
            server_at,
        },
        "receipt" => Event::Receipt {
            from: of(e, "authorId"),
            sent_ats: of(e, "sentAts"),
            kind: match of::<String>(e, "type").as_str() {
                "delivered" => ReceiptKind::Delivered,
                "read" => ReceiptKind::Read,
                _ => ReceiptKind::Viewed,
            },
        },
        "typing" => Event::Typing {
            chat: of(e, "conversationId"),
            who: of(e, "authorId"),
            typing: of(e, "typing"),
        },
        "readSync" => Event::ReadElsewhere {
            messages: refs(&e["messages"]),
            at: maybe(e, "readAt"),
        },
        "messageRequestResponse" => Event::RequestAnswered {
            chat: of(e, "conversationId"),
            also_known_as: None,
            answer: match of::<String>(e, "answer").as_str() {
                "accept" => PhoneAnswer::Accept,
                "delete" => PhoneAnswer::Delete,
                "block" => PhoneAnswer::Block,
                other => panic!("no story has {other} yet"),
            },
            at: of(e, "at"),
        },
        "identityVerified" => Event::IdentityMarked {
            contact: of(e, "contactId"),
            verified: of(e, "verified"),
            at: of(e, "at"),
        },
        "deleteForMe" => Event::DeletedForMe(Box::new(deleted(e))),
        "pollVote" => vote(e),
        "pollTerminate" => Event::PollEnded {
            chat: of(e, "conversationId"),
            target: message_ref(e, "authorId", "targetSentAt"),
            at: of(e, "at"),
            server_at,
        },
        "conversationUpdated" => {
            Event::ConversationUpdated(serde_json::from_value(e.clone()).expect("a chat"))
        }
        "contactUpdated" => {
            Event::ContactUpdated(serde_json::from_value(e.clone()).expect("a contact"))
        }
        _ => panic!("the player does not know the event {name}"),
    }
}

fn vote(e: &Value) -> Event {
    Event::PollVote {
        chat: of(e, "conversationId"),
        target: message_ref(e, "targetAuthorId", "targetSentAt"),
        vote: PollVote {
            voter_id: of(e, "voterId"),
            option_indexes: of(e, "optionIndexes"),
            vote_count: of(e, "voteCount"),
            at: of(e, "at"),
        },
        server_at: maybe(e, "serverAt"),
    }
}

fn deleted(e: &Value) -> DeletedForMe {
    let messages = e["messages"].as_array().into_iter().flatten();
    let chats = e["conversations"].as_array().into_iter().flatten();
    DeletedForMe {
        messages: messages
            .map(|m| {
                (
                    of(m, "conversationId"),
                    message_ref(m, "authorId", "sentAt"),
                )
            })
            .collect(),
        chats: chats
            .map(|c| ClearedChat {
                chat: of(c, "conversationId"),
                newest: refs(&c["mostRecent"]),
                newest_lasting: refs(&c["mostRecentNonExpiring"]),
                whole: of(c, "isFullDelete"),
            })
            .collect(),
        attachments: Vec::new(),
        server_at: maybe(e, "serverAt"),
    }
}
