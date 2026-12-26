//! What signal-cli keeps of the files of messages that left for good.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::rc::Rc;

use snowdrop_core::backend::Feature;
use snowdrop_core::services::App;
use snowdrop_core::services::attachment_cleanup::AttachmentCleanup;
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::message::Attachment;
use snowdrop_domain::{ConversationId, Message};

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    cleanup: AttachmentCleanup,
}

fn holding(sent_at: i64, files: &[&str], unshown: &[&str]) -> Message {
    Message {
        attachments: files
            .iter()
            .map(|id| Attachment {
                id: (*id).into(),
                content_type: "image/jpeg".into(),
                ..Attachment::default()
            })
            .collect(),
        unshown_attachment_ids: (!unshown.is_empty())
            .then(|| unshown.iter().map(|&id| id.to_owned()).collect()),
        ..Message::new(ConversationId::group("g1"), "ana".into(), sent_at)
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with([Feature::AttachmentDelete])
    }

    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let time = TestRuntime::starting_at(1_000_000);
        let backend = FakeBackend::new(contact("me"), features);
        let app = app(&time, &backend);
        let cleanup = AttachmentCleanup::new(Rc::clone(&app));
        Self {
            time,
            backend,
            app,
            cleanup,
        }
    }

    fn store(&mut self, message: Message) {
        let work = self
            .app
            .archive
            .run(move |h| h.upsert(message, |_, new| new));
        self.time.block_on(work).unwrap();
    }

    /// Releases, and answers the ids of each call made.
    fn release(&mut self, messages: &[Message]) -> Vec<String> {
        self.cleanup.release(messages);
        self.calls()
    }

    fn retry(&mut self) -> Vec<String> {
        self.cleanup.retry();
        self.calls()
    }

    fn calls(&mut self) -> Vec<String> {
        let idle = self.cleanup.idle();
        self.time.block_on(idle);
        let calls = self.backend.take_asked();
        calls
            .iter()
            .map(|c| c.strip_prefix("delete attachments ").unwrap().to_owned())
            .collect()
    }

    fn fail(&self, times: usize, kind: ErrorKind) {
        for _ in 0..times {
            self.backend
                .delete_attachments
                .once(Err(Error::new(kind, "")));
        }
    }
}

#[test]
fn every_file_of_a_message_goes_shown_or_not() {
    let mut f = Fixture::new();
    let gone = holding(1, &["a.jpg", "b.jpg"], &["thumb.jpg", "avatar.jpg"]);
    assert_eq!(f.release(&[gone]), ["a.jpg,b.jpg,thumb.jpg,avatar.jpg"]);
}

#[test]
fn what_another_stored_message_still_names_is_left() {
    let mut f = Fixture::new();
    f.store(holding(2, &["shared.jpg"], &["thumb.jpg"]));
    f.store(holding(3, &["x.jpg"], &[]));
    let gone = holding(1, &["shared.jpg", "own.jpg", "thumb.jpg"], &["x.jpg"]);
    assert_eq!(f.release(&[gone]), ["own.jpg"]);
}

#[test]
fn without_the_feature_or_a_file_nothing_is_done() {
    let mut f = Fixture::with([]);
    assert!(f.release(&[holding(1, &["a.jpg"], &[])]).is_empty());
    assert!(f.retry().is_empty());
    let mut f = Fixture::new();
    assert!(f.release(&[holding(1, &[], &[])]).is_empty());
}

#[test]
fn a_burst_of_releases_is_one_run() {
    let mut f = Fixture::new();
    for (at, id) in [(1, "a.jpg"), (2, "b.jpg"), (3, "c.jpg")] {
        f.cleanup.release(&[holding(at, &[id], &[])]);
    }
    assert_eq!(f.calls(), ["a.jpg,b.jpg,c.jpg"]);
}

#[test]
fn an_id_the_shell_would_refuse_is_never_sent() {
    let mut f = Fixture::new();
    let long = "z".repeat(600);
    let bad = [
        "ok.jpg",
        "a/b.jpg",
        "x..y.jpg",
        "ctl\u{1}.jpg",
        "k.ex t",
        &long,
    ];
    assert_eq!(f.release(&[holding(1, &bad, &[])]), ["ok.jpg,k.ex t"]);
}

fn numbered(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("f{n}.jpg")).collect()
}

fn many(count: usize) -> Message {
    let ids = numbered(count);
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    holding(1, &ids, &[])
}

#[test]
fn a_failed_batch_does_not_stop_the_next_and_is_tried_again() {
    let mut f = Fixture::new();
    f.fail(1, ErrorKind::Internal);
    let ids = numbered(450);
    let batches = [
        ids[..200].join(","),
        ids[200..400].join(","),
        ids[400..].join(","),
    ];
    assert_eq!(f.release(&[many(450)]), batches);
    assert_eq!(
        f.release(&[holding(2, &["next.jpg"], &[])]),
        [batches[0].clone(), "next.jpg".into()]
    );
}

#[test]
fn a_connect_tries_the_failed_ids_again_and_nothing_when_none_failed() {
    let mut f = Fixture::new();
    assert!(f.retry().is_empty());
    f.fail(1, ErrorKind::Internal);
    assert_eq!(f.release(&[holding(1, &["a.jpg"], &[])]), ["a.jpg"]);
    assert_eq!(f.retry(), ["a.jpg"]);
    assert!(f.retry().is_empty());
}

#[test]
fn an_id_is_given_up_after_three_answered_failures() {
    let mut f = Fixture::new();
    f.fail(3, ErrorKind::Internal);
    f.release(&[holding(1, &["a.jpg"], &[])]);
    assert_eq!(f.retry(), ["a.jpg"]);
    assert_eq!(f.retry(), ["a.jpg"]);
    assert!(f.retry().is_empty());
}

#[test]
fn no_try_is_spent_while_signal_cli_cannot_be_reached() {
    let mut f = Fixture::new();
    f.fail(5, ErrorKind::Unreachable);
    for (at, id) in [(1, "first.jpg"), (2, "second.jpg"), (3, "third.jpg")] {
        f.release(&[holding(at, &[id], &[])]);
    }
    f.retry();
    f.retry();
    assert_eq!(f.retry(), ["first.jpg,second.jpg,third.jpg"]);
}

#[test]
fn only_so_many_failed_ids_are_kept() {
    let mut f = Fixture::new();
    f.fail(11, ErrorKind::Internal);
    f.release(&[many(2_100)]);
    let retried: usize = f.retry().iter().map(|c| c.split(',').count()).sum();
    assert_eq!(retried, 2_000);
}
