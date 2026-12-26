//! Storage that fails, and what a restart finds.

use snowdrop_core::archive::Step;
use snowdrop_core::backend::SendResult;
use snowdrop_core::error::ErrorKind;
use snowdrop_core::services::send::{ATTACHMENTS_LOST, OutgoingDraft};
use snowdrop_core::services::sent_markers::SentMarker;
use snowdrop_domain::message::{Attachment, MessageStatus};
use snowdrop_domain::{Message, MessageId};
use snowdrop_history::{History, OutboxEntry};

use crate::fixture::*;

fn is_failed(message: &Message) -> bool {
    message.status == MessageStatus::Failed
}

#[test]
fn a_message_that_cannot_be_stored_is_not_sent_and_leaves_no_row() {
    let mut f = Fixture::new();
    f.sent_text("before");
    f.asked("");
    f.fail_storage(1, 1);
    assert_eq!(f.try_text("hi").unwrap_err().kind, ErrorKind::Io);
    assert_eq!(f.list().len(), 1);
    assert_eq!(f.preview().as_deref(), Some("before"));
    assert!(f.asked("send").is_empty() && f.is_idle());
}

#[test]
fn the_failed_state_shows_even_if_it_cannot_be_stored() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(untrusted()));
    f.fail_storage(2, 9);
    f.text("hi");
    f.storage_works();
    assert!(is_failed(&f.last()));
    assert_eq!(f.last().blocked_by_identity, Some(vec!["ana".into()]));
    assert_eq!(f.blocked.borrow().len(), 1);
}

#[test]
fn a_retry_goes_out_even_if_that_cannot_be_stored() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.text("hi");
    f.fail_storage(0, 1);
    f.backend.send.once(Err(down()));
    f.wait(f.send.retry("n1")).unwrap();
    assert!(is_failed(&f.last()));
    f.fail_storage(0, 1);
    f.wait(f.send.retry("n1")).unwrap();
    assert_eq!(f.last().status, MessageStatus::Sent);
}

#[test]
fn two_retries_at_once_send_once() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.text("hi");
    f.asked("");
    drop(f.send.retry("n1"));
    f.wait(f.send.retry("n1")).unwrap();
    assert_eq!(f.asked("send").len(), 1);
}

// Sent, but not recorded

/// Everything that a sent message is recorded with fails from the commit on.
fn send_unrecorded(f: &mut Fixture, text: &str, failures: usize) {
    f.fail_storage(3, failures);
    f.text(text);
    f.storage_works();
}

#[test]
fn recording_is_tried_three_times() {
    let mut f = Fixture::new();
    send_unrecorded(&mut f, "goes through", 2);
    assert_eq!(f.last().status, MessageStatus::Sent);
    assert!(f.outbox().is_empty());
    assert_eq!(f.markers.get("n1"), None);
}

#[test]
fn a_sent_message_that_cannot_be_recorded_is_never_sent_again() {
    let mut f = Fixture::new();
    f.change_chat(|c| c.expire_timer_sec = 3600);
    send_unrecorded(&mut f, "went out", 3);
    let shown = f.last();
    let real = MessageId::new(&"me".into(), SENT);
    assert_eq!(
        (shown.id.clone(), shown.status),
        (real.clone(), MessageStatus::Sent)
    );
    let gone_at = Some(SENT + 3_600_000);
    assert_eq!(shown.expires_at, gone_at);
    let marker = SentMarker {
        sent_at: SENT,
        expires_at: gone_at,
    };
    assert_eq!(f.markers.get("n1"), Some(marker));
    // The row says it, too, for when the marker is lost.
    let row = f.stored(&MessageId::pending("n1")).unwrap();
    assert_eq!((row.status, row.sent_at), (MessageStatus::Sent, SENT));
    // The phone's copy lands on it.
    f.deliver(message_from("me", SENT, "went out"));
    assert_eq!(f.list().len(), 1);
    f.asked("");
    f.wait(f.send.retry("n1")).unwrap();

    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    assert!(f.asked("send").is_empty());
    assert!(f.outbox().is_empty());
    let stored = f.history();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        (stored[0].id.clone(), stored[0].expires_at),
        (real, gone_at)
    );
    assert_eq!(f.markers.get("n1"), None);
    assert!(f.is_idle());
}

#[test]
fn the_marker_alone_is_enough_to_finish_the_job() {
    let mut f = Fixture::new();
    f.change_chat(|c| c.expire_timer_sec = 3600);
    send_unrecorded(&mut f, "lost row", 9);
    let row = f.stored(&MessageId::pending("n1")).unwrap();
    assert!(row.status == MessageStatus::Pending && row.send_started);
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    let stored = f.history().remove(0);
    assert_eq!((stored.status, stored.sent_at), (MessageStatus::Sent, SENT));
    assert_eq!(stored.expires_at, Some(SENT + 3_600_000));
    assert!(!stored.send_started);
    assert!(f.asked("send").is_empty() && f.outbox().is_empty());
}

#[test]
fn a_job_that_cannot_be_finished_is_left_for_the_next_start() {
    let mut f = Fixture::new();
    send_unrecorded(&mut f, "later", 3);
    let mut f = f.restart();
    f.fail_storage(2, 1);
    f.wait(f.send.restore_outbox()).unwrap();
    assert_eq!(f.outbox().len(), 1);
    assert!(f.markers.get("n1").is_some());
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    assert!(f.outbox().is_empty());
}

#[test]
fn what_was_done_to_an_unrecorded_message_still_goes_out() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "tpyo")));
    let pending = f.last();
    assert!(f.edit(&pending.id, "typo"));
    f.fail_storage(0, 3);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert_eq!(f.last().body, "typo");
    assert_eq!(f.asked("edit").len(), 1);
}

#[test]
fn the_picture_of_an_unrecorded_message_is_not_looked_for_in_the_history() {
    let mut f = Fixture::new();
    let photo = file("a.png", "image/png", b"png");
    let answered = Attachment {
        id: "sent1".into(),
        content_type: "image/png".into(),
        ..Attachment::default()
    };
    f.backend.send.once(Ok(SendResult {
        attachments: Some(vec![answered]),
        ..sent(SENT)
    }));
    f.fail_storage(3, 3);
    let draft = OutgoingDraft {
        files: vec![photo.clone()],
        ..OutgoingDraft::text(chat(), "")
    };
    f.wait(f.send.send(draft)).unwrap();
    f.storage_works();
    assert!(!f.last().attachments[0].original);
    assert_eq!(f.send.local_file("sent1"), Some(photo));
}

#[test]
fn restoring_leaves_a_send_on_its_way_alone() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "hi")));
    f.wait(f.send.restore_outbox()).unwrap();
    assert_eq!(f.last().status, MessageStatus::Pending);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    assert_eq!(f.last().status, MessageStatus::Sent);
}

#[test]
fn an_account_that_goes_away_meanwhile_does_not_make_it_unsent() {
    let mut f = Fixture::new();
    let answer = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "bye")));
    assert!(f.edit(&f.last().id, "bye!"));
    f.app.stores.session.update(|s| s.me = None);
    answer.send(Ok(sent(SENT))).unwrap();
    f.settle();
    let row = f.last();
    assert_eq!((row.status, row.sent_at), (MessageStatus::Sent, SENT));
    assert_eq!(row.body, "bye", "the edit never went out");
    assert!(f.markers.get("n1").is_some() && f.is_idle());
}

#[test]
fn what_follows_the_recording_may_fail() {
    let mut f = Fixture::new();
    f.fail_storage(4, 9);
    f.text("fine");
    f.storage_works();
    assert_eq!(f.last().status, MessageStatus::Sent);
    assert!(f.outbox().is_empty());
}

// After a restart

#[test]
fn an_unsent_message_comes_back_as_failed_with_its_files() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    let files = vec![file("notes.txt", "text/plain", b"hello")];
    let draft = OutgoingDraft {
        files: files.clone(),
        ..OutgoingDraft::text(chat(), "written before")
    };
    f.wait(f.send.send(draft)).unwrap();
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    let row = f.stored(&MessageId::pending("n1")).unwrap();
    assert!(is_failed(&row) && !row.send_unconfirmed);
    assert_eq!(f.send.local_file("n1-0"), Some(files[0].clone()));
    f.asked("");
    f.wait(f.send.retry("n1")).unwrap();
    assert!(f.asked("send")[0].contains("notes.txt"));
    assert_eq!(f.history()[0].status, MessageStatus::Sent);
    // A second time changes nothing.
    f.wait(f.send.restore_outbox()).unwrap();
    assert!(f.is_idle());
}

#[test]
fn a_send_cut_off_by_a_crash_may_have_gone_out() {
    let mut f = Fixture::new();
    let _never = f.backend.send.held();
    f.begin(f.send.send(OutgoingDraft::text(chat(), "hi")));
    let id = f.last().id;
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    let row = f.stored(&id).unwrap();
    assert!(is_failed(&row) && row.send_unconfirmed && !row.send_started);
}

/// What a send leaves in the outbox, with its pending row gone.
fn orphan(f: &mut Fixture) {
    f.backend.send.once(Err(down()));
    f.text("**orphan**");
    let id = f.last().id;
    f.wait(f.app.archive.run(move |h| h.delete(&id))).unwrap();
}

#[test]
fn an_entry_without_its_row_gets_one() {
    let mut f = Fixture::new();
    orphan(&mut f);
    let mut f = f.restart();
    f.advance(1000);
    f.wait(f.send.restore_outbox()).unwrap();
    let row = f.last();
    assert!(is_failed(&row) && row.seq.is_some());
    assert_eq!(
        (row.body.as_str(), row.ranges.len(), row.sent_at),
        ("orphan", 1, NOW)
    );
    f.wait(f.send.retry("n1")).unwrap();
    assert_eq!(f.last().status, MessageStatus::Sent);
}

#[test]
fn an_acknowledged_entry_without_its_row_is_recorded_not_sent() {
    let mut f = Fixture::new();
    orphan(&mut f);
    let marker = SentMarker {
        sent_at: SENT,
        expires_at: None,
    };
    f.markers.set("n1", marker);
    f.asked("");
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    assert_eq!(f.history()[0].id, MessageId::new(&"me".into(), SENT));
    assert!(f.outbox().is_empty() && f.asked("send").is_empty() && f.is_idle());
}

#[test]
fn one_entry_that_cannot_be_restored_does_not_stop_the_others() {
    let mut f = Fixture::new();
    f.backend.send.always(Err(down()));
    f.text("one");
    f.text("two");
    let mut f = f.restart();
    f.app.archive.script([Step::Pass, Step::Fail]);
    f.wait(f.send.restore_outbox()).unwrap();
    assert!(is_failed(&f.stored(&MessageId::pending("n2")).unwrap()));
    f.backend.send.always(Ok(sent(SENT)));
    f.wait(f.send.retry("n2")).unwrap();
    assert!(f.history().iter().any(|m| m.status == MessageStatus::Sent));
}

#[test]
fn an_entry_that_cannot_be_read_says_what_was_lost() {
    let mut f = Fixture::new();
    f.backend.send.once(Err(down()));
    f.text("photo attached");
    let broken = OutboxEntry {
        nonce: "n1".into(),
        chat: chat(),
        created_at: NOW,
        payload: b"?".to_vec(),
    };
    f.wait(
        f.app
            .archive
            .run(move |h: &mut History| h.put_outbox(&broken)),
    )
    .unwrap();
    let mut f = f.restart();
    f.wait(f.send.restore_outbox()).unwrap();
    let row = f.stored(&MessageId::pending("n1")).unwrap();
    assert_eq!(row.failure_reason.as_deref(), Some(ATTACHMENTS_LOST));
    f.wait(f.send.discard(&chat(), "n1")).unwrap();
    assert!(f.outbox().is_empty() && f.history().is_empty());
}
