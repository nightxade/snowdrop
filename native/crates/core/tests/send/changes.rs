//! Editing, reacting, deleting and pinning.

use snowdrop_core::backend::{EditResult, Feature, Media, OutgoingPreview, SendResult};
use snowdrop_core::error::ErrorKind;
use snowdrop_core::services::send::{EditPreview, OutgoingDraft};

use snowdrop_domain::message::{
    Attachment, LinkPreview, MessageKind, MessageStatus, Quote, StickerContent, SystemAction,
};
use snowdrop_domain::time::DAY;
use snowdrop_domain::{Message, MessageId};

use crate::fixture::*;

const URL: &str = "https://example.org/post";

fn past_the_window(f: &mut Fixture) {
    f.advance(u64::try_from(DAY).unwrap() + 10);
}

// On a message on its way, or failed

/// A send that waits for its answer.
fn on_its_way(
    f: &mut Fixture,
    text: &str,
) -> futures_channel::oneshot::Sender<snowdrop_core::Result<SendResult>> {
    let answer = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), text)));
    answer
}

#[test]
fn changes_to_a_message_on_its_way_show_at_once_and_go_out_after_it() {
    let mut f = Fixture::new();
    let answer = on_its_way(&mut f, "hi");
    let pending = f.last();
    assert!(f.edit(&pending.id, "hi edited"));
    assert!(f.wait(f.send.react(&f.last(), "👍", false)).unwrap());
    assert!(f.wait(f.send.pin(&f.last(), true)).unwrap());
    let row = f.last();
    assert_eq!(
        (row.body.as_str(), row.reactions.len(), row.pinned),
        ("hi edited", 1, Some(true))
    );
    assert_eq!(f.preview().as_deref(), Some("hi edited"));
    let told = f.asked("");
    assert!(told.iter().all(|a| a.starts_with("send")), "{told:?}");

    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    let told = f.asked("");
    let calls: Vec<&str> = told.iter().filter_map(|a| a.split(' ').next()).collect();
    assert_eq!(calls, ["react", "edit", "pin"]);
    assert!(told[1].contains(&format!("target_sent_at: {SENT}")));
    for m in [f.last(), f.history().remove(0)] {
        assert_eq!(m.id, MessageId::new(&"me".into(), SENT));
        assert_eq!(
            (m.body.as_str(), m.reactions.len(), m.pinned),
            ("hi edited", 1, Some(true))
        );
    }
    assert!(f.is_idle());
}

#[test]
fn a_change_that_fails_after_the_send_is_taken_back() {
    let mut f = Fixture::new();
    let answer = on_its_way(&mut f, "hi");
    let pending = f.last();
    assert!(f.edit(&pending.id, "changed"));
    f.wait(f.send.react(&pending, "👍", false)).unwrap();
    f.backend.edit.once(Err(no()));
    f.backend.react.once(Err(no()));
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    let row = f.last();
    assert_eq!(
        (row.body.as_str(), row.edits, row.reactions.len()),
        ("hi", None, 0)
    );
    assert_eq!(f.preview().as_deref(), Some("hi"));
}

#[test]
fn an_unsent_message_deleted_on_its_way_is_gone() {
    let mut f = Fixture::new();
    let answer = on_its_way(&mut f, "oops");
    assert!(f.wait(f.send.delete_for_everyone(&f.last())).unwrap());
    assert!(f.last().deleted);
    answer.send(Err(untrusted())).unwrap();
    f.settle();
    assert!(f.list().is_empty() && f.history().is_empty() && f.outbox().is_empty());
    assert!(
        f.blocked.borrow().is_empty(),
        "nothing is left to ask about"
    );
    assert!(f.is_idle());
}

#[test]
fn an_edit_on_its_way_is_what_the_next_try_sends() {
    let mut f = Fixture::new();
    let answer = on_its_way(&mut f, "tpyo");
    let id = f.last().id;
    assert!(f.edit(&id, "typp"));
    f.advance(1);
    assert!(f.edit(&id, "typo"));
    f.wait(f.send.react(&f.last(), "👍", false)).unwrap();
    answer.send(Err(untrusted())).unwrap();
    f.settle();
    for row in [f.last(), f.stored(&id).unwrap()] {
        assert_eq!(
            (row.status, row.body.as_str()),
            (MessageStatus::Failed, "typo")
        );
        assert_eq!(
            (row.edits, row.edited_at, row.reactions.len()),
            (None, None, 0)
        );
    }
    assert_eq!(f.blocked.borrow().len(), 1);
    // The new text is what a restart finds, too.
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    f.asked("");
    f.wait(f.send.retry("n1")).unwrap();
    assert!(f.asked("send")[0].contains("\"typo\""));
    assert_eq!(f.history()[0].body, "typo");
}

#[test]
fn a_message_that_may_have_gone_out_keeps_what_it_said() {
    let mut f = Fixture::new();
    let answer = on_its_way(&mut f, "sent?");
    assert!(f.edit(&f.last().id, "edited"));
    assert!(f.wait(f.send.delete_for_everyone(&f.last())).unwrap());
    answer.send(Err(silent())).unwrap();
    f.settle();
    let row = f.last();
    assert!(row.send_unconfirmed && !row.deleted);
    assert_eq!(row.body, "sent?");
    f.asked("");
    f.wait(f.send.retry("n1")).unwrap();
    assert!(f.asked("send")[0].contains("sent?"));
}

#[test]
fn a_failed_message_is_edited_and_deleted_without_telling_anyone() {
    let mut f = Fixture::new();
    f.backend.send.always(Err(down()));
    f.text("tpyo");
    f.asked("");
    assert!(f.edit(&f.last().id, "typo"));
    assert_eq!((f.last().body.as_str(), f.last().edits), ("typo", None));
    assert_eq!(f.stored(&f.last().id).unwrap().body, "typo");
    f.backend.send.always(Ok(sent(SENT)));
    f.wait(f.send.retry("n1")).unwrap();
    assert!(f.asked("send")[0].contains("\"typo\""));

    f.backend.send.always(Err(down()));
    f.text("never mind");
    f.asked("");
    assert!(f.wait(f.send.delete_for_everyone(&f.last())).unwrap());
    f.text("nor this");
    f.asked("");
    f.wait(f.send.delete_for_me(&f.last())).unwrap();
    assert_eq!(f.asked(""), [""; 0]);
    assert_eq!(f.list().len(), 1);
    assert!(f.outbox().is_empty());
}

#[test]
fn an_unsent_message_changed_after_its_send_is_gone_is_left_alone() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    let ghost = Message {
        id: MessageId::pending("n1"),
        ..mine
    };
    assert!(!f.wait(f.send.react(&ghost, "👍", false)).unwrap());
    assert!(f.asked("react").is_empty());
}

// Edits

#[test]
fn an_edit_shows_at_once_and_is_taken_back_if_it_fails() {
    let mut f = Fixture::new();
    let mine = f.sent_text("tpyo");
    assert!(f.edit(&mine.id, "typo"));
    let after = f.last();
    assert_eq!((after.body.as_str(), after.edits), ("typo", Some(1)));
    let stored = f.stored(&mine.id).unwrap();
    assert_eq!(stored.edited_at, Some(SENT + 1000), "the server's time");
    assert_eq!(f.preview().as_deref(), Some("typo"));

    f.advance(5000);
    f.backend.edit.once(Err(no()));
    assert!(!f.edit(&mine.id, "typo again"));
    assert_eq!((f.last().body.as_str(), f.last().edits), ("typo", Some(1)));
    assert_eq!(f.preview().as_deref(), Some("typo"));
    f.asked("");
    assert!(!f.edit(&mine.id, "typo"), "nothing changed");
    assert!(!f.edit(&mine.id, "  "), "that would be a delete");
    assert!(f.asked("edit").is_empty());
}

#[test]
fn an_edit_repeats_the_quote() {
    let mut f = Fixture::new();
    let quote = Quote {
        author_id: "ana".into(),
        sent_at: NOW - 1000,
        text: "the original".into(),
        ranges: None,
        attachments: None,
        sticker: None,
    };
    let draft = OutgoingDraft::text(chat(), "reply");
    let mine = f.draft(OutgoingDraft {
        quote: Some(quote),
        ..draft
    });
    assert!(f.edit(&mine.id, "reply, edited"));
    assert!(f.asked("edit")[0].contains("the original"));
}

#[test]
fn what_can_no_longer_be_edited_or_deleted_is_not() {
    let mut f = Fixture::new();
    f.deliver(message_from("ana", NOW, "theirs"));
    let theirs = f.last();
    assert!(!f.edit(&theirs.id, "mine now"));
    assert_eq!(f.shown(&theirs.id).unwrap().body, "theirs");
    assert!(!f.wait(f.send.delete_for_everyone(&theirs)).unwrap());
    let sticker = StickerContent {
        pack_id: "p".into(),
        sticker_id: 1,
        emoji: None,
        url: None,
        backup_attachment: None,
    };
    let nonce = f.wait(f.send.send_sticker(chat(), sticker, None)).unwrap();
    let sticker = f.row(&nonce).unwrap();
    assert!(!f.edit(&sticker.id, "caption"));

    f.backend.send.always(Ok(sent(SENT + 1)));
    let mine = f.sent_text("v0");
    for n in 1..=10 {
        f.advance(1000);
        assert!(f.edit(&mine.id, &format!("v{n}")));
    }
    assert!(!f.edit(&mine.id, "v11"));
    f.backend.send.always(Ok(sent(f.app.runtime.now())));
    let late = f.sent_text("late");
    f.asked("");
    past_the_window(&mut f);
    assert!(!f.edit(&late.id, "later"));
    assert!(!f.wait(f.send.delete_for_everyone(&late)).unwrap());
    assert_eq!(f.asked(""), [""; 0]);
}

// Edits and link previews

fn with_preview(f: &mut Fixture) -> Message {
    let image = Attachment {
        id: "card".into(),
        content_type: "image/png".into(),
        ..Attachment::default()
    };
    f.backend.send.always(Ok(SendResult {
        preview: Some(LinkPreview {
            url: URL.into(),
            title: Some("A post".into()),
            description: Some("About things".into()),
            image: Some(image),
        }),
        ..sent(SENT)
    }));
    f.sent_text(&format!("read {URL} please"))
}

fn sent_edit(f: &Fixture) -> String {
    f.asked("edit").remove(0)
}

#[test]
fn an_edit_that_keeps_the_link_sends_its_preview_again() {
    let mut f = Fixture::new();
    let mine = with_preview(&mut f);
    let media = Media {
        content_type: "image/png".into(),
        bytes: [1, 2, 3].into(),
    };
    f.backend.attachment.once(Ok(Some(media)));
    assert!(f.edit(&mine.id, &format!("read {URL} now")));
    let edit = sent_edit(&f);
    assert!(
        edit.contains("About things") && edit.contains("Memory(3 bytes)"),
        "{edit}"
    );
    assert_eq!(f.last().previews, mine.previews);
    // Without the picture the card still goes.
    assert!(f.edit(&mine.id, &format!("read {URL} then")));
    let edit = sent_edit(&f);
    assert!(
        edit.contains("About things") && edit.contains("image: None"),
        "{edit}"
    );
}

#[test]
fn an_edit_without_the_link_or_with_drop_has_no_preview() {
    for (text, preview) in [
        ("never mind".to_owned(), EditPreview::Keep),
        (format!("read {URL}"), EditPreview::Drop),
    ] {
        let mut f = Fixture::new();
        let mine = with_preview(&mut f);
        assert!(f.edit_with(&mine.id, &text, preview));
        assert!(sent_edit(&f).ends_with("preview: None }"));
        assert_eq!(f.last().previews, None);
        assert_eq!(f.stored(&mine.id).unwrap().previews, None);
    }
}

#[test]
fn an_edit_of_a_message_with_files_sends_no_preview() {
    let mut f = Fixture::new();
    let shown = with_preview(&mut f);
    let mine = Message {
        attachments: vec![Attachment::default()],
        previews: shown.previews,
        ..message_from("me", SENT + 9, &format!("read {URL}"))
    };
    f.deliver(mine);
    assert!(f.edit(&f.last().id, &format!("read {URL} now")));
    assert!(sent_edit(&f).ends_with("preview: None }"));
}

#[test]
fn an_edit_can_bring_a_new_preview() {
    let mut f = Fixture::new();
    let mine = with_preview(&mut f);
    let fresh = |url: &str| {
        EditPreview::New(OutgoingPreview {
            url: url.into(),
            title: "Another".into(),
            description: None,
            image: Some(file("", "image/png", b"new")),
        })
    };
    let other = "https://example.net/other";
    let answer = f.backend.edit.held();
    let edit = f.send.edit(
        &chat(),
        &mine.id,
        format!("see {other}"),
        Vec::new(),
        fresh(other),
    );
    f.begin(edit);
    let shown = f.last().previews.unwrap().remove(0);
    assert_eq!(shown.title.as_deref(), Some("Another"));
    let picture = shown.image.unwrap().id;
    assert!(f.send.local_file(&picture).is_some());
    let as_sent = LinkPreview {
        url: other.into(),
        title: Some("Another".into()),
        description: None,
        image: Some(Attachment {
            id: "final".into(),
            ..Attachment::default()
        }),
    };
    answer
        .send(Ok(EditResult {
            sent_at: SENT + 1,
            preview: Some(as_sent.clone()),
        }))
        .unwrap();
    f.settle();
    assert_eq!(f.stored(&mine.id).unwrap().previews, Some(vec![as_sent]));
    // Its link has to be in the text.
    f.asked("");
    f.advance(1000);
    assert!(f.edit_with(&mine.id, "see nothing", fresh(other)));
    assert!(sent_edit(&f).ends_with("preview: None }"));
}

#[test]
fn a_failed_edit_brings_the_preview_back() {
    let mut f = Fixture::new();
    let mine = with_preview(&mut f);
    f.backend.edit.once(Err(no()));
    assert!(!f.edit(&mine.id, "no link now"));
    assert_eq!(f.last().previews, mine.previews);
    // The picture of one that was new is let go.
    f.asked("");
    let answer = f.backend.edit.held();
    let fresh = EditPreview::New(OutgoingPreview {
        url: URL.into(),
        title: "New".into(),
        description: None,
        image: Some(file("", "image/png", b"new")),
    });
    f.begin(
        f.send
            .edit(&chat(), &mine.id, format!("again {URL}"), Vec::new(), fresh),
    );
    let picture = f.last().previews.unwrap().remove(0).image.unwrap().id;
    assert!(f.send.local_file(&picture).is_some());
    answer.send(Err(no())).unwrap();
    f.settle();
    assert_eq!(f.last().previews, mine.previews);
    assert_eq!(f.send.local_file(&picture), None);
}

// Reactions

#[test]
fn a_reaction_is_toggled_and_replaced() {
    let mut f = Fixture::new();
    let mine = f.sent_text("react to me");
    let emoji =
        |f: &Fixture| -> Vec<String> { f.last().reactions.into_iter().map(|r| r.emoji).collect() };
    for (click, left) in [("👍", vec!["👍"]), ("🎯", vec!["🎯"]), ("🎯", vec![])] {
        f.advance(1);
        assert!(f.wait(f.send.toggle_reaction(&f.last(), click)).unwrap());
        assert_eq!(emoji(&f), left);
        assert_eq!(f.stored(&mine.id).unwrap().reactions.len(), left.len());
    }
}

#[test]
fn a_reaction_that_fails_takes_back_only_itself() {
    let mut f = Fixture::new();
    f.sent_text("hi");
    assert!(f.wait(f.send.react(&f.last(), "👍", false)).unwrap());
    f.advance(1);
    let slow = f.backend.react.held();
    f.begin(f.send.react(&f.last(), "🎯", false));
    let id = f.last().id;
    f.app.stores.messages.update(|m| {
        m.update(&chat(), &id, |m| {
            m.reactions.push(reaction("ana", "❤️", NOW));
        });
    });
    slow.send(Err(no())).unwrap();
    f.settle();
    let mut left: Vec<_> = f.last().reactions.into_iter().map(|r| r.emoji).collect();
    left.sort();
    assert_eq!(left, ["❤️", "👍"]);
    // Taking one back that fails brings it back.
    f.advance(1);
    f.backend.react.once(Err(no()));
    assert!(!f.wait(f.send.react(&f.last(), "👍", true)).unwrap());
    assert_eq!(f.last().reactions.len(), 2);
}

#[test]
fn a_message_not_on_screen_can_be_changed_too() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    f.app.stores.messages.update(|m| m.close_window(&chat()));
    assert!(f.wait(f.send.react(&mine, "👍", false)).unwrap());
    assert_eq!(f.stored(&mine.id).unwrap().reactions.len(), 1);
    let unknown = message_from("ana", 7, "never stored");
    assert!(!f.wait(f.send.react(&unknown, "👍", false)).unwrap());
}

// Deleting

#[test]
fn a_delete_for_everyone_shows_at_once_also_in_the_preview() {
    let mut f = Fixture::new();
    let mine = f.sent_text("oops");
    let slow = f.backend.delete.held();
    f.begin(f.send.delete_for_everyone(&mine));
    let conversations = f
        .app
        .stores
        .conversations
        .get()
        .last_message(&chat())
        .cloned();
    assert!(f.last().deleted && conversations.unwrap().deleted);
    slow.send(Err(no())).unwrap();
    f.settle();
    assert_eq!((f.last().body.as_str(), f.last().deleted), ("oops", false));
    assert_eq!(f.preview().as_deref(), Some("oops"));
    assert!(f.wait(f.send.delete_for_everyone(&f.last())).unwrap());
    assert!(f.stored(&mine.id).unwrap().deleted);
    assert!(
        !f.wait(f.send.delete_for_everyone(&f.last())).unwrap(),
        "already"
    );
}

#[test]
fn the_preview_moves_on_whatever_becomes_of_an_older_message() {
    let mut f = Fixture::new();
    let mine = f.sent_text("mine");
    let slow = f.backend.edit.held();
    let edit = f.send.edit(
        &chat(),
        &mine.id,
        "changed".into(),
        Vec::new(),
        EditPreview::Keep,
    );
    f.begin(edit);
    f.deliver(message_from("ana", NOW + 9, "newer"));
    slow.send(Err(no())).unwrap();
    f.settle();
    assert_eq!(f.preview().as_deref(), Some("newer"));
}

#[test]
fn an_admin_deletes_someone_elses_message() {
    let mut f = Fixture::new();
    let mut theirs = message_from("ana", NOW, "spam");
    theirs.attachments = vec![Attachment {
        id: "f1".into(),
        ..Attachment::default()
    }];
    f.deliver(theirs);
    let theirs = f.last();
    let features = f.backend.features.get();
    f.backend
        .features
        .set(features.with(Feature::AttachmentDelete));
    f.backend.delete.once(Err(no()));
    assert!(!f.wait(f.send.admin_delete(&theirs)).unwrap());
    assert_eq!(f.last(), theirs);
    assert!(f.asked("delete attachments").is_empty());
    assert!(f.wait(f.send.admin_delete(&theirs)).unwrap());
    assert_eq!(f.last().deleted_by, Some("me".into()));
    assert_eq!(f.asked("delete attachments"), ["delete attachments f1"]);
    past_the_window(&mut f);
    assert!(!f.wait(f.send.admin_delete(&theirs)).unwrap());
    let _never = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "on its way")));
    assert!(!f.wait(f.send.admin_delete(&f.last())).unwrap());
}

#[test]
fn a_message_deleted_for_me_is_gone_here_and_on_my_other_devices() {
    let mut f = Fixture::new();
    f.app.stores.ui.update(|u| u.set_window_focused(false));
    f.sent_text("older");
    let mut theirs = message_from("ana", NOW + 9, "newer");
    theirs.attachments = vec![Attachment {
        id: "f1".into(),
        ..Attachment::default()
    }];
    f.deliver(theirs);
    let theirs = f.last();
    let features = f.backend.features.get();
    f.backend
        .features
        .set(features.with(Feature::AttachmentDelete));
    f.asked("");
    f.wait(f.send.delete_for_me(&theirs)).unwrap();
    assert_eq!(f.preview().as_deref(), Some("older"));
    assert_eq!(f.stored(&theirs.id), None);
    assert!(f.deleted.is_tombstoned(&theirs.id));
    assert!(f.sync.expiry().was_purged(&theirs.id));
    assert_eq!(f.app.stores.conversations.get().unread(&chat()).count, 0);
    assert_eq!(
        f.asked("delete"),
        [
            "delete attachments f1".to_owned(),
            format!("delete for me group:walks {}", theirs.id)
        ]
    );
    // Told of again, it does not come back.
    f.deliver(message_from("ana", NOW + 9, "newer"));
    assert_eq!(f.list().len(), 1);
    // A failure there changes nothing here.
    f.backend.sync_delete.always(Err(no()));
    f.wait(f.send.delete_for_me(&f.last())).unwrap();
    assert!(f.list().is_empty());
}

#[test]
fn a_message_that_cannot_be_deleted_for_me_stays_whole() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    f.asked("");
    f.fail_storage(0, 1);
    assert_eq!(
        f.wait(f.send.delete_for_me(&mine)).unwrap_err().kind,
        ErrorKind::Io
    );
    assert_eq!(f.list().len(), 1);
    assert_eq!(f.preview().as_deref(), Some("hi"));
    assert!(!f.deleted.is_tombstoned(&mine.id));
    assert!(f.asked("delete").is_empty());
}

#[test]
fn a_line_deleted_for_me_is_nobody_elses_business() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    f.wait(f.send.pin(&mine, true)).unwrap();
    let line = f
        .list()
        .into_iter()
        .find(|m| m.kind == MessageKind::System)
        .unwrap();
    f.asked("");
    f.wait(f.send.delete_for_me(&line)).unwrap();
    assert!(f.asked("delete").is_empty());
}

// Pins

fn pin_lines(f: &Fixture) -> Vec<Message> {
    let system = |m: &Message| m.kind == MessageKind::System;
    f.list().into_iter().filter(system).collect()
}

#[test]
fn a_pin_gets_a_line_that_leads_to_the_message() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    assert!(f.wait(f.send.pin(&mine, true)).unwrap());
    assert_eq!(f.shown(&mine.id).unwrap().pinned, Some(true));
    assert_eq!(f.stored(&mine.id).unwrap().pinned, Some(true));
    let line = pin_lines(&f).remove(0);
    assert_eq!(line.system_text.as_deref(), Some("You pinned a message"));
    let action = SystemAction::GoToMessage {
        message_id: mine.id.clone(),
    };
    assert_eq!(line.system_action, Some(action));

    f.backend.pin.once(Err(no()));
    let pinned = f.shown(&mine.id).unwrap();
    assert!(!f.wait(f.send.pin(&pinned, false)).unwrap());
    assert_eq!(f.shown(&mine.id).unwrap().pinned, Some(true));
    f.advance(1000);
    assert!(f.wait(f.send.pin(&pinned, false)).unwrap());
    assert_eq!(f.shown(&mine.id).unwrap().pinned, None);
    assert_eq!(pin_lines(&f).len(), 1, "no line for an unpin");
}

#[test]
fn a_pin_that_fails_or_cannot_be_leaves_no_line() {
    let mut f = Fixture::new();
    let mine = f.sent_text("hi");
    f.backend.pin.once(Err(no()));
    assert!(!f.wait(f.send.pin(&mine, true)).unwrap());
    let deleted = Message {
        deleted: true,
        ..mine.clone()
    };
    assert!(!f.wait(f.send.pin(&deleted, true)).unwrap());
    let line = Message {
        kind: MessageKind::System,
        ..mine
    };
    assert!(!f.wait(f.send.pin(&line, true)).unwrap());
    assert!(pin_lines(&f).is_empty());
    assert_eq!(f.last().pinned, None);
}

#[test]
fn what_the_backend_cannot_do_is_not_asked_of_it() {
    let mut f = Fixture::new();
    f.deliver(message_from("ana", NOW, "theirs"));
    let theirs = f.last();
    let none = [Feature::Pins; 0].into_iter().collect();
    f.backend.features.set(none);
    f.asked("");
    assert!(!f.wait(f.send.pin(&theirs, true)).unwrap());
    assert!(!f.wait(f.send.admin_delete(&theirs)).unwrap());
    assert!(!f.wait(f.send.set_expire_timer(&chat(), 60)));
    f.wait(f.send.delete_for_me(&theirs)).unwrap();
    assert_eq!(f.asked(""), [""; 0]);
}
