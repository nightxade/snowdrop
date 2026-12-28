//! Whose picture is shown, where it comes from, and when it is asked for.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::app::app_of;
use jiff::tz::TimeZone;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media};
use snowdrop_core::data_url;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::settings::Appearance;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::avatar::AvatarRef;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::message::Quote;
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message, MessageId};
use snowdrop_theme::engine::Shell;
use snowdrop_view::{
    Details, Face, Foot, Glimpse, MessageRow, OpenChat, Portrait, Portraits, Profile, Start,
};

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    portraits: Portraits,
}

fn photo(of: &str) -> Media {
    Media {
        content_type: "image/png".to_owned(),
        bytes: of.as_bytes().into(),
    }
}

fn dm(who: &str) -> ConversationId {
    ConversationId::direct(&who.into())
}

fn club() -> ConversationId {
    ConversationId::group("club")
}

fn contact(id: &str) -> Contact {
    Contact {
        id: id.into(),
        name: format!("{id} Lind"),
        color: "var(--snowdrop-avatar-5)".to_owned(),
        ..Contact::default()
    }
}

/// Someone the user does not know, who has a picture.
fn stranger(id: &str) -> Contact {
    Contact {
        has_avatar: true,
        ..contact(id)
    }
}

fn friend(id: &str) -> Contact {
    Contact {
        in_contacts: true,
        ..stranger(id)
    }
}

impl Here {
    fn with(contacts: impl IntoIterator<Item = Contact>) -> Self {
        Self::able_to([Feature::Avatars], contacts)
    }

    fn able_to(
        features: impl IntoIterator<Item = Feature>,
        contacts: impl IntoIterator<Item = Contact>,
    ) -> Self {
        let time = TestRuntime::starting_at(1_790_770_800_000);
        let (app, backend) = app_of(&time, &json!({ "spaces": {}, "rail": [] }), features);
        app.stores.contacts.update(|c| c.upsert_many(contacts));
        backend.avatar.always(Ok(Some(photo("asked"))));
        backend.take_asked();
        Self {
            portraits: Portraits::new(&app),
            time,
            app,
            backend,
        }
    }

    fn change(&self, contact: Contact) {
        self.app
            .stores
            .contacts
            .update(|c| c.upsert_many([contact]));
    }

    fn chat(&self, chat: Conversation) {
        self.app.stores.conversations.update(|c| c.upsert(chat));
    }

    fn chat_with(&self, who: &str) {
        self.chat(Conversation::direct(&"me".into(), &who.into(), who));
    }

    fn accept(&self, chat: &ConversationId) {
        self.app.stores.local.update(|l| l.mark_accepted(chat, 1));
    }

    fn portrait(&self, who: &str, chat: Option<&ConversationId>) -> Portrait {
        let profile = Profile::of(&self.app, &who.into(), chat);
        *profile.face.portrait.unwrap()
    }

    fn of_chat(&self, chat: &ConversationId) -> Portrait {
        let details = Details::of(&self.app, chat).unwrap();
        *details.face.portrait.unwrap()
    }

    fn fetch(&mut self, portrait: &Portrait) -> Option<Media> {
        let (portraits, portrait) = (self.portraits.clone(), portrait.clone());
        self.time
            .block_on(async move { portraits.fetch(&portrait).await })
    }

    fn is_held(&mut self, portrait: &Portrait) -> bool {
        let held = self.portraits.glimpse(portrait) == Glimpse::Settled(None);
        self.backend.take_asked();
        assert_eq!(self.fetch(portrait).is_none(), held);
        assert_eq!(self.backend.take_asked().is_empty(), held);
        held
    }
}

#[test]
fn a_picture_is_asked_for_once_and_then_there_at_once() {
    let mut here = Here::with([friend("ana")]);
    let ana = here.portrait("ana", None);
    assert_eq!(here.portraits.glimpse(&ana), Glimpse::Meanwhile(None));
    assert_eq!(here.fetch(&ana), Some(photo("asked")));
    assert_eq!(here.backend.take_asked(), ["avatar contact:ana"]);
    let there = Glimpse::Settled(Some(photo("asked")));
    assert_eq!(here.portraits.glimpse(&ana), there);
}

#[test]
fn someone_without_a_picture_keeps_the_initials() {
    let mut here = Here::with([friend("ana")]);
    here.backend.avatar.always(Ok(None));
    let ana = here.portrait("ana", None);
    assert_eq!(here.fetch(&ana), None);
    assert_eq!(here.portraits.glimpse(&ana), Glimpse::Settled(None));
}

#[test]
fn whoever_gets_into_the_users_contacts_is_looked_at_again() {
    // The phone may have a picture of them where there was none before.
    let known = Contact {
        profile_sharing: true,
        ..contact("ana")
    };
    let here = Here::with([known.clone()]);
    let before = here.portrait("ana", None);
    here.change(Contact {
        in_contacts: true,
        ..known
    });
    let after = here.portrait("ana", None);
    assert!(before != after);
    assert!(before.is_of_same(&after));
}

#[test]
fn a_failure_leaves_the_initials() {
    let mut here = Here::with([friend("ana")]);
    let failure = Error::new(ErrorKind::Io, "gone");
    here.backend.avatar.always(Err(failure));
    let ana = here.portrait("ana", None);
    assert_eq!(here.fetch(&ana), None);
    // The next one to show it asks again.
    assert_eq!(here.portraits.glimpse(&ana), Glimpse::Meanwhile(None));
}

#[test]
fn a_picture_that_was_just_set_stands_in_until_there_is_an_answer() {
    let set = photo("set");
    let ana = Contact {
        avatar_url: Some(data_url::encode(&set).into()),
        ..friend("ana")
    };
    let mut here = Here::with([ana.clone()]);
    let portrait = here.portrait("ana", None);
    let meanwhile = Glimpse::Meanwhile(Some(set.clone()));
    assert_eq!(here.portraits.glimpse(&portrait), meanwhile);
    here.backend.avatar.once(Ok(None));
    assert_eq!(here.fetch(&portrait), Some(set.clone()));
    assert_eq!(here.fetch(&portrait), Some(photo("asked")));

    // It is all there is where pictures can't be asked for.
    let here = Here::able_to([], [ana]);
    let portrait = here.portrait("ana", None);
    assert_eq!(
        here.portraits.glimpse(&portrait),
        Glimpse::Settled(Some(set))
    );
}

#[test]
fn another_version_is_another_portrait() {
    let here = Here::with([friend("ana")]);
    let before = here.portrait("ana", None);
    here.change(Contact {
        avatar_version: Some(2),
        ..friend("ana")
    });
    assert!(here.portrait("ana", None) != before);
}

#[test]
fn the_user_and_those_they_know_are_shown_and_a_stranger_is_not() {
    let sharing = Contact {
        profile_sharing: true,
        ..contact("bea")
    };
    let mut here = Here::with([contact("me"), friend("ana"), sharing, stranger("zed")]);
    for (who, held) in [("me", false), ("ana", false), ("bea", false), ("zed", true)] {
        let portrait = here.portrait(who, None);
        assert_eq!(here.is_held(&portrait), held, "{who}");
    }
}

#[test]
fn a_stranger_is_shown_once_the_request_is_accepted() {
    let mut here = Here::with([stranger("zed")]);
    here.chat_with("zed");
    for portrait in [
        here.portrait("zed", Some(&dm("zed"))),
        here.of_chat(&dm("zed")),
    ] {
        assert!(here.is_held(&portrait));
    }
    here.accept(&dm("zed"));
    for portrait in [
        here.portrait("zed", Some(&dm("zed"))),
        here.of_chat(&dm("zed")),
    ] {
        assert!(!here.is_held(&portrait));
    }
}

#[test]
fn a_stranger_is_shown_on_request_and_only_that_one() {
    let mut here = Here::with([stranger("zed"), stranger("yan")]);
    here.chat_with("zed");
    let zed = here.portrait("zed", Some(&dm("zed")));
    let yan = here.portrait("yan", None);
    assert!(here.portraits.can_reveal(&zed) && here.portraits.can_reveal(&yan));

    let told = Rc::new(Cell::new(0));
    let count = Rc::clone(&told);
    let _listening = here.portraits.on_reveal(move || count.set(count.get() + 1));
    here.portraits.reveal(&zed);
    here.portraits.reveal(&zed);
    assert_eq!(told.get(), 1);
    assert!(!here.portraits.can_reveal(&zed) && !here.is_held(&zed));
    // Wherever else they are, too.
    let elsewhere = here.portrait("zed", None);
    assert!(!here.is_held(&elsewhere));
    assert!(here.is_held(&yan));
}

#[test]
fn there_is_nothing_to_reveal_without_a_picture_or_when_it_is_shown() {
    let here = Here::with([contact("zed"), friend("ana")]);
    for who in ["zed", "ana"] {
        let portrait = here.portrait(who, None);
        assert!(!here.portraits.can_reveal(&portrait), "{who}");
    }
}

#[test]
fn a_stranger_in_a_group_the_user_accepted_is_shown() {
    let mut here = Here::with([friend("ana"), stranger("zed")]);
    let members = ["me", "ana", "zed"].map(Into::into).to_vec();
    here.chat(Conversation::group(club(), "Club", members));
    let zed = here.portrait("zed", Some(&club()));
    assert!(!here.is_held(&zed));
}

#[test]
fn a_group_has_a_picture_of_its_own_unless_it_is_a_request() {
    let mut here = Here::with([stranger("zed")]);
    let set = photo("set");
    let group = Conversation::group(club(), "Club", vec!["me".into(), "zed".into()]);
    here.chat(Conversation {
        avatar_url: Some(data_url::encode(&set).into()),
        ..group
    });
    let request = here.of_chat(&club());
    assert!(here.is_held(&request) && !here.portraits.can_reveal(&request));
    here.accept(&club());
    let accepted = here.of_chat(&club());
    assert_eq!(
        here.portraits.glimpse(&accepted),
        Glimpse::Meanwhile(Some(set))
    );
    here.backend.take_asked();
    assert_eq!(here.fetch(&accepted), Some(photo("asked")));
    assert_eq!(here.backend.take_asked(), ["avatar group:group:club"]);
    let who = AvatarRef::Group(club());
    assert!(here.backend.known_avatars.borrow().contains_key(&who));
}

/// A reply in an accepted chat, as it is shown now.
fn reply(here: &Here) -> MessageRow {
    let dates = Rc::new(DateFormat::new(TimeZone::UTC, "en").unwrap());
    let reply = Message {
        body: "Yes".to_owned(),
        quote: Some(Quote {
            author_id: "me".into(),
            sent_at: 5,
            text: "Tonight?".to_owned(),
            ranges: None,
            attachments: None,
            sticker: None,
        }),
        ..Message::new(dm("ana"), "ana".into(), 10)
    };
    let id = MessageId::new(&"ana".into(), 10);
    here.app.stores.messages.update(|m| {
        m.replace_window(&dm("ana"), vec![reply], false, false);
    });
    let open = OpenChat::new(&here.app, dates, dm("ana"));
    open.message(&id, true).unwrap()
}

#[test]
fn no_pictures_in_chats_means_none_among_the_messages_only() {
    let here = Here::with([contact("me"), friend("ana")]);
    here.chat_with("ana");
    let faces = |here: &Here| -> [Option<Face>; 3] {
        let row = reply(here);
        let Some(Start::Intro(intro)) = Start::of(&here.app, &dm("ana")) else {
            panic!("the chat has a start");
        };
        [row.face, row.quote.unwrap().face, intro.face]
    };
    let initials = faces(&here).map(|face| face.unwrap().initials);
    assert_eq!(initials, ["AL", "", "AL"], "a quote has no room for them");

    let changes: [fn(&mut Appearance); 2] = [|a| a.show_avatars = false, |a| a.shell = Shell::Tui];
    for change in changes {
        here.app.stores.settings.update(|s| {
            s.appearance.show_avatars = true;
            s.appearance.shell = Shell::default();
            change(&mut s.appearance);
        });
        assert!(faces(&here).iter().all(Option::is_none));
        assert!(Details::of(&here.app, &dm("ana")).is_some());
        assert_eq!(reply(&here).name, "ana Lind");
    }
}

#[test]
fn a_request_shows_who_asks() {
    let here = Here::with([stranger("zed")]);
    here.chat_with("zed");
    let Some(Foot::Request(request)) = Foot::of(&here.app, &dm("zed")) else {
        panic!("it is a request");
    };
    assert!(here.portraits.can_reveal(&request.face.portrait.unwrap()));
}
