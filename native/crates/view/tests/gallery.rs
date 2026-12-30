//! What was shared in a chat, tab by tab.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use common::app::app_of;
use futures_channel::oneshot;
use jiff::tz::TimeZone;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::archive::Step;
use snowdrop_core::testing::TestRuntime;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{Millis, Seq};
use snowdrop_domain::message::{Attachment, LinkPreview};
use snowdrop_domain::time::DateFormat;
use snowdrop_domain::{ConversationId, Message};
use snowdrop_view::{Gallery, GalleryKind, More, Shared, SharedThen, SharedWhat, Tab};

/// 30 September 2026, 12:20 UTC.
const NOW: Millis = 1_790_770_800_000;
const DAY: Millis = 24 * 3600 * 1000;

struct Here {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    dates: Rc<DateFormat>,
}

fn walks() -> ConversationId {
    ConversationId::group("walks")
}

fn said(by: &str, at: i32, received_at: Millis) -> Message {
    Message {
        seq: Some(Seq::from(at)),
        received_at,
        ..Message::new(walks(), by.into(), Millis::from(at))
    }
}

fn file(content_type: &str, name: Option<&str>) -> Attachment {
    Attachment {
        id: format!("{content_type} {name:?}"),
        content_type: content_type.to_owned(),
        file_name: name.map(str::to_owned),
        size: Some(2048),
        ..Attachment::default()
    }
}

fn photo(at: i32, received_at: Millis) -> Message {
    Message {
        attachments: vec![file("image/png", None)],
        ..said("bo", at, received_at)
    }
}

impl Here {
    fn new(messages: Vec<Message>) -> Self {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({ "spaces": {}, "rail": [] }), []);
        let people = [("me", "Sam Park"), ("bo", "Bo Lind")].map(|(id, name)| Contact {
            id: id.into(),
            name: name.to_owned(),
            is_self: id == "me",
            ..Contact::default()
        });
        app.stores.contacts.update(|c| c.upsert_many(people));
        let chat = Conversation::group(walks(), "Walks", vec!["me".into(), "bo".into()]);
        app.stores.local.update(|l| l.mark_accepted(&chat.id, 1));
        app.stores.conversations.update(|c| c.upsert(chat));
        let mut this = Self {
            time,
            app,
            dates: Rc::new(DateFormat::new(TimeZone::UTC, "en").unwrap()),
        };
        this.store(messages);
        this
    }

    fn store(&mut self, messages: Vec<Message>) {
        let kept = self.app.app().archive.run(move |h| {
            for message in messages {
                h.upsert(message, |_, new| new)?;
            }
            Ok(())
        });
        self.time.block_on(kept).unwrap();
    }

    fn open(&mut self) -> Gallery {
        let gallery = Gallery::new(&self.app, &self.dates, &walks());
        assert_eq!(gallery.tab(), Tab::Loading);
        self.time.settle();
        gallery
    }

    fn look_at(&mut self, gallery: &Gallery, kind: GalleryKind) -> Vec<Shared> {
        gallery.show(kind);
        self.time.settle();
        items(gallery)
    }
}

fn here(gallery: &Gallery) -> (Vec<SharedThen>, More) {
    match gallery.tab() {
        Tab::Here(then, more) => (then, more),
        other => panic!("{other:?}"),
    }
}

fn items(gallery: &Gallery) -> Vec<Shared> {
    let then = here(gallery).0.into_iter();
    then.flat_map(|then| then.items).collect()
}

#[test]
fn pictures_are_together_by_when_they_came_newest_first() {
    let mut here_ = Here::new(vec![
        photo(1, NOW - 60 * DAY),
        photo(2, NOW - 3 * DAY),
        photo(3, NOW - DAY),
        photo(4, NOW - 2000),
        photo(5, NOW - 1000),
    ]);
    let gallery = here_.open();
    let (then, more) = here(&gallery);
    let labels: Vec<_> = then
        .iter()
        .map(|t| (t.label.as_str(), t.items.len()))
        .collect();
    assert_eq!(
        labels,
        [
            ("Today", 2),
            ("Yesterday", 1),
            ("This Week", 1),
            ("August 2026", 1)
        ]
    );
    assert_eq!(more, More::None);
    assert_eq!(items(&gallery)[0].message, photo(5, 0).id);
    // The viewer goes the same way.
    let frames = SharedThen::frames(&then);
    let steps: Vec<_> = frames.iter().map(|frame| &frame.key).collect();
    let shown = items(&gallery);
    assert_eq!(
        steps,
        shown.iter().map(|item| &item.key).collect::<Vec<_>>()
    );
    assert!(frames[2].caption.starts_with("Bo Lind · Yesterday"));
}

#[test]
fn what_came_today_came_yesterday_once_the_day_is_over() {
    let mut here_ = Here::new(vec![photo(1, NOW - 1000)]);
    let gallery = Rc::new(here_.open());
    let label = Rc::new(RefCell::new(String::new()));
    let _follows = gallery.changed().subscribe({
        let (label, gallery) = (Rc::clone(&label), Rc::clone(&gallery));
        move |()| {
            here(&gallery).0[0]
                .label
                .clone_into(&mut label.borrow_mut());
        }
    });
    here_.time.advance(Duration::from_secs(24 * 60 * 60));
    assert_eq!(*label.borrow(), "Yesterday");
}

#[test]
fn each_tab_says_what_its_things_are() {
    let link = |url: &str, title: Option<&str>| LinkPreview {
        url: url.to_owned(),
        title: title.map(str::to_owned),
        description: None,
        image: None,
    };
    let of = |at: i32, by: &str, files: Vec<Attachment>| Message {
        attachments: files,
        ..said(by, at, NOW - 1000)
    };
    let links = Message {
        previews: Some(vec![
            link("https://www.example.com/a", Some("A page")),
            link("https://example.org/b", None),
        ]),
        ..said("bo", 4, NOW - 1000)
    };
    let mut here = Here::new(vec![
        of(
            1,
            "me",
            vec![
                file("audio/aac", None),
                file("audio/mpeg", Some("song.mp3")),
            ],
        ),
        of(2, "bo", vec![file("application/pdf", Some("map.pdf"))]),
        of(3, "bo", vec![file("video/mp4", None)]),
        links,
    ]);
    let gallery = here.open();
    let mut says = |kind| -> Vec<(String, String)> {
        let items = here.look_at(&gallery, kind);
        let says = |s: Shared| (s.title().to_owned(), s.about());
        items.into_iter().map(says).collect()
    };
    let at = says(GalleryKind::Media).remove(0);
    assert_eq!(at.0, "video");
    let when = at.1.split(" · ").nth(1).unwrap().to_owned();
    assert!(when.starts_with("Today at "), "{when}");
    let own = |words: [&str; 2]| (words[0].to_owned(), words[1].replace("{when}", &when));
    assert_eq!(
        says(GalleryKind::Audio),
        [
            own(["Voice message", "You · {when} · 2.0 KB"]),
            own(["song.mp3", "You · {when} · 2.0 KB"]),
        ]
    );
    assert_eq!(
        says(GalleryKind::Files),
        [own(["map.pdf", "2.0 KB · Bo Lind · {when}"])]
    );
    assert_eq!(
        says(GalleryKind::Links),
        [
            own(["A page", "example.com · Bo Lind · {when}"]),
            own(["example.org", "example.org · Bo Lind · {when}"]),
        ]
    );
}

#[test]
fn a_long_tab_is_read_a_page_at_a_time() {
    let many = (0..90).map(|at| photo(at, NOW - DAY * 40 + Millis::from(at)));
    let mut here_ = Here::new(many.collect());
    let gallery = here_.open();
    assert_eq!((items(&gallery).len(), here(&gallery).1), (40, More::Some));
    gallery.load_more();
    assert_eq!(here(&gallery).1, More::Loading);
    // One at a time.
    gallery.load_more();
    here_.time.settle();
    assert_eq!((items(&gallery).len(), here(&gallery).1), (80, More::Some));

    here_.app.app().archive.script([Step::Fail]);
    gallery.load_more();
    here_.time.settle();
    assert_eq!(
        (items(&gallery).len(), here(&gallery).1),
        (80, More::Failed)
    );
    gallery.load_more();
    here_.time.settle();
    assert_eq!((items(&gallery).len(), here(&gallery).1), (90, More::None));
}

#[test]
fn a_tab_that_cannot_be_read_is_read_again() {
    let mut here_ = Here::new(vec![photo(1, NOW)]);
    here_.app.app().archive.script([Step::Fail]);
    let gallery = here_.open();
    assert_eq!(gallery.tab(), Tab::Failed);
    gallery.load_more();
    assert_eq!(gallery.tab(), Tab::Loading);
    here_.time.settle();
    assert_eq!(items(&gallery).len(), 1);
    gallery.show(GalleryKind::Files);
    here_.time.settle();
    assert_eq!(gallery.tab(), Tab::Empty);
}

#[test]
fn it_follows_the_chat() {
    let mut here_ = Here::new(vec![photo(1, NOW - 9000), photo(2, NOW - 8000)]);
    let messages = here_.app.stores.messages.clone();
    let window = vec![photo(1, NOW - 9000), photo(2, NOW - 8000)];
    messages.update(|m| m.replace_window(&walks(), window, false, false));
    let gallery = here_.open();
    let seen = Rc::new(Cell::new(0));
    let count = Rc::clone(&seen);
    let _watching = gallery
        .changed()
        .subscribe(move |()| count.set(count.get() + 1));
    messages.update(|m| m.append_live(photo(3, NOW)));
    let shown: Vec<_> = items(&gallery).into_iter().map(|s| s.message).collect();
    assert_eq!(shown, [3, 2, 1].map(|at| photo(at, 0).id));
    messages.update(|m| m.remove(&walks(), &[photo(1, 0).id]));
    assert_eq!(items(&gallery).len(), 2);
    assert_eq!(seen.replace(0), 2);
    // Words are nothing for it.
    messages.update(|m| m.append_live(said("bo", 4, NOW)));
    assert_eq!(seen.get(), 0);
}

#[test]
fn what_is_deleted_while_a_page_is_read_is_not_shown() {
    let mut here_ = Here::new(vec![photo(1, NOW), photo(2, NOW)]);
    let messages = here_.app.stores.messages.clone();
    let window = vec![photo(1, NOW), photo(2, NOW)];
    messages.update(|m| m.replace_window(&walks(), window, false, false));
    let (answer, held) = oneshot::channel();
    here_.app.app().archive.script([Step::Hold(held)]);
    let gallery = here_.open();
    messages.update(|m| m.remove(&walks(), &[photo(2, 0).id]));
    answer.send(()).unwrap();
    here_.time.settle();
    assert_eq!(items(&gallery).len(), 1);
}

#[test]
fn a_strangers_things_wait() {
    let mut here_ = Here::new(vec![photo(1, NOW)]);
    let gallery = here_.open();
    let is_held = || match &items(&gallery)[0].what {
        SharedWhat::File { all, .. } => all.held,
        SharedWhat::Link(link) => link.held,
    };
    assert!(!is_held());
    here_.app.stores.conversations.update(|chats| {
        let mut chat = (**chats.get(&walks()).unwrap()).clone();
        chat.blocked = true;
        chats.upsert(chat);
    });
    assert!(is_held());
}
