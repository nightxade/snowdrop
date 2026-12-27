//! Custom emoji in the text of a message: whose pictures they are, and what stands there until
//! those are here.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::custom_emoji::{CustomEmoji, emoji_image_key};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::message::{Attachment, CustomEmojiDelivery, SentCustomEmoji};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};
use snowdrop_view::body::{Body, Kind};
use snowdrop_view::{EmojiPictures, Files, OpenChat, Said, Written};

const PARTY: &str = "data:image/png;base64,aGk=";
const OTHER: &str = "data:image/png;base64,aG8=";

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    files: Files,
    open: OpenChat,
    changes: Rc<Cell<usize>>,
}

fn chat() -> ConversationId {
    ConversationId::group("g1")
}

fn message(author: &str, body: &str) -> Message {
    Message {
        body: body.to_owned(),
        ..Message::new(chat(), ContactId::from(author), 5)
    }
}

fn delivered(name: &str, id: &str) -> CustomEmojiDelivery {
    CustomEmojiDelivery {
        name: name.to_owned(),
        attachment: Attachment {
            id: id.to_owned(),
            content_type: "image/png".to_owned(),
            ..Attachment::default()
        },
    }
}

fn media(bytes: &[u8]) -> Media {
    Media {
        content_type: "image/png".to_owned(),
        bytes: bytes.to_vec().into(),
    }
}

/// The text with its pictures in brackets.
fn read(body: &Body) -> String {
    let pieces = body.pieces.iter().map(|piece| match &piece.kind {
        Kind::Emoji(name) => format!("[{name}]"),
        Kind::Link(_) => format!("<{}>", piece.text),
        _ => piece.text.clone(),
    });
    pieces.collect()
}

impl Here {
    fn new() -> Self {
        let time = TestRuntime::starting_at(1000);
        let spaces = json!({ "spaces": {}, "rail": [] });
        let (app, backend) = app_of(&time, &spaces, [Feature::Attachments]);
        let local = &app.stores.local;
        local.update(|l| l.mark_accepted(&chat(), 1));
        backend.take_asked();
        let dates = Rc::new(DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").unwrap());
        Self {
            time,
            files: Files::new(Rc::clone(&app)),
            open: OpenChat::new(&app, dates, chat()),
            app,
            backend,
            changes: Rc::default(),
        }
    }

    fn collect(&self, name: &str, url: &str) {
        let emoji = CustomEmoji::image(name, url).unwrap();
        let local = &self.app.stores.local;
        local.update(|l| l.save_custom_emoji(emoji)).unwrap();
    }

    fn written(&mut self, message: Message) -> Written {
        let id: MessageId = message.id.clone();
        let messages = &self.app.stores.messages;
        messages.update(|m| m.replace_window(&chat(), vec![message], false, false));
        self.time.settle();
        match self.open.message(&id, true).unwrap().said {
            Said::Text(written) => written,
            _ => panic!("it has a text"),
        }
    }

    fn pictures(&self, written: &Written) -> EmojiPictures {
        let count = Rc::clone(&self.changes);
        let text = written.emoji.as_ref().unwrap();
        self.files.emoji(text, move || count.set(count.get() + 1))
    }
}

#[test]
fn a_received_emoji_is_the_one_that_came_with_the_message() {
    let mut here = Here::new();
    // Of the same name, but not what the sender meant.
    here.collect("party", OTHER);
    here.backend.attachment.always(Ok(Some(media(b"party"))));
    let written = here.written(Message {
        custom_emoji: Some(vec![delivered("party", "p")]),
        ..message("ana", "so :party: and :else:")
    });
    let pictures = here.pictures(&written);
    // Its name stands there until the picture does.
    assert_eq!(read(&pictures.body()), "so :party: and :else:");
    assert_eq!(read(&written.plain), "so :party: and :else:");
    here.time.settle();
    assert_eq!(here.changes.get(), 1);
    assert_eq!(read(&pictures.body()), "so [party] and :else:");
    assert_eq!(pictures.picture("party"), Some(media(b"party")));
    assert_eq!(pictures.picture("else"), None);
    let came = pictures.delivery("party").unwrap();
    assert_eq!(came.files[0].id, "p");
}

#[test]
fn without_pictures_a_text_is_only_a_text() {
    let mut here = Here::new();
    here.collect("party", OTHER);
    assert!(here.written(message("ana", "so :party:")).emoji.is_none());
    assert!(here.written(message("me", "no :else:")).emoji.is_none());
    // Sent when the collection had none, whatever it has now.
    let sent = Message {
        sent_emoji: Some(Vec::new()),
        ..message("me", "so :party:")
    };
    assert!(here.written(sent).emoji.is_none());
}

#[test]
fn an_own_message_keeps_the_picture_it_was_sent_with() {
    let mut here = Here::new();
    here.collect("party", OTHER);
    let key = emoji_image_key(PARTY);
    let archive = &here.app.app().archive;
    let stored = key.clone();
    let kept = archive.run(move |h| h.put_emoji_image(&stored, PARTY.as_bytes()));
    here.time.block_on(kept).unwrap();
    let sent = Message {
        sent_emoji: Some(vec![SentCustomEmoji {
            name: "party".to_owned(),
            image: key,
        }]),
        ..message("me", ":party:")
    };
    let written = here.written(sent);
    let pictures = here.pictures(&written);
    assert_eq!(read(&pictures.body()), ":party:");
    here.time.settle();
    assert_eq!(read(&pictures.body()), "[party]");
    assert!(pictures.body().jumbo && !written.plain.jumbo);
    assert_eq!(pictures.picture("party"), Some(media(b"hi")));
    assert!(pictures.delivery("party").is_none(), "it is the user's own");
    // The next time it is there at once.
    assert_eq!(read(&here.pictures(&written).body()), "[party]");
}

#[test]
fn an_own_message_from_before_that_uses_the_collection() {
    let mut here = Here::new();
    here.collect("party", PARTY);
    let written = here.written(message("me", "a :party:"));
    let pictures = here.pictures(&written);
    assert_eq!(read(&pictures.body()), "a [party]");
    assert_eq!(here.changes.get(), 0);
    here.app
        .stores
        .local
        .update(|l| l.remove_custom_emoji("party"));
    assert!(here.written(message("me", "a :party:")).emoji.is_none());
}

#[test]
fn a_strangers_pictures_are_not_fetched() {
    let mut here = Here::new();
    here.backend.attachment.always(Ok(Some(media(b"party"))));
    let request = ConversationId::group("g2");
    let members = vec!["me".into(), "ana".into()];
    let asks = Conversation::group(request.clone(), "Strangers".to_owned(), members);
    here.app
        .stores
        .conversations
        .update(|c| c.upsert_many([asks]));
    let written = {
        let message = Message {
            custom_emoji: Some(vec![delivered("party", "p")]),
            body: ":party:".to_owned(),
            ..Message::new(request.clone(), ContactId::from("ana"), 5)
        };
        let id = message.id.clone();
        let messages = &here.app.stores.messages;
        messages.update(|m| m.replace_window(&request, vec![message], false, false));
        let dates = Rc::new(DateFormat::new(jiff::tz::TimeZone::UTC, "en-GB").unwrap());
        let open = OpenChat::new(&here.app, dates, request);
        match open.message(&id, true).unwrap().said {
            Said::Text(written) => written,
            _ => panic!("it has a text"),
        }
    };
    let pictures = here.pictures(&written);
    here.time.settle();
    assert_eq!(read(&pictures.body()), ":party:");
    assert!(here.backend.take_asked().is_empty());
}

#[test]
fn a_picture_that_is_none_leaves_the_name() {
    let mut here = Here::new();
    let gone = Error::new(ErrorKind::User, "Could not find attachment with ID: p");
    here.backend.attachment.always(Err(gone));
    let text = Message {
        custom_emoji: Some(vec![delivered("party", "p")]),
        ..message("ana", "so :party:")
    };
    let written = here.written(text);
    let pictures = here.pictures(&written);
    here.time.settle();
    assert_eq!(read(&pictures.body()), "so :party:");

    here.collect("bad", PARTY);
    let written = here.written(message("me", "so :bad:"));
    let pictures = here.pictures(&written);
    assert_eq!(read(&pictures.body()), "so [bad]");
    pictures.is_unreadable("bad");
    assert_eq!(read(&pictures.body()), "so :bad:");
}

/// What runs into a picture is not a whole address; beside a mere name it is.
#[test]
fn an_address_is_judged_by_what_stands_beside_it() {
    let mut here = Here::new();
    here.collect("a", PARTY);
    let written = here.written(message("me", "see x.com:a: ok"));
    let pictures = here.pictures(&written);
    assert_eq!(read(&pictures.body()), "see x.com[a] ok");
}
