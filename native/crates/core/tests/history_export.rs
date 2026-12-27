//! The export: the chat as it was said, and nothing else.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::io::{self, Write};
use std::rc::Rc;

use common::{direct, replay};
use serde::Deserialize;
use snowdrop_core::services::App;
use snowdrop_core::services::history_export::export_history;
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{
    Attachment, CustomEmojiDelivery, LinkPreview, Quote, QuotedAttachment, QuotedSticker,
    SentCustomEmoji, StickerContent,
};
use snowdrop_domain::{ContactId, ConversationId, Message};
use snowdrop_history::Batch;

#[derive(Debug, Deserialize)]
struct Chat {
    conversation: Conversation,
    messages: Vec<Message>,
}

#[derive(Debug, Deserialize)]
struct Input {
    now: Millis,
    me: Option<Contact>,
    contacts: Vec<Contact>,
    chats: Vec<Chat>,
}

fn store(time: &mut TestRuntime, app: &Rc<App>, messages: Vec<Message>) {
    let write = app
        .archive
        .run(move |h| h.upsert_many(messages, Batch::Newer, |held, _| held));
    time.block_on(write).unwrap();
}

/// An app holding these chats.
fn holding(now: Millis, chats: impl IntoIterator<Item = Chat>) -> (TestRuntime, Rc<App>) {
    let mut time = TestRuntime::starting_at(now);
    let app = app(&time, &FakeBackend::new(contact("me"), []));
    for chat in chats {
        app.stores
            .conversations
            .update(|c| c.upsert(chat.conversation));
        store(&mut time, &app, chat.messages);
    }
    (time, app)
}

fn export(time: &mut TestRuntime, app: &Rc<App>) -> String {
    let written = export_history(app, Vec::new(), |_, _| {});
    String::from_utf8(time.block_on(written).unwrap().out).unwrap()
}

/// Byte for byte what `JSON.stringify(data, null, 2)` gives the current app.
#[test]
fn writes_what_the_current_app_writes() {
    replay::<Input, String>("history_export", |input| {
        let chats = input.chats.iter().map(|c| Chat {
            conversation: c.conversation.clone(),
            messages: c.messages.clone(),
        });
        let (mut time, app) = holding(input.now, chats);
        app.stores.session.update(|s| s.me.clone_from(&input.me));
        app.stores
            .contacts
            .update(|c| c.upsert_many(input.contacts.clone()));
        export(&mut time, &app)
    });
}

fn in_c1(sent_at: Millis, body: &str) -> Message {
    let chat = ConversationId::direct(&ContactId::from("c1"));
    Message {
        body: body.to_owned(),
        ..Message::new(chat, ContactId::from("c1"), sent_at)
    }
}

fn c1(messages: Vec<Message>) -> (TestRuntime, Rc<App>) {
    holding(
        0,
        [Chat {
            conversation: direct("c1"),
            messages,
        }],
    )
}

fn parsed(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn leaves_out_disappearing_messages_and_lists_files_without_their_contents() {
    let kept = Message {
        attachments: vec![Attachment {
            id: "a".to_owned(),
            content_type: "image/png".to_owned(),
            file_name: Some("p.png".to_owned()),
            size: Some(9),
            url: Some("data:image/png;base64,AAAA".to_owned()),
            width: Some(4),
            ..Attachment::default()
        }],
        ..in_c1(1, "kept")
    };
    let going = Message {
        expires_at: Some(99),
        ..in_c1(2, "gone soon")
    };
    let once_read = Message {
        expires_after_read_ms: Some(3_600_000),
        ..in_c1(3, "gone once read")
    };
    let (mut time, app) = c1(vec![kept, going, once_read]);
    let text = export(&mut time, &app);
    let data = parsed(&text);
    let messages = data["conversations"][0]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["body"], "kept");
    assert_eq!(
        messages[0]["attachments"],
        serde_json::json!([{ "contentType": "image/png", "fileName": "p.png", "size": 9 }])
    );
    assert!(!text.contains("base64"));
}

#[test]
fn a_message_with_every_field_set_gives_away_no_bytes_urls_or_bookkeeping() {
    let file = Attachment {
        id: "att-1".to_owned(),
        content_type: "image/png".to_owned(),
        file_name: Some("p.png".to_owned()),
        size: Some(9),
        url: Some("data:image/png;base64,QUJD".to_owned()),
        digest: Some("DIGESTVALUE".to_owned()),
        client_uuid: Some("UUIDVALUE".to_owned()),
        blurhash: Some("BLURVALUE".to_owned()),
        ..Attachment::default()
    };
    let message = Message {
        attachments: vec![file.clone()],
        previews: Some(vec![LinkPreview {
            url: "https://x.invalid/page".to_owned(),
            title: Some("T".to_owned()),
            description: Some("D".to_owned()),
            image: Some(file.clone()),
        }]),
        custom_emoji: Some(vec![CustomEmojiDelivery {
            name: "cat".to_owned(),
            attachment: file.clone(),
        }]),
        unshown_attachment_ids: Some(vec!["UNSHOWN".to_owned()]),
        sent_emoji: Some(vec![SentCustomEmoji {
            name: "cat".to_owned(),
            image: "EMOJIKEY".to_owned(),
        }]),
        sticker: Some(StickerContent {
            pack_id: "aa".to_owned(),
            sticker_id: 1,
            emoji: Some("x".to_owned()),
            url: Some("blob:STICKERURL".to_owned()),
            backup_attachment: Some(file),
        }),
        quote: Some(Quote {
            author_id: "bo".into(),
            sent_at: 1,
            text: "quoted".to_owned(),
            ranges: Some(Vec::new()),
            attachments: Some(vec![QuotedAttachment {
                content_type: "image/gif".to_owned(),
                file_name: None,
            }]),
            sticker: Some(QuotedSticker {
                emoji: Some("QUOTEDSTICKER".to_owned()),
            }),
        }),
        history_cursor: Some("CURSORVALUE".to_owned()),
        failed_recipients: Some(vec!["FAILEDID".into()]),
        failure_reason: Some("FAILREASON".to_owned()),
        blocked_by_identity: Some(vec!["BLOCKEDID".into()]),
        nonce: Some("NONCEVALUE".to_owned()),
        ..in_c1(5, "hello")
    };
    let (mut time, app) = c1(vec![message]);
    let text = export(&mut time, &app);
    for hidden in [
        "base64",
        "blob:",
        "http",
        "STICKERURL",
        "DIGESTVALUE",
        "UUIDVALUE",
        "BLURVALUE",
        "att-1",
        "UNSHOWN",
        "EMOJIKEY",
        "QUOTEDSTICKER",
        "CURSORVALUE",
        "historyCursor",
        "FAILEDID",
        "FAILREASON",
        "BLOCKEDID",
        "NONCEVALUE",
        "\"seq\"",
    ] {
        assert!(!text.contains(hidden), "{hidden}");
    }
    assert!(text.contains("hello") && text.contains("quoted"));
}

#[test]
fn writes_a_long_chat_whole_and_in_order_and_says_how_far_it_is() {
    let long: Vec<Message> = (1..=1201).map(|at| in_c1(at, "x")).collect();
    let empty = Chat {
        conversation: direct("c2"),
        messages: Vec::new(),
    };
    let first = Chat {
        conversation: direct("c1"),
        messages: long,
    };
    let (mut time, app) = holding(0, [first, empty]);
    let told = Rc::new(std::cell::RefCell::new(Vec::new()));
    let hears = Rc::clone(&told);
    let written = export_history(&app, Vec::new(), move |done, total| {
        hears.borrow_mut().push((done, total));
    });
    let written = time.block_on(written).unwrap();
    assert_eq!((written.messages, &*written.day), (1201, "1970-01-01"));
    let data = parsed(&String::from_utf8(written.out).unwrap());
    let sent: Vec<i64> = data["conversations"][0]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["sentAt"].as_i64().unwrap())
        .collect();
    assert_eq!(sent, (1..=1201).collect::<Vec<_>>());
    assert_eq!(data["conversations"][1]["messages"], serde_json::json!([]));
    assert_eq!(*told.borrow(), [(1, 2), (2, 2)]);
}

struct Full;

impl Write for Full {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::StorageFull.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn says_so_when_it_cannot_write() {
    let (mut time, app) = c1(Vec::new());
    let written = export_history(&app, Full, |_, _| {});
    assert!(
        time.block_on(async move { written.await.map(|_| ()) })
            .is_err()
    );
}
