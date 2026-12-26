//! Safety numbers: read, verified, and marked on another device.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::backend::{Feature, IdentityTrust, SafetyNumber};
use snowdrop_core::services::App;
use snowdrop_core::services::identities::{IdentityService, Loaded, Verification};
use snowdrop_core::stores::identities::KnownTrust;
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::{ContactId, ConversationId, Message};

const NOW: i64 = 1_790_000_000_000;

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    service: IdentityService,
}

fn ana() -> ContactId {
    "ana".into()
}

fn chat() -> ConversationId {
    ConversationId::direct(&ana())
}

fn number(digits: &str, trust: IdentityTrust) -> SafetyNumber {
    SafetyNumber {
        digits: digits.into(),
        qr: None,
        trust,
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with([Feature::SafetyNumbers])
    }

    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let backend = FakeBackend::new(contact("me"), features);
        let app = app(&time, &backend);
        app.stores.session.update(|s| s.me = Some(contact("me")));
        app.stores.contacts.update(|c| {
            c.upsert(Contact {
                name: "Ana \u{202e}Bel".into(),
                ..contact("ana")
            });
        });
        app.stores
            .conversations
            .update(|c| c.upsert(common::direct("ana")));
        let service = IdentityService::new(Rc::clone(&app));
        Self {
            time,
            backend,
            app,
            service,
        }
    }

    fn scripted(&self, digits: &str, trust: IdentityTrust) {
        self.backend
            .safety_number
            .once(Ok(Some(number(digits, trust))));
    }

    fn holds(&self, trust: IdentityTrust) {
        self.app
            .stores
            .identities
            .update(|i| i.set_trust(&ana(), KnownTrust::Key(trust)));
    }

    fn trust(&self) -> Option<KnownTrust> {
        self.app.stores.identities.get().trust(&ana())
    }

    fn lines(&mut self) -> Vec<Message> {
        self.time.settle();
        let work = self
            .app
            .archive
            .run(|h| h.page(&chat(), snowdrop_history::From::Newest, 100));
        self.time.block_on(work).unwrap()
    }

    fn texts(&mut self) -> Vec<String> {
        let all = self.lines();
        all.into_iter().filter_map(|m| m.system_text).collect()
    }

    fn verify(&mut self, digits: &str) -> Verification {
        let work = self.service.verify(ana(), digits.into());
        self.time.block_on(work)
    }

    fn synced(&mut self, verified: bool, at: i64) {
        let service = self.service.clone();
        self.time
            .block_on(async move { service.apply_synced(ana(), verified, at).await });
        self.time.settle();
    }
}

const VERIFIED: &str = "You marked your Safety Number with Ana Bel as verified";
const ELSEWHERE: &str =
    "You marked your Safety Number with Ana Bel as verified from another device";

#[test]
fn loading_reads_the_number_and_keeps_its_trust() {
    let mut f = Fixture::new();
    f.scripted("123", IdentityTrust::Untrusted);
    let work = f.service.load(ana());
    let loaded = f.time.block_on(work);
    assert_eq!(
        loaded,
        Loaded::Ready(number("123", IdentityTrust::Untrusted))
    );
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Untrusted)));
    let work = f.service.load(ana());
    assert_eq!(f.time.block_on(work), Loaded::None);
    assert_eq!(f.trust(), Some(KnownTrust::NoKey));
    f.backend
        .safety_number
        .once(Err(Error::new(ErrorKind::Io, "")));
    let work = f.service.load(ana());
    assert_eq!(f.time.block_on(work), Loaded::Failed);
}

#[test]
fn without_safety_numbers_there_is_nothing_to_load() {
    let mut f = Fixture::with([]);
    assert!(!f.service.available());
    let work = f.service.load(ana());
    assert_eq!(f.time.block_on(work), Loaded::Failed);
    let work = f.service.refresh_trust(ana());
    f.time.block_on(work);
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn a_number_read_before_the_trust_changed_does_not_undo_the_change() {
    let mut f = Fixture::new();
    let slow = f.backend.safety_number.held();
    let work = f.service.refresh_trust(ana());
    f.time.runtime.spawn(work).detach();
    f.time.settle();
    f.service.note_untrusted(&[ana()]);
    slow.send(Ok(Some(number("123", IdentityTrust::Verified))))
        .unwrap();
    f.time.settle();
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Untrusted)));
}

#[test]
fn verifying_marks_the_number_and_writes_the_line_in_the_chat() {
    let mut f = Fixture::new();
    assert_eq!(f.verify("123"), Verification::Done);
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Verified)));
    let lines = f.lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].system_text.as_deref(), Some(VERIFIED));
    assert_eq!(lines[0].sent_at, NOW);
    assert!(lines[0].id.as_str().ends_with(":identity-verified"));
    assert_eq!(f.backend.take_asked(), ["verify ana 123"]);
}

#[test]
fn a_verify_that_fails_says_whether_the_number_changed() {
    let cases = [
        (Some("999"), Verification::Changed),
        (Some("123"), Verification::Failed),
        (None, Verification::Failed),
    ];
    for (now_reads, expected) in cases {
        let mut f = Fixture::new();
        f.backend
            .verify_identity
            .once(Err(Error::new(ErrorKind::User, "")));
        if let Some(digits) = now_reads {
            f.scripted(digits, IdentityTrust::Default);
        }
        assert_eq!(f.verify("123"), expected);
        assert!(f.texts().is_empty());
        assert_eq!(f.trust(), None);
    }
}

#[test]
fn clearing_a_verification_goes_back_to_the_default_and_says_so() {
    let mut f = Fixture::new();
    let work = f.service.clear_verification(ana());
    assert!(f.time.block_on(work));
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Default)));
    assert_eq!(
        f.texts(),
        ["You marked your Safety Number with Ana Bel as not verified"]
    );
    f.backend
        .approve_identity
        .once(Err(Error::new(ErrorKind::Io, "")));
    let work = f.service.clear_verification(ana());
    assert!(!f.time.block_on(work));
}

#[test]
fn a_mark_from_another_device_applies_once_and_an_older_one_not_at_all() {
    let mut f = Fixture::new();
    f.holds(IdentityTrust::Default);
    f.scripted("1", IdentityTrust::Verified);
    f.synced(true, NOW - 10);
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Verified)));
    assert_eq!(f.texts(), [ELSEWHERE]);
    assert_eq!(f.lines()[0].sent_at, NOW - 10);
    f.backend.take_asked();
    f.synced(false, NOW - 20);
    f.synced(false, NOW - 10);
    assert!(f.backend.take_asked().is_empty());
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Verified)));
}

#[test]
fn a_mark_that_changes_nothing_writes_no_line() {
    for (held, verified) in [
        (IdentityTrust::Verified, true),
        (IdentityTrust::Untrusted, true),
        (IdentityTrust::Default, false),
        (IdentityTrust::Untrusted, false),
    ] {
        let mut f = Fixture::new();
        f.holds(held);
        f.scripted("1", held);
        f.synced(verified, NOW);
        assert!(f.texts().is_empty(), "{held:?} {verified}");
        assert_eq!(f.trust(), Some(KnownTrust::Key(held)));
        assert_eq!(f.backend.take_asked(), ["safety number ana"]);
    }
}

#[test]
fn the_badge_then_shows_the_backends_trust_and_not_the_syncs_claim() {
    let mut f = Fixture::new();
    f.holds(IdentityTrust::Default);
    f.scripted("1", IdentityTrust::Default);
    f.synced(true, NOW);
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Default)));
    assert_eq!(f.texts(), [ELSEWHERE]);
}

#[test]
fn when_it_was_marked_here_is_remembered_for_an_older_mark_to_lose_to() {
    let mut f = Fixture::new();
    f.verify("123");
    f.synced(false, NOW - 1);
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Verified)));
    f.time.advance(Duration::from_secs(1));
    f.scripted("123", IdentityTrust::Default);
    f.synced(false, NOW + 1);
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Default)));
}

#[test]
fn approving_all_keeps_a_trusted_current_key_and_approves_the_rest() {
    let mut f = Fixture::new();
    let ids: [ContactId; 3] = ["ana".into(), "bo".into(), "cy".into()];
    f.scripted("1", IdentityTrust::Verified);
    f.scripted("2", IdentityTrust::Untrusted);
    f.backend.safety_number.once(Ok(None));
    f.backend.approve_identity.once(Ok(()));
    f.backend
        .approve_identity
        .once(Err(Error::new(ErrorKind::Io, "")));
    let work = f.service.approve_all(ids.to_vec());
    assert!(!f.time.block_on(work));
    assert_eq!(
        f.backend.take_asked(),
        [
            "safety number ana",
            "safety number bo",
            "approve bo",
            "safety number cy",
            "approve cy"
        ]
    );
    assert_eq!(f.trust(), Some(KnownTrust::Key(IdentityTrust::Verified)));
}

#[test]
fn no_line_is_written_without_a_direct_chat_with_the_person() {
    let mut f = Fixture::new();
    f.app
        .stores
        .conversations
        .update(|c| c.remove_many(&[chat()]));
    assert_eq!(f.verify("123"), Verification::Done);
    assert!(f.lines().is_empty());
}
