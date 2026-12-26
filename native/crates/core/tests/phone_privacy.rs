//! Reading the phone's privacy settings, and changing them while answers cross on the way.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::backend::{Feature, PhonePrivacy, PhonePrivacyChange};
use snowdrop_core::services::App;
use snowdrop_core::services::phone_privacy::PhonePrivacyService;
use snowdrop_core::stores::privacy::PhonePrivacyState::{self, Pending, Ready, Unsupported};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind};

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    service: PhonePrivacyService,
}

const ALL_ON: PhonePrivacy = PhonePrivacy {
    read_receipts: Some(true),
    typing_indicators: Some(true),
    link_previews: Some(true),
    sealed_sender_indicators: None,
};

fn receipts(on: bool) -> PhonePrivacyChange {
    PhonePrivacyChange {
        read_receipts: Some(on),
        ..PhonePrivacyChange::default()
    }
}

fn refused() -> Error {
    Error::new(ErrorKind::Io, "")
}

impl Fixture {
    fn new() -> Self {
        let time = TestRuntime::starting_at(1_000_000);
        let features = [Feature::PhonePrivacy, Feature::PhonePrivacyUpdate];
        let backend = FakeBackend::new(contact("me"), features);
        let app = app(&time, &backend);
        let service = PhonePrivacyService::new(Rc::clone(&app));
        Self {
            time,
            backend,
            app,
            service,
        }
    }

    /// The phone has everything on, and we know.
    fn ready() -> Self {
        let mut f = Self::new();
        f.backend.phone_privacy.always(Ok(ALL_ON));
        f.refresh();
        f
    }

    fn refresh(&mut self) {
        let service = self.service.clone();
        self.time
            .runtime
            .spawn(async move { service.refresh().await })
            .detach();
        self.time.settle();
    }

    fn change(&mut self, on: bool) {
        let service = self.service.clone();
        let work = async move {
            let _ = service.update(receipts(on)).await;
        };
        self.time.runtime.spawn(work).detach();
        self.time.settle();
    }

    fn state(&self) -> PhonePrivacyState {
        self.app.stores.session.get().phone_privacy
    }

    fn receipts(&self) -> Option<bool> {
        match self.state() {
            Ready(values) => values.read_receipts,
            state => panic!("{state:?}"),
        }
    }

    fn reads(&self) -> usize {
        self.backend
            .take_asked()
            .iter()
            .filter(|c| *c == "phone privacy")
            .count()
    }
}

#[test]
fn without_the_feature_the_local_settings_apply() {
    let mut f = Fixture::new();
    f.backend.features.take();
    f.refresh();
    assert_eq!(f.state(), Unsupported);
    let service = f.service.clone();
    assert!(
        !f.time
            .block_on(async move { service.update(receipts(false)).await })
    );
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn they_are_unknown_until_the_first_read_and_follow_every_later_one() {
    let mut f = Fixture::new();
    let answer = f.backend.phone_privacy.held();
    f.refresh();
    assert_eq!(f.state(), Pending);
    answer.send(Ok(ALL_ON)).unwrap();
    f.time.settle();
    assert_eq!(f.state(), Ready(ALL_ON));
    f.backend.phone_privacy.always(Ok(PhonePrivacy::default()));
    f.refresh();
    assert_eq!(f.state(), Ready(PhonePrivacy::default()));
}

#[test]
fn a_failed_read_is_tried_again_quickly_and_then_ever_more_slowly() {
    let mut f = Fixture::new();
    f.backend.phone_privacy.always(Err(refused()));
    f.refresh();
    assert_eq!(f.reads(), 1);
    f.time.advance(Duration::from_secs(3 * 9));
    assert_eq!(f.reads(), 9);
    for wait in [6, 12, 24, 48, 60, 60] {
        f.time.advance(Duration::from_secs(wait - 1));
        assert_eq!(f.reads(), 0, "before {wait}");
        f.time.advance(Duration::from_secs(1));
        assert_eq!(f.reads(), 1, "at {wait}");
    }
    assert_eq!(f.state(), Pending);
    // A new connection starts over.
    f.refresh();
    f.time.advance(Duration::from_secs(3));
    assert_eq!(f.reads(), 2);
}

#[test]
fn a_read_that_works_or_a_stop_ends_the_tries() {
    for stops in [false, true] {
        let mut f = Fixture::new();
        f.backend.phone_privacy.once(Err(refused()));
        f.backend.phone_privacy.always(Ok(ALL_ON));
        f.refresh();
        if stops {
            f.service.stop();
        } else {
            f.refresh();
        }
        f.reads();
        f.time.advance(Duration::from_secs(600));
        assert_eq!(f.reads(), 0);
    }
}

#[test]
fn an_answer_that_comes_after_the_stop_does_not_count() {
    let mut f = Fixture::new();
    let answer = f.backend.phone_privacy.held();
    f.refresh();
    f.service.stop();
    answer.send(Ok(ALL_ON)).unwrap();
    f.time.settle();
    assert_eq!(f.state(), Pending);
}

#[test]
fn a_change_shows_at_once_and_goes_back_if_refused() {
    let mut f = Fixture::ready();
    let answer = f.backend.update_phone_privacy.held();
    f.change(false);
    assert_eq!(f.receipts(), Some(false));
    answer.send(Err(refused())).unwrap();
    f.time.settle();
    assert_eq!(f.state(), Ready(ALL_ON));
    f.change(false);
    assert_eq!(f.receipts(), Some(false));
}

#[test]
fn of_two_changes_the_last_one_the_phone_took_is_shown() {
    // The two changes, which answer comes first, whether each is taken, and what is left.
    let cases = [
        ([false, false], [0, 1], [false, true], false),
        ([false, true], [0, 1], [false, false], true),
        ([false, true], [1, 0], [false, false], true),
        ([false, true], [0, 1], [true, false], false),
        ([false, true], [1, 0], [true, false], false),
        ([false, true], [1, 0], [true, true], true),
    ];
    for (changes, order, taken, left) in cases {
        let mut f = Fixture::ready();
        let mut answers = changes.map(|on| {
            let answer = f.backend.update_phone_privacy.held();
            f.change(on);
            Some(answer)
        });
        for which in order {
            let result = if taken[which] { Ok(()) } else { Err(refused()) };
            answers[which].take().unwrap().send(result).unwrap();
            f.time.settle();
        }
        assert_eq!(f.receipts(), Some(left), "{changes:?} {order:?} {taken:?}");
    }
}

#[test]
fn a_read_from_before_a_change_does_not_undo_it() {
    let mut f = Fixture::ready();
    let answer = f.backend.phone_privacy.held();
    f.refresh();
    f.change(false);
    answer.send(Ok(ALL_ON)).unwrap();
    f.time.settle();
    assert_eq!(f.receipts(), Some(false));
}
