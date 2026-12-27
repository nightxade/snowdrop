//! Safety numbers: comparing one, and what happens when some changed.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, IdentityTrust, SafetyNumber as Known};
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_view::dialog::safety::{Number, SafetyNumber, SafetyReview, Viewed, blocks};

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
}

fn known(digit: &str, trust: IdentityTrust) -> Known {
    Known {
        digits: [digit; 60].concat(),
        qr: Some(vec![1, 2, 3]),
        trust,
    }
}

fn offline<T>() -> Result<T, Error> {
    Err(Error::new(ErrorKind::Unreachable, ""))
}

impl Here {
    fn new() -> Self {
        let mut time = TestRuntime::starting_at(common::NOW);
        let spaces = json!({"spaces": {}, "rail": []});
        let (app, backend) = app_of(&time, &spaces, [Feature::SafetyNumbers]);
        time.settle();
        let people = ["ana", "bo", "cy", "di", "eli", "fay"];
        app.stores.contacts.update(|c| {
            c.upsert_many(people.map(|id| Contact {
                id: id.into(),
                name: format!("{id} L"),
                number: (id == "ana").then(|| "+12025550101".to_owned()),
                ..Contact::default()
            }));
        });
        let chat = Conversation::direct(&"me".into(), &"ana".into(), "ana L");
        app.stores.conversations.update(|c| c.upsert(chat));
        backend.take_asked();
        Self { time, app, backend }
    }

    fn open(&mut self) -> SafetyNumber {
        let number = SafetyNumber::new(&self.app, &"ana".into());
        assert_eq!(number.view(), Viewed::Loading);
        self.time.settle();
        number
    }

    fn review(&self, who: &[&str]) -> SafetyReview {
        let who: Vec<ContactId> = who.iter().map(|&who| who.into()).collect();
        let chat = ConversationId::direct(&"ana".into());
        SafetyReview::new(&self.app, &chat, "n1", &who)
    }
}

fn shown(number: &SafetyNumber) -> Number {
    match number.view() {
        Viewed::Number(number) => *number,
        other => panic!("{other:?}"),
    }
}

#[test]
fn sixty_digits_are_twelve_groups_however_they_are_spaced() {
    let digits = "1234567890".repeat(6);
    let all = blocks(&digits);
    assert_eq!((all.len(), &*all[0], &*all[1]), (12, "12345", "67890"));
    assert_eq!(blocks(&all.join(" ")), all);
    assert_eq!(blocks(&all.join("\n")), all);
}

#[test]
fn a_number_is_marked_as_verified_and_cleared() {
    let mut here = Here::new();
    here.backend
        .safety_number
        .always(Ok(Some(known("1", IdentityTrust::Default))));
    let number = here.open();
    let now = shown(&number);
    assert_eq!(
        (now.state, now.change),
        ("Not verified", "Mark as verified")
    );
    assert_eq!((now.hints.len(), now.blocks.len()), (1, 12));
    number.change();
    assert!(number.is_busy());
    // Once.
    number.change();
    here.time.settle();
    let now = shown(&number);
    assert_eq!((now.state, now.change), ("Verified", "Clear verification"));
    number.change();
    here.time.settle();
    assert_eq!(shown(&number).state, "Not verified");
    let asked = here.backend.take_asked();
    let verified = format!("verify ana {}", "1".repeat(60));
    assert_eq!(asked, ["safety number ana", &*verified, "approve ana"]);
}

#[test]
fn a_number_that_changed_meanwhile_is_shown_anew() {
    let mut here = Here::new();
    here.backend
        .safety_number
        .once(Ok(Some(known("1", IdentityTrust::Default))));
    let number = here.open();
    here.backend
        .safety_number
        .always(Ok(Some(known("2", IdentityTrust::Untrusted))));
    here.backend.verify_identity.once(offline());
    number.change();
    here.time.settle();
    let now = shown(&number);
    assert!(
        now.problem
            .unwrap()
            .starts_with("The safety number you are trying")
    );
    assert_eq!((&*now.blocks[0], now.state), ("22222", "Not approved yet"));
    assert_eq!(now.hints.len(), 2);
    // Another reason, and the number is still the same.
    here.backend.verify_identity.once(offline());
    number.change();
    here.time.settle();
    let why = "Couldn’t mark it as verified. Check the connection and try again.";
    assert_eq!(shown(&number).problem.as_deref(), Some(why));
}

#[test]
fn without_a_key_or_an_answer_there_is_no_number() {
    let mut here = Here::new();
    here.backend.safety_number.once(Ok(None));
    assert_eq!(here.open().view(), Viewed::Nothing);
    here.backend.safety_number.once(offline());
    assert_eq!(here.open().view(), Viewed::Failed);
}

#[test]
fn a_few_are_listed_and_accepted() {
    let mut here = Here::new();
    here.backend
        .safety_number
        .always(Ok(Some(known("1", IdentityTrust::Untrusted))));
    let review = here.review(&["ana", "bo"]);
    let now = review.view();
    assert_eq!(
        (now.next, now.sends, now.can_review),
        ("Send anyway", true, false)
    );
    let people: Vec<_> = now.people.iter().map(|p| p.about.as_deref()).collect();
    assert_eq!(people, [Some("+12025550101"), None]);
    // It cannot be accepted: nothing is sent.
    here.backend.approve_identity.once(offline());
    let done = Rc::new(Cell::new(false));
    let tell = Rc::clone(&done);
    review.send(move || tell.set(true));
    assert_eq!(review.view().next, "Sending…");
    here.time.settle();
    assert!(!done.get() && review.view().failure.is_some());
    let tell = Rc::clone(&done);
    review.send(move || tell.set(true));
    here.time.settle();
    assert!(done.get() && review.view().failure.is_none());
}

#[test]
fn whoever_was_verified_needs_no_anyway() {
    let mut here = Here::new();
    here.backend
        .safety_number
        .always(Ok(Some(known("1", IdentityTrust::Verified))));
    here.open();
    let now = here.review(&["ana"]).view();
    assert_eq!(now.next, "Send");
    let about = now.people[0].about.as_deref();
    assert_eq!(about, Some("+12025550101 · Verified"));
}

#[test]
fn many_are_only_listed_when_asked_for() {
    let here = Here::new();
    let review = here.review(&["ana", "bo", "cy", "di", "eli", "fay"]);
    let now = review.view();
    assert!(now.people.is_empty() && now.can_review);
    assert!(now.description.starts_with("You have 6 connections"));
    review.review();
    let now = review.view();
    assert_eq!((now.people.len(), now.next, now.sends), (6, "Done", false));
    review.reviewed();
    let now = review.view();
    assert_eq!((now.people.len(), now.next, now.sends), (0, "Send", true));
}

#[test]
fn a_chat_that_was_blocked_has_nothing_to_send() {
    let here = Here::new();
    let review = here.review(&["ana"]);
    assert!(review.is_possible());
    here.app.stores.contacts.update(|contacts| {
        let ana = contacts.get(&"ana".into()).unwrap();
        let blocked = Contact {
            blocked: true,
            ..(**ana).clone()
        };
        contacts.upsert_many([blocked]);
    });
    assert!(!review.is_possible());
}
