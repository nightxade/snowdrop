use std::rc::Rc;

use futures_channel::oneshot;
use snowdrop_core::archive::Step;
use snowdrop_core::backend::{
    Event, FailureReason, Feature, FileData, MessageRef, OutgoingFile, OutgoingPreview,
    ReceiptKind, RecipientFailure, SendResult,
};
use snowdrop_core::error::{Error, ErrorKind, Outcome};
use snowdrop_core::services::send::{
    DraftFormat, DraftPipeline, EditPreview, MESSAGE_TOO_LONG, OutgoingDraft,
};
use snowdrop_core::stores::custom_emoji::{CustomEmoji, emoji_image_key};
use snowdrop_domain::MessageId;
use snowdrop_domain::body_limit::MAX_BODY_BYTES;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{
    Attachment, BodyRange, LinkPreview, MessageStatus, Quote, RangeKind, ReceiptStatus,
    StickerContent, TextStyle,
};

use crate::fixture::*;

const PNG: &str = "data:image/png;base64,aGk=";

fn text(content: &str) -> OutgoingDraft {
    OutgoingDraft::text(chat(), content)
}

fn real(at: Millis) -> MessageId {
    MessageId::new(&"me".into(), at)
}

#[test]
fn a_message_shows_as_pending_in_its_place_and_becomes_the_real_one() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    let sending = f.begin(f.send.send(text("hello **world**")));
    let pending = f.last();
    assert_eq!(pending.id, MessageId::pending("n1"));
    assert_eq!(pending.status, MessageStatus::Pending);
    assert_eq!(pending.body, "hello world");
    let bold = BodyRange {
        start: 6,
        length: 5,
        kind: RangeKind::Style(TextStyle::Bold),
    };
    assert_eq!(pending.ranges, [bold]);
    assert_eq!(f.outbox().len(), 1);
    assert_eq!(
        f.stored(&pending.id).unwrap().status,
        MessageStatus::Pending
    );

    // What comes meanwhile is after it.
    f.deliver(message_from("ana", NOW + 1, "me too"));
    f.advance(100);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert_eq!(sending.take().unwrap().unwrap().as_deref(), Some("n1"));
    let shown = f.list();
    assert_eq!(shown[0].id, real(SENT));
    assert_eq!(shown[0].status, MessageStatus::Sent);
    assert_eq!(shown[0].nonce.as_deref(), Some("n1"));
    assert_eq!(shown[0].received_at, NOW);
    assert_eq!(shown[1].body, "me too");
    assert_eq!(f.stored(&pending.id), None);
    let stored = f.stored(&shown[0].id).unwrap();
    assert_eq!(
        (stored.body.as_str(), stored.send_started),
        ("hello world", false)
    );
    assert!(f.outbox().is_empty());
    assert!(f.is_idle());
}

#[test]
fn the_send_goes_on_when_nobody_waits_for_it() {
    let mut f = Fixture::new();
    drop(f.send.send(text("leaving this screen")));
    f.settle();
    assert_eq!(f.last().status, MessageStatus::Sent);
}

#[test]
fn there_is_nothing_to_send_in_a_blank_draft() {
    let mut f = Fixture::new();
    assert_eq!(f.try_text("  \n ").unwrap(), None);
    assert!(f.list().is_empty() && f.asked("send").is_empty());
}

#[test]
fn writing_accepts_a_request_and_brings_an_archived_chat_back() {
    let mut f = Fixture::new();
    f.app.stores.local.update(|l| {
        l.mark_deleted(&chat(), 1);
        l.set_archived(&chat(), true);
    });
    f.text("back again");
    let local = f.app.stores.local.get();
    assert!(local.accepted_here(&chat()));
    assert!(!local.conversation(&chat()).unwrap().archived);
}

#[test]
fn without_an_account_nothing_is_sent() {
    let mut f = Fixture::new();
    f.app.stores.session.update(|s| s.me = None);
    assert_eq!(f.try_text("hi").unwrap_err().kind, ErrorKind::NoAccount);
    assert!(f.list().is_empty());
}

#[test]
fn a_mention_is_placed_in_the_text_as_it_goes_out() {
    let mut f = Fixture::new();
    let sent = f.draft(OutgoingDraft {
        mentions: vec!["ana".into()],
        ..text("**hey** \u{fffc} look")
    });
    assert_eq!(sent.body, "hey \u{fffc} look");
    let mention = BodyRange {
        start: 4,
        length: 1,
        kind: RangeKind::Mention("ana".into()),
    };
    assert!(sent.ranges.contains(&mention));
}

#[test]
fn a_draft_can_say_how_it_is_read_whatever_the_setting() {
    let f = Fixture::new();
    let settings = &f.app.stores.settings;
    let body = |text: &str, format| f.send.compose(text, &[], format).body;
    settings.update(|s| s.behaviour.markdown = false);
    assert_eq!(body("**literal**", None), "**literal**");
    let shrug = r"¯\\\_(ツ)\_/¯";
    assert_eq!(body(shrug, Some(DraftFormat::Markdown)), r"¯\_(ツ)_/¯");
    settings.update(|s| s.behaviour.markdown = true);
    assert_eq!(body("**x**", Some(DraftFormat::Plain)), "**x**");
    assert_eq!(body("**x**", None), "x");
}

#[test]
fn a_text_emoticon_goes_out_as_its_text() {
    let f = Fixture::new();
    let shrug = CustomEmoji::text("shrug", r"¯\_(ツ)_/¯").unwrap();
    f.app
        .stores
        .local
        .update(|l| l.save_custom_emoji(shrug))
        .unwrap();
    for format in [DraftFormat::Markdown, DraftFormat::Plain] {
        let composed = f.send.compose("well :shrug: _x_", &[], Some(format));
        assert!(
            composed.body.starts_with(r"well ¯\_(ツ)_/¯ "),
            "{composed:?}"
        );
        let styles = usize::from(format == DraftFormat::Markdown);
        assert_eq!(
            composed.ranges.len(),
            styles,
            "only what was typed is styled"
        );
    }
}

/// Shouts, and hides a tracking parameter.
struct Plugin;

impl DraftPipeline for Plugin {
    fn transform(&self, mut draft: OutgoingDraft) -> OutgoingDraft {
        let clean = |text: &str| text.replace("?t=1", "").replace("quiet", "LOUD");
        draft.text = clean(&draft.text);
        if let Some(preview) = &mut draft.preview {
            preview.url = clean(&preview.url);
        }
        draft
    }
}

#[test]
fn plugins_change_what_goes_out_also_in_an_edit() {
    let mut f = Fixture::with(Rc::new(Plugin));
    let sent = f.sent_text("quiet");
    assert_eq!(sent.body, "LOUD");
    let preview = OutgoingPreview {
        url: "https://example.org/post?t=1".into(),
        title: "A post".into(),
        description: None,
        image: None,
    };
    let edit = "quiet: https://example.org/post?t=1";
    assert!(f.edit_with(&sent.id, edit, EditPreview::New(preview)));
    assert_eq!(f.last().body, "LOUD: https://example.org/post");
    let previews = f.last().previews.unwrap();
    assert_eq!(previews[0].url, "https://example.org/post");
}

// What a message may be

#[test]
fn a_text_over_64_kib_is_refused_counted_as_it_would_go_out() {
    let mut f = Fixture::new();
    let fits = "é".repeat(MAX_BODY_BYTES / 2);
    let error = f.try_text(&format!("{fits}a")).unwrap_err();
    assert_eq!(
        (error.kind, error.detail.as_str()),
        (ErrorKind::User, MESSAGE_TOO_LONG)
    );
    assert_eq!(error.outcome, Outcome::NotSent);
    assert!(f.list().is_empty() && f.outbox().is_empty());
    let sent = f.sent_text(&format!("**{fits}**"));
    let edit = f.send.edit(
        &chat(),
        &sent.id,
        format!("{fits}a"),
        Vec::new(),
        EditPreview::Keep,
    );
    assert_eq!(f.wait(edit).unwrap_err().detail, MESSAGE_TOO_LONG);
    assert!(f.asked("edit").is_empty());
}

#[test]
fn a_file_that_can_never_go_out_is_refused_before_anything_is_stored() {
    let mut f = Fixture::new();
    let mut refused = |files: Vec<OutgoingFile>| {
        let draft = OutgoingDraft {
            files,
            ..text("here")
        };
        let error = f.wait(f.send.send(draft)).unwrap_err();
        assert_eq!(
            error.kind,
            if error.detail.contains("No such") {
                ErrorKind::Io
            } else {
                ErrorKind::User
            }
        );
        assert!(f.list().is_empty() && f.outbox().is_empty());
        error.detail
    };
    assert_eq!(
        refused(vec![file("none.txt", "text/plain", b"")]),
        "“none.txt” is empty."
    );
    let many = refused(vec![file("a", "text/plain", b"a"); 33]);
    assert!(many.contains("at most 32 files"), "{many}");
    let mut gone = file("gone", "text/plain", b"");
    gone.data = FileData::Disk("/nowhere/at/all".into());
    refused(vec![gone]);
}

// Files

fn acknowledged(id: &str, url: Option<&str>) -> Attachment {
    Attachment {
        id: id.into(),
        content_type: "image/png".into(),
        url: url.map(Into::into),
        ..Attachment::default()
    }
}

fn answer_with(f: &Fixture, attachments: Vec<Attachment>) {
    f.backend.send.always(Ok(SendResult {
        attachments: Some(attachments),
        ..sent(SENT)
    }));
}

#[test]
fn a_file_shows_while_it_goes_out_and_its_original_is_kept() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    let photo = OutgoingFile {
        size: Some((40, 20)),
        ..file("a.png", "image/png; x=1", &[1, 2, 3])
    };
    let files = vec![photo.clone(), file("a.txt", "text/plain", b"hello")];
    f.begin(f.send.send(OutgoingDraft { files, ..text("") }));
    let pending = f.last();
    let shown = &pending.attachments[0];
    assert_eq!(shown.id, "n1-0");
    assert_eq!(
        (shown.width, shown.height, shown.size),
        (Some(40), Some(20), Some(3))
    );
    assert_eq!(shown.file_name.as_deref(), Some("a.png"));
    assert_eq!(f.send.local_file("n1-0"), Some(photo));
    assert!(f.send.local_file("n1-1").is_some() && f.send.local_file("n1-2").is_none());

    // The picture has only a preview there; the text is there whole.
    let files = vec![
        acknowledged("s0", Some("data:small")),
        acknowledged("s1", Some("data:all")),
    ];
    let result = SendResult {
        attachments: Some(files),
        ..sent(SENT)
    };
    answer.send(Ok(result)).unwrap();
    f.settle();
    let sent = f.last();
    assert_eq!(sent.attachments[0].width, Some(40), "known only here");
    assert!(sent.attachments[0].original && !sent.attachments[1].original);
    assert_eq!(f.send.local_file("n1-0"), None);
    assert_eq!(f.send.local_file("s0"), None, "the history has it");
    let kept = f
        .app
        .archive
        .run(|h| Ok((h.read_sent_media("s0")?, h.read_sent_media("s1")?)));
    assert_eq!(f.wait(kept).unwrap(), (Some(vec![1, 2, 3]), None));
}

#[test]
fn a_file_the_backend_cannot_give_back_is_kept_too() {
    let mut f = Fixture::new();
    answer_with(&f, vec![acknowledged("s0", None)]);
    let files = vec![file("a.ogg", "audio/ogg", b"sound")];
    let sent = f.draft(OutgoingDraft { files, ..text("") });
    assert!(sent.attachments[0].original);
    let kept = f.app.archive.run(|h| h.read_sent_media("s0"));
    assert_eq!(f.wait(kept).unwrap(), Some(b"sound".to_vec()));
}

#[test]
fn a_file_the_backend_says_nothing_about_shows_for_this_session() {
    let mut f = Fixture::new();
    let files = vec![file("a.ogg", "audio/ogg", b"sound")];
    let sent = f.draft(OutgoingDraft {
        files: files.clone(),
        ..text("")
    });
    assert_eq!(sent.attachments[0].id, "n1-0");
    assert!(!sent.attachments[0].original);
    assert_eq!(f.send.local_file("n1-0"), Some(files[0].clone()));
}

#[test]
fn a_file_gone_from_the_disk_meanwhile_does_not_cost_the_message() {
    let mut f = Fixture::new();
    let path = std::env::temp_dir().join(format!("snowdrop-send-{}", std::process::id()));
    std::fs::write(&path, b"picked").unwrap();
    answer_with(&f, vec![acknowledged("s0", None)]);
    let answer = f.backend.send.held();
    let mut picked = file("a.txt", "text/plain", b"");
    picked.data = FileData::Disk(path.clone());
    f.begin(f.send.send(OutgoingDraft {
        files: vec![picked],
        ..text("")
    }));
    std::fs::remove_file(&path).unwrap();
    let files = vec![acknowledged("s0", None)];
    let result = SendResult {
        attachments: Some(files),
        ..sent(SENT)
    };
    answer.send(Ok(result)).unwrap();
    f.settle();
    assert_eq!(f.last().status, MessageStatus::Sent);
    assert!(!f.last().attachments[0].original);
}

#[test]
fn a_message_that_goes_nowhere_leaves_no_file_behind() {
    let mut f = Fixture::new();
    let draft = || OutgoingDraft {
        files: vec![file("a.png", "image/png", b"x")],
        preview: Some(card(Some(file("", "image/png", b"card")))),
        ..text("https://example.org/post")
    };
    // Not stored.
    f.fail_storage(1, 1);
    f.wait(f.send.send(draft())).unwrap_err();
    assert_eq!(f.send.local_file("n1-0"), None);
    // Failed: it still shows. Then discarded.
    f.backend.send.once(Err(down()));
    f.wait(f.send.send(draft())).unwrap();
    assert!(f.send.local_file("n2-0").is_some() && f.send.local_file("n2-preview").is_some());
    f.wait(f.send.discard(&chat(), "n2")).unwrap();
    assert!(f.send.local_file("n2-0").is_none() && f.send.local_file("n2-preview").is_none());
    // Failed, then dropped with its chat.
    f.backend.send.once(Err(down()));
    f.wait(f.send.send(draft())).unwrap();
    f.delete_chat();
    assert_eq!(f.send.local_file("n3-0"), None);
}

fn card(image: Option<OutgoingFile>) -> OutgoingPreview {
    OutgoingPreview {
        url: "https://example.org/post".into(),
        title: "A post".into(),
        description: Some(String::new()),
        image,
    }
}

#[test]
fn a_link_preview_shows_at_once_and_then_as_it_was_sent() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    let image = OutgoingFile {
        size: Some((8, 4)),
        ..file("", "image/png", b"card")
    };
    let draft = OutgoingDraft {
        preview: Some(card(Some(image))),
        ..text("read https://example.org/post")
    };
    f.begin(f.send.send(draft));
    let shown = f.last().previews.unwrap().remove(0);
    assert_eq!(
        (shown.title.as_deref(), shown.description),
        (Some("A post"), None)
    );
    let picture = shown.image.unwrap();
    assert_eq!(
        (picture.id.as_str(), picture.file_name),
        ("n1-preview", None)
    );
    let preview = LinkPreview {
        url: "https://example.org/post".into(),
        title: Some("A post".into()),
        description: None,
        image: Some(acknowledged("card", Some("data:card"))),
    };
    let result = SendResult {
        preview: Some(preview),
        ..sent(SENT)
    };
    answer.send(Ok(result)).unwrap();
    f.settle();
    let picture = f.last().previews.unwrap().remove(0).image.unwrap();
    assert_eq!((picture.id.as_str(), picture.width), ("card", Some(8)));
    assert_eq!(f.send.local_file("n1-preview"), None);
}

// Emoji

fn save_emoji(f: &Fixture) -> String {
    let party = CustomEmoji::image("party", PNG).unwrap();
    f.app
        .stores
        .local
        .update(|l| l.save_custom_emoji(party))
        .unwrap();
    emoji_image_key(PNG)
}

#[test]
fn a_message_keeps_the_emoji_it_was_sent_with() {
    let mut f = Fixture::new();
    let key = save_emoji(&f);
    let sent = f.sent_text("hi :party: and :unknown:");
    let kept = |m: &snowdrop_domain::Message| -> Vec<(String, String)> {
        let all = m.sent_emoji.clone().unwrap().into_iter();
        all.map(|e| (e.name, e.image)).collect()
    };
    let party = [("party".to_owned(), key.clone())];
    assert_eq!(kept(&sent), party);
    assert_eq!(kept(&f.stored(&sent.id).unwrap()), party);
    // None is said too, so that what the collection gets later does not show in it.
    f.backend.send.always(Ok(super::fixture::sent(SENT + 1)));
    let plain = f.sent_text("plain");
    assert!(kept(&plain).is_empty());
    // Gone from the collection, it still shows, and an edit keeps it.
    f.app
        .stores
        .local
        .update(|l| l.remove_custom_emoji("party"));
    assert_eq!(f.wait(owned(&f, &key)).as_deref(), Some(PNG));
    assert!(f.edit(&sent.id, "hello :party:"));
    assert_eq!(kept(&f.shown(&sent.id).unwrap()), party);
    // After a restart it comes from the history.
    let mut f = f.restart();
    assert_eq!(f.wait(owned(&f, &key)).as_deref(), Some(PNG));
    assert_eq!(f.wait(owned(&f, "other")), None);
}

fn owned(f: &Fixture, key: &str) -> impl Future<Output = Option<Rc<str>>> + use<> {
    let (send, key) = (f.send.clone(), key.to_owned());
    async move { send.emoji_image(&key).await.unwrap() }
}

#[test]
fn emoji_images_go_out_only_where_they_can_be_delivered() {
    let mut f = Fixture::new();
    save_emoji(&f);
    f.text("hi :party:");
    assert!(
        !f.asked("send")[0].contains("party\""),
        "not without the feature"
    );
    let features = f.backend.features.get();
    f.backend
        .features
        .set(features.with(Feature::CustomEmojiDelivery));
    f.backend.send.always(Ok(sent(SENT + 1)));
    let sent = f.sent_text("hi :party:");
    assert!(f.asked("send")[0].contains("OutgoingEmoji { name: \"party\""));
    f.edit(&sent.id, "bye :party:");
    assert!(f.asked("edit")[0].contains("OutgoingEmoji { name: \"party\""));
    f.backend.features.set(features);
    f.edit(&sent.id, "again :party:");
    assert!(!f.asked("edit")[0].contains("OutgoingEmoji"));
}

#[test]
fn an_edit_of_an_unsent_message_changes_its_emoji_too() {
    let mut f = Fixture::new();
    let key = save_emoji(&f);
    let features = f.backend.features.get();
    f.backend
        .features
        .set(features.with(Feature::CustomEmojiDelivery));
    f.backend.send.always(Err(down()));
    f.text("plain");
    f.asked("");
    assert!(f.edit(&f.last().id, "hi :party:"));
    let names = |m: snowdrop_domain::Message| -> Vec<String> {
        let all = m.sent_emoji.unwrap().into_iter();
        all.map(|e| e.image).collect()
    };
    assert_eq!(names(f.last()), [key.as_str()]);
    assert_eq!(names(f.stored(&f.last().id).unwrap()), [key]);
    // The new text and its picture are what a restart finds.
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    f.asked("");
    f.wait(f.send.retry("n1")).unwrap();
    let sent = f.asked("send").remove(0);
    assert!(sent.contains("hi :party:"), "{sent}");
    assert!(sent.contains("OutgoingEmoji { name: \"party\""), "{sent}");
}

// Stickers

fn sticker() -> StickerContent {
    StickerContent {
        pack_id: "aa01".into(),
        sticker_id: 2,
        emoji: Some("🙌".into()),
        url: Some("data:image/svg+xml,x".into()),
        backup_attachment: None,
    }
}

#[test]
fn a_sticker_goes_out_with_its_quote_and_nothing_else() {
    let mut f = Fixture::new();
    let quote = Quote {
        author_id: "ana".into(),
        sent_at: NOW - 5,
        text: "earlier".into(),
        ranges: None,
        attachments: None,
        sticker: None,
    };
    let extra = StickerContent {
        backup_attachment: Some(acknowledged("x", None)),
        ..sticker()
    };
    let nonce = f
        .wait(f.send.send_sticker(chat(), extra, Some(quote.clone())))
        .unwrap();
    let sent = f.row(&nonce).unwrap();
    assert_eq!(sent.status, MessageStatus::Sent);
    assert_eq!((sent.sticker, sent.quote), (Some(sticker()), Some(quote)));
    assert!(sent.body.is_empty() && sent.attachments.is_empty());
    assert!(!f.asked("send")[0].contains("backup_attachment: Some"));
}

#[test]
fn a_failed_sticker_is_sent_again_also_after_a_restart() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.wait(f.send.send_sticker(chat(), sticker(), None))
        .unwrap();
    assert_eq!(f.last().status, MessageStatus::Failed);
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    f.wait(f.send.retry("n1")).unwrap();
    assert_eq!(f.history()[0].sticker, Some(sticker()));
    assert_eq!(f.history()[0].status, MessageStatus::Sent);
}

// How a send ends

#[test]
fn a_failed_message_is_sent_again_or_discarded() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.text("flaky");
    let failed = f.last();
    assert_eq!(
        (failed.status, failed.send_unconfirmed),
        (MessageStatus::Failed, false)
    );
    assert!(!f.stored(&failed.id).unwrap().send_started);
    assert_eq!(f.outbox().len(), 1);
    assert!(has_failed(&mut f, "n1"));
    f.wait(f.send.retry("n1")).unwrap();
    assert_eq!(f.last().status, MessageStatus::Sent);
    assert!(!has_failed(&mut f, "n1"));

    f.backend.send.once(Err(down()));
    f.text("doomed");
    f.wait(f.send.discard(&chat(), "n2")).unwrap();
    assert_eq!(f.list().len(), 1);
    assert_eq!(f.preview().as_deref(), Some("flaky"));
    assert_eq!(f.stored(&MessageId::pending("n2")), None);
    assert!(f.outbox().is_empty() && f.is_idle());
}

fn has_failed(f: &mut Fixture, nonce: &str) -> bool {
    let (send, nonce) = (f.send.clone(), nonce.to_owned());
    f.wait(async move { send.has_failed(&nonce).await })
        .unwrap()
}

#[test]
fn closing_the_app_stops_waiting_for_a_send_and_says_that_it_may_have_gone_out() {
    let mut f = Fixture::new();
    let _never = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "slow")));
    f.app.closing.close();
    f.wait({
        let send = f.send.clone();
        async move { send.settled().await }
    });
    let row = f.last();
    assert!(row.status == MessageStatus::Failed && row.send_unconfirmed);
    assert!(f.stored(&row.id).unwrap().send_unconfirmed);
}

#[test]
fn a_send_that_may_have_gone_out_says_so_until_it_is_sent_again() {
    let mut f = Fixture::new();
    let garbled = Error::new(ErrorKind::InvalidResponse, "").outcome(Outcome::MaybeSent);
    for error in [silent(), garbled] {
        f.backend.send.once(Err(error));
        let nonce = f.text("slow");
        let row = f.row(&nonce).unwrap();
        assert!(row.status == MessageStatus::Failed && row.send_unconfirmed);
        assert!(f.stored(&row.id).unwrap().send_unconfirmed);
        assert!(!has_failed(&mut f, &nonce), "it can be in the chat already");
    }
    // Stopped before anything was asked.
    let aborted = Error::new(ErrorKind::Aborted, "").outcome(Outcome::Unknown);
    f.backend.send.once(Err(aborted));
    let nonce = f.text("plain");
    assert!(!f.row(&nonce).unwrap().send_unconfirmed);
    let answer = f.backend.send.held();
    f.begin(f.send.retry("n1"));
    let again = f.row("n1").unwrap();
    assert!(again.status == MessageStatus::Pending && !again.send_unconfirmed);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    let sent = f.row("n1").unwrap();
    assert!(sent.status == MessageStatus::Sent && !sent.send_unconfirmed);
}

#[test]
fn a_changed_safety_number_names_who_and_is_told_with_when_the_user_asked() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(text("hi")));
    f.advance(500);
    answer.send(Err(untrusted())).unwrap();
    f.settle();
    assert_eq!(f.last().blocked_by_identity, Some(vec!["ana".into()]));
    f.advance(500);
    f.backend.send.once(Err(untrusted()));
    f.wait(f.send.retry("n1")).unwrap();
    let told = f.blocked.take();
    let started: Vec<_> = told.iter().map(|b| b.started_at - NOW).collect();
    assert_eq!(started, [0, 1000]);
    assert_eq!(
        (told[0].chat.clone(), told[0].nonce.as_str()),
        (chat(), "n1")
    );
    assert_eq!(told[0].contacts, ["ana".into()]);
    let answer = f.backend.send.held();
    f.begin(f.send.retry("n1"));
    assert_eq!(f.last().blocked_by_identity, None);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert_eq!(f.last().blocked_by_identity, None);
}

#[test]
fn the_time_a_send_was_asked_for_does_not_wait_for_it_to_be_stored() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(untrusted()));
    let (stored, held) = oneshot::channel();
    // Its place in the chat, then the row.
    f.app.archive.script([Step::Pass, Step::Hold(held)]);
    f.begin(f.send.send(text("hi")));
    let activity = |f: &Fixture| {
        let conversations = f.app.stores.conversations.get();
        conversations.get(&chat()).unwrap().last_activity_at
    };
    assert_eq!(activity(&f), NOW, "the chat moves up at once");
    f.advance(500);
    stored.send(()).unwrap();
    f.settle();
    assert_eq!(f.blocked.take()[0].started_at, NOW);
}

#[test]
fn a_message_forgotten_while_it_is_stored_leaves_nothing() {
    let mut f = Fixture::new();
    let (stored, held) = oneshot::channel();
    f.app.archive.script([Step::Pass, Step::Hold(held)]);
    f.begin(f.send.send(text("hi")));
    f.send.forget_chat(&chat());
    stored.send(()).unwrap();
    f.settle();
    assert!(f.outbox().is_empty() && f.history().is_empty() && f.list().is_empty());
    assert!(f.asked("send").is_empty());
}

#[test]
fn a_group_message_that_missed_someone_is_sent_and_says_who() {
    let mut f = Fixture::new();
    f.backend.send.always(Ok(SendResult {
        failures: vec![RecipientFailure {
            recipient: "bo".into(),
            reason: FailureReason::Unregistered,
        }],
        ..sent(SENT)
    }));
    let sent = f.sent_text("hi");
    assert_eq!(sent.status, MessageStatus::Sent);
    assert_eq!(sent.failed_recipients, Some(vec!["bo".into()]));
}

#[test]
fn a_message_disappears_by_the_timer_there_was_when_it_went_out() {
    let mut f = Fixture::new();
    f.change_chat(|c| c.expire_timer_sec = 60);
    let answer = f.backend.send.held();
    f.begin(f.send.send(text("soon gone")));
    f.change_chat(|c| c.expire_timer_sec = 0);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert_eq!(f.last().expires_at, Some(SENT + 60_000));
    f.advance(61_000);
    assert!(f.list().is_empty() && f.history().is_empty());
}

// What comes before the answer

fn receipt(from: &str, sent_at: Millis, kind: ReceiptKind) -> Event {
    Event::Receipt {
        from: from.into(),
        sent_ats: vec![sent_at],
        kind,
    }
}

#[test]
fn receipts_that_come_before_the_answer_count() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(text("hi")));
    f.emit(&receipt("ana", SENT, ReceiptKind::Read));
    f.emit(&receipt("bo", SENT, ReceiptKind::Delivered));
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    for m in [f.last(), f.history().remove(0)] {
        assert_eq!(m.status, MessageStatus::Read, "as far as anyone");
        let receipts = m.receipts.unwrap();
        assert_eq!(receipts[&"ana".into()].status, ReceiptStatus::Read);
        assert_eq!(receipts[&"bo".into()].status, ReceiptStatus::Delivered);
    }
}

#[test]
fn a_reaction_and_a_receipt_that_come_while_it_is_recorded_count() {
    let mut f = Fixture::new();
    // Reserve, stage, begin; then the commit is held.
    let (release, held) = futures_channel::oneshot::channel();
    let script = [Step::Pass, Step::Pass, Step::Pass, Step::Hold(held)];
    f.app.archive.script(script);
    f.begin(f.send.send(text("hi")));
    let sent_id = MessageRef {
        author: "me".into(),
        sent_at: SENT,
    };
    let now = f.app.runtime.now();
    let park = |op: snowdrop_core::services::held_ops::Op| {
        f.early.ops.borrow_mut().hold(sent_id.id(), op, now);
    };
    park(std::sync::Arc::new(|m| {
        m.reactions.push(reaction("ana", "👍", NOW));
    }));
    let from = "ana".into();
    f.early
        .receipts
        .borrow_mut()
        .hold(SENT, &from, ReceiptStatus::Delivered, now);
    release.send(()).unwrap();
    f.settle();
    for m in [f.last(), f.history().remove(0)] {
        assert_eq!(m.status, MessageStatus::Delivered);
        assert_eq!(m.reactions.len(), 1);
    }
}

#[test]
fn the_copy_from_the_phone_that_beats_the_answer_is_the_same_message() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(text("hi")));
    let mut echo = message_from("me", SENT, "hi");
    echo.status = MessageStatus::Delivered;
    f.deliver(echo);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    let all = f.list();
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].status, all[0].nonce.as_deref()),
        (MessageStatus::Delivered, Some("n1"))
    );
    assert_eq!(f.preview().as_deref(), Some("hi"));
}

#[test]
fn a_reply_that_comes_meanwhile_stays_the_preview() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(text("when?")));
    assert_eq!(f.preview().as_deref(), Some("when?"));
    f.deliver(message_from("ana", SENT + 1, "at six"));
    assert_eq!(f.preview().as_deref(), Some("at six"));
    // The phone's copy of ours, seen as the newest for a moment, gives way again.
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert_eq!(f.preview().as_deref(), Some("at six"));
}

#[test]
fn sending_reads_what_came_before_and_the_new_line_follows() {
    let mut f = Fixture::new();
    f.app.stores.ui.update(|u| u.set_window_focused(false));
    f.deliver(message_from("ana", NOW - 1, "hello?"));
    let unread = |f: &Fixture| f.app.stores.conversations.get().unread(&chat()).count;
    assert_eq!(unread(&f), 1);
    f.text("hi");
    assert_eq!(unread(&f), 0);
    assert_eq!(f.asked("read").len(), 1);
    let cursor = |f: &Fixture| f.app.stores.conversations.get().read_cursor(&chat());
    let marker = |f: &Fixture| f.app.stores.ui.get().unread_marker(&chat());
    assert_eq!(cursor(&f), f.last().seq);
    // With nothing unread and the line where the user is, it stays with them.
    let at = cursor(&f);
    f.app.stores.ui.update(|u| u.set_unread_marker(&chat(), at));
    f.backend.send.always(Ok(sent(SENT + 1)));
    f.text("still here");
    assert!(cursor(&f) > at);
    assert_eq!(marker(&f), cursor(&f));
    // Above messages that were unread it stays where it is.
    let at = cursor(&f);
    f.deliver(message_from("ana", NOW + 2, "one more"));
    f.backend.send.always(Ok(sent(SENT + 2)));
    f.text("seen");
    assert_eq!(marker(&f), at);
    // So does one further up, with everything read.
    f.backend.send.always(Ok(sent(SENT + 3)));
    f.text("and on");
    assert_eq!(marker(&f), at);
}

#[test]
fn a_disappearing_message_goes_when_its_time_is_up() {
    let mut f = Fixture::new();
    f.change_chat(|c| c.expire_timer_sec = 5);
    f.advance(1_000); // past the look at what is due that starting takes
    f.text("not for long");
    f.advance(4_000);
    assert_eq!(f.list().len(), 1);
    f.advance(1_100);
    assert!(f.list().is_empty());
    assert!(f.history().is_empty());
}
