use std::cell::Cell;
use std::rc::Rc;

use snowdrop_core::services::send::{DraftPipeline, OutgoingDraft, TYPING_REFRESH_MS};
use snowdrop_core::stores::privacy::PhonePrivacyState;
use snowdrop_domain::ConversationId;

use crate::common;
use crate::fixture::*;

struct Guard(Cell<bool>);

impl DraftPipeline for Guard {
    fn allows_typing(&self, _chat: &ConversationId) -> bool {
        self.0.get()
    }
}

/// What the backend was told, `+` for started and `-` for stopped.
fn told(f: &mut Fixture, typing: &[bool]) -> String {
    for &typing in typing {
        f.send.set_typing(&dm(), typing);
    }
    f.settle();
    let sign = |a: &String| if a.ends_with("true") { '+' } else { '-' };
    f.asked("typing").iter().map(sign).collect()
}

#[test]
fn typing_is_said_every_ten_seconds_and_its_end_once() {
    let mut f = Fixture::new();
    assert_eq!(told(&mut f, &[false]), "");
    assert_eq!(told(&mut f, &[true, true]), "+");
    f.advance(TYPING_REFRESH_MS.unsigned_abs() - 1);
    assert_eq!(told(&mut f, &[true]), "");
    f.advance(1);
    assert_eq!(told(&mut f, &[true, false, false]), "+-");
    assert_eq!(told(&mut f, &[true]), "+");
}

#[test]
fn a_sent_message_ends_typing_by_itself() {
    let mut f = Fixture::new();
    assert_eq!(told(&mut f, &[true]), "+");
    f.wait(f.send.send(OutgoingDraft::text(dm(), "hi")))
        .unwrap();
    assert_eq!(told(&mut f, &[false]), "");
    assert_eq!(told(&mut f, &[true]), "+");
}

#[test]
fn typing_is_kept_from_some() {
    let guard = Rc::new(Guard(Cell::new(false)));
    let mut f = Fixture::with(Rc::clone(&guard) as _);
    assert_eq!(told(&mut f, &[true]), "", "a plugin");
    guard.0.set(true);
    f.app
        .stores
        .settings
        .update(|s| s.behaviour.send_typing_indicators = false);
    assert_eq!(told(&mut f, &[true]), "", "the setting");
    f.app
        .stores
        .settings
        .update(|s| s.behaviour.send_typing_indicators = true);
    let session = &f.app.stores.session;
    session.update(|s| s.phone_privacy = PhonePrivacyState::Pending);
    assert_eq!(told(&mut f, &[true]), "", "the phone may have it off");
    f.app
        .stores
        .session
        .update(|s| s.phone_privacy = PhonePrivacyState::Unsupported);
    let stranger = common::direct("zed");
    let chat = stranger.id.clone();
    f.app.stores.conversations.update(|c| c.upsert(stranger));
    f.send.set_typing(&chat, true);
    assert_eq!(told(&mut f, &[]), "", "someone not accepted");
    f.app.stores.local.update(|l| l.mark_accepted(&chat, 1));
    f.send.set_typing(&chat, true);
    assert_eq!(told(&mut f, &[]), "+");
}

#[test]
fn an_end_is_said_even_when_typing_was_turned_off_meanwhile() {
    let mut f = Fixture::new();
    assert_eq!(told(&mut f, &[true]), "+");
    f.app
        .stores
        .settings
        .update(|s| s.behaviour.send_typing_indicators = false);
    assert_eq!(told(&mut f, &[false]), "-");
}
