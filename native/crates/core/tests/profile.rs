//! Changing the user's own profile.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::rc::Rc;
use std::sync::Arc;

use snowdrop_core::backend::{AvatarChange, Feature, Media, ProfileUpdate};
use snowdrop_core::services::App;
use snowdrop_core::services::profile::{ProfileFailure, ProfileService};
use snowdrop_core::testing::{FakeBackend, TestRuntime, app, contact};
use snowdrop_core::{Error, ErrorKind};
use snowdrop_domain::contact::Contact;

struct Fixture {
    time: TestRuntime,
    backend: Rc<FakeBackend>,
    app: Rc<App>,
    service: ProfileService,
}

fn update(avatar: AvatarChange) -> ProfileUpdate {
    ProfileUpdate {
        given_name: "Wren".into(),
        family_name: "Halloway".into(),
        about: "Potter".into(),
        about_emoji: String::new(),
        avatar,
    }
}

fn saved() -> Contact {
    Contact {
        name: "Wren Halloway".into(),
        ..contact("me")
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with([Feature::Profile])
    }

    fn with(features: impl IntoIterator<Item = Feature>) -> Self {
        let time = TestRuntime::starting_at(1_000_000);
        let backend = FakeBackend::new(contact("me"), features);
        let app = app(&time, &backend);
        let held = Contact {
            avatar_url: Some("data:image/png;base64,b2xk".into()),
            ..contact("me")
        };
        app.stores.session.update(|s| s.me = Some(held));
        let service = ProfileService::new(Rc::clone(&app));
        Self {
            time,
            backend,
            app,
            service,
        }
    }

    fn save(&mut self, avatar: AvatarChange) -> Result<(), ProfileFailure> {
        self.backend.update_profile.once(Ok(saved()));
        let work = self.service.save(update(avatar));
        self.time.block_on(work)
    }

    fn photo(&self) -> Option<String> {
        let session = self.app.stores.session.get();
        session
            .me
            .as_ref()
            .and_then(|c| c.avatar_url.as_deref().map(str::to_owned))
    }
}

#[test]
fn a_saved_profile_is_the_users_own_everywhere() {
    let mut f = Fixture::new();
    f.save(AvatarChange::Keep).unwrap();
    let asked = f.backend.take_asked();
    assert_eq!(asked, [format!("profile {:?}", update(AvatarChange::Keep))]);
    let me = f.app.stores.session.get().me.clone().unwrap();
    assert!(me.is_self);
    assert_eq!(me.name, "Wren Halloway");
    let contacts = f.app.stores.contacts.get();
    assert_eq!(contacts.get(&"me".into()).map(|c| (**c).clone()), Some(me));
}

#[test]
fn the_photo_is_kept_removed_or_replaced() {
    let new = Media {
        content_type: "image/jpeg".into(),
        bytes: Arc::from(b"new".as_slice()),
    };
    let cases = [
        (AvatarChange::Keep, Some("data:image/png;base64,b2xk")),
        (AvatarChange::Remove, None),
        (AvatarChange::Set(new), Some("data:image/jpeg;base64,bmV3")),
    ];
    for (avatar, held) in cases {
        let mut f = Fixture::new();
        f.save(avatar).unwrap();
        assert_eq!(f.photo().as_deref(), held);
    }
}

#[test]
fn a_connection_that_cannot_change_profiles_says_so() {
    let mut f = Fixture::with([]);
    assert_eq!(
        f.save(AvatarChange::Keep).unwrap_err().to_string(),
        "This connection can't change your profile."
    );
    assert!(f.backend.take_asked().is_empty());
}

#[test]
fn a_failed_save_changes_nothing_and_says_so() {
    let mut f = Fixture::new();
    f.backend
        .update_profile
        .once(Err(Error::new(ErrorKind::Io, "")));
    let work = f.service.save(update(AvatarChange::Remove));
    assert_eq!(
        f.time.block_on(work).unwrap_err().to_string(),
        "Couldn't save your profile. Check your connection and try again."
    );
    assert!(f.photo().is_some());
    assert!(f.app.stores.contacts.get().get(&"me".into()).is_none());
}

#[test]
fn saves_go_one_at_a_time_in_the_order_made() {
    let mut f = Fixture::new();
    let slow = f.backend.update_profile.held();
    let first = f.service.save(update(AvatarChange::Remove));
    f.backend.update_profile.once(Ok(saved()));
    let second = f.service.save(update(AvatarChange::Keep));
    f.time.settle();
    assert_eq!(f.backend.take_asked().len(), 1);
    slow.send(Ok(saved())).unwrap();
    f.time.block_on(first).unwrap();
    f.time.block_on(second).unwrap();
    assert_eq!(f.photo(), None, "the second kept what the first left");
}
