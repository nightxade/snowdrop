//! The user's own emoji, and the card that takes someone else's into them.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, Media};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::stores::custom_emoji::CustomEmoji;
use snowdrop_core::testing::{FakeBackend, TestRuntime};
use snowdrop_domain::ConversationId;
use snowdrop_domain::message::Attachment;
use snowdrop_view::emoji::{CardView, Collection, EmojiCard, NotAnEmoji};

const HI: &str = "data:image/png;base64,aGk=";
const HO: &str = "data:image/png;base64,aG8=";

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    own: Collection,
}

fn media(kind: &str, bytes: &[u8]) -> Media {
    Media {
        content_type: kind.to_owned(),
        bytes: bytes.to_vec().into(),
    }
}

fn png(bytes: &[u8]) -> Media {
    media("image/png", bytes)
}

fn picture(size: Option<u64>) -> Attachment {
    Attachment {
        id: "p".to_owned(),
        content_type: "image/png".to_owned(),
        size,
        ..Attachment::default()
    }
}

impl Here {
    fn new() -> Self {
        let time = TestRuntime::starting_at(1000);
        let spaces = json!({ "spaces": {}, "rail": [] });
        let (app, backend) = app_of(&time, &spaces, [Feature::Attachments]);
        backend.take_asked();
        // What a picture is, is in its first byte here.
        let measure = |media: Media| {
            let size = match media.bytes[0] {
                b'w' => Some((1025_u32, 10_u32)),
                b'?' => None,
                _ => Some((1024, 1024)),
            };
            Box::pin(std::future::ready(size)) as _
        };
        Self {
            time,
            own: Collection::new(&app, measure),
            app,
            backend,
        }
    }

    fn collect(&self, name: &str, url: &str) {
        self.own.save_image(name, url).unwrap();
    }

    fn names(&self) -> Vec<String> {
        let all = self.own.found("");
        all.iter().map(|e| e.name().to_owned()).collect()
    }

    fn card(&mut self, file: &Attachment) -> EmojiCard {
        let chat = ConversationId::group("g1");
        let card = EmojiCard::new(&self.own, &chat, "party", file, || {});
        self.time.settle();
        card
    }

    /// A card for a picture with these bytes.
    fn card_of(&mut self, bytes: &[u8]) -> EmojiCard {
        self.backend.attachment.always(Ok(Some(png(bytes))));
        self.card(&picture(None))
    }
}

// The collection

#[test]
fn a_name_is_valid_and_not_taken() {
    let here = Here::new();
    let invalid = "Name your emoji using 1–32 lowercase letters, numbers, +, - or _.";
    for bad in ["", "Party", "a b", &"x".repeat(33)] {
        assert_eq!(here.own.name_problem(bad), Some(invalid));
    }
    assert_eq!(here.own.name_problem("party_2"), None);
    here.collect("party", HI);
    let taken = "That name is already in your collection. Choose another.";
    assert_eq!(here.own.name_problem("party"), Some(taken));
    assert_eq!(here.own.save_image("party", HO), Err(taken.to_owned()));
}

#[test]
fn a_picture_is_small_and_of_a_known_kind() {
    let mut here = Here::new();
    let too_large = vec![0; 256 * 1024 + 1];
    for (media, expected) in [
        (png(b"hi"), Ok(HI)),
        (png(&too_large), Err(NotAnEmoji::TooLarge)),
        (media("image/bmp", b"hi"), Err(NotAnEmoji::Kind)),
        (png(b"wide"), Err(NotAnEmoji::Dimensions)),
        (png(b"?"), Err(NotAnEmoji::Unreadable)),
    ] {
        let checked = here.time.block_on(here.own.check(media));
        assert_eq!(checked.as_deref(), expected.as_ref().copied());
    }
}

#[test]
fn a_text_goes_in_as_one_line() {
    let here = Here::new();
    let refused = Err("Use 1–200 characters, no line breaks.".to_owned());
    assert_eq!(here.own.save_text("shrug", "a\nb"), refused);
    assert_eq!(here.own.save_text("shrug", "  ok "), Ok(()));
    let shrug = CustomEmoji::text("shrug", "ok").unwrap();
    assert_eq!(here.own.found("hru"), [shrug]);
    assert!(here.own.found("x").is_empty());
    assert_eq!(here.own.found("SHR").len(), 1);
    here.own.remove("shrug");
    assert!(here.names().is_empty());
}

#[test]
fn a_chosen_picture_goes_into_the_account_it_was_chosen_for() {
    let mut here = Here::new();
    let added = here.own.add_image("party", png(b"hi"));
    here.time.block_on(added).unwrap();
    assert_eq!(here.names(), ["party"]);
    let added = here.own.add_image("bad", png(b"wide"));
    let refused = "Choose an image no larger than 1024 × 1024 pixels.".to_owned();
    assert_eq!(here.time.block_on(added), Err(refused));
    // The user went to another account while it was read.
    let added = here.own.add_image("late", png(b"hi"));
    let session = &here.app.stores.session;
    session.update(|session| session.me = None);
    here.time.block_on(added).unwrap();
    assert_eq!(here.names(), ["party"]);
}

// The card

#[test]
fn someone_elses_emoji_is_added_under_its_name() {
    let mut here = Here::new();
    let card = here.card_of(b"hi");
    assert_eq!(card.view(), CardView::Add);
    assert_eq!(card.picture(), Some(png(b"hi")));
    card.add();
    assert_eq!(card.view(), CardView::Added("party".to_owned()));
    assert_eq!(here.names(), ["party"]);
    // Added once.
    card.add();
    assert_eq!(here.names(), ["party"]);
}

#[test]
fn a_picture_that_is_there_already_is_not_added_again() {
    let mut here = Here::new();
    // Of another kind by its label, but the same picture.
    here.collect("fun", "data:image/webp;base64,aGk=");
    let card = here.card_of(b"hi");
    assert_eq!(card.view(), CardView::Have("fun".to_owned()));
    card.add();
    assert_eq!(here.names(), ["fun"]);
}

#[test]
fn another_of_the_same_name_is_never_replaced() {
    let mut here = Here::new();
    here.collect("party", HO);
    here.collect("party_2", HO);
    let card = here.card_of(b"hi");
    let named = |name: &str, problem: Option<&'static str>| CardView::Rename {
        name: name.to_owned(),
        problem,
    };
    assert_eq!(card.view(), named("party_3", None));
    card.rename("Party_2");
    let taken = "That name is already in your collection. Choose another.";
    assert_eq!(card.view(), named("party_2", Some(taken)));
    card.add();
    assert_eq!(here.names(), ["party", "party_2"]);
    card.rename("mine");
    card.add();
    assert_eq!(card.view(), CardView::Added("mine".to_owned()));
    assert_eq!(here.names(), ["party", "party_2", "mine"]);
}

#[test]
fn what_is_no_emoji_says_why() {
    let mut here = Here::new();
    let refused = |why| CardView::Refused(why);
    assert_eq!(
        here.card_of(b"wide").view(),
        refused(NotAnEmoji::Dimensions)
    );
    assert_eq!(here.card_of(b"?").view(), refused(NotAnEmoji::Unreadable));
    here.backend.take_asked();
    let large = picture(Some(256 * 1024 + 1));
    assert_eq!(here.card(&large).view(), refused(NotAnEmoji::TooLarge));
    assert!(here.backend.take_asked().is_empty(), "it is not fetched");
    let too_large = Error::new(ErrorKind::TooLarge, "too large");
    here.backend.attachment.always(Err(too_large));
    let card = here.card(&picture(None));
    assert_eq!(card.view(), refused(NotAnEmoji::TooLarge));
}

#[test]
fn one_that_did_not_come_can_be_asked_for_again() {
    let mut here = Here::new();
    let failed = Error::new(ErrorKind::Timeout, "no answer");
    here.backend.attachment.always(Err(failed));
    let card = here.card(&picture(None));
    assert_eq!(card.view(), CardView::Unavailable);
    here.backend.attachment.always(Ok(Some(png(b"hi"))));
    card.try_again();
    assert_eq!(card.view(), CardView::Loading);
    here.time.settle();
    assert_eq!(card.view(), CardView::Add);
}

#[test]
fn a_full_collection_says_so() {
    let mut here = Here::new();
    for at in 0..32 {
        here.own.save_text(&format!("e{at}"), "x").unwrap();
    }
    let card = here.card_of(b"hi");
    card.add();
    assert_eq!(card.view(), CardView::Add);
    let full = "Your emoji collection is full. Remove an emoji before adding another.";
    assert_eq!(card.error().as_deref(), Some(full));
}
