//! How the messages of a chat are laid out.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{WORDS, demo, demo_with, ends_with, open, open_unread, picture, texts};
use serde_json::json;
use snowdrop_journey::{App, Display, Key, Modifiers, Node};

const PICTURE: &str = ".message-row .gutter .avatar";
const NAME: &str = ".message-name";
const TIME: &str = ".gutter .time";

fn arrives(app: &mut App<'_>, text: &str) {
    app.happens(&json!({"what": "message", "chat": "dm-priya", "text": text}));
    app.wait_until(WORDS, ends_with(text));
}

#[test]
fn there_is_a_picture_beside_the_first_of_someones_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    arrives(&mut app, "one");
    arrives(&mut app, "two");
    let (faces, names) = (app.find(PICTURE).unwrap(), app.find(NAME).unwrap());
    assert!(
        names.len() > 1 && faces.len() == names.len(),
        "{faces:?} {names:?}"
    );
    for (face, name) in faces.iter().zip(&names) {
        // 32 px, at the zoom of 0.9 that everything has.
        assert!((face.width - 28.8).abs() < 1.0 && (face.height - face.width).abs() < 0.1);
        assert!((face.y - name.y).abs() < 3.0, "{face:?} {name:?}");
        let gap = name.x - face.x - face.width;
        assert!((4.0..=12.0).contains(&gap), "{gap}");
    }
    // Everybody's words begin at one place, with a name above them or not.
    let words = app.find(WORDS).unwrap();
    assert!(
        words.iter().all(|one| (one.x - words[0].x).abs() < 0.6),
        "{words:?}"
    );
}

#[test]
fn a_small_picture_is_beside_what_is_quoted() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let small = app.wait_until(".quote .avatar", |all| !all.is_empty());
    let names = app.find(".quote-name").unwrap();
    assert_eq!(small.len(), names.len());
    for (face, name) in small.iter().zip(&names) {
        assert!((face.width - 14.4).abs() < 1.0, "{face:?}");
        assert!(face.x < name.x && face.y + face.height > name.y);
    }
}

/// The words begin where they would beside pictures.
#[test]
fn without_pictures_the_words_stay_where_they_are() {
    let words_at = |arguments: &[&str]| {
        let display = Display::start(1200, 800).unwrap();
        let mut app = demo_with(&display, arguments);
        open(&mut app, "Lucía Fenwick");
        let words = app.wait_until(WORDS, |all| all.len() > 5);
        assert!(words.iter().all(|one| (one.x - words[0].x).abs() < 0.6));
        let pictures = app.find(".sd-message-pane .avatar").unwrap().len();
        (words[0].x, app.find(NAME).unwrap().len(), pictures)
    };
    let ((with, names, pictures), (without, same, none)) = (words_at(&[]), words_at(&["no-faces"]));
    assert!((with - without).abs() < 0.6, "{with} {without}");
    assert!(
        names > 1 && pictures > names && none == 0,
        "{names} {pictures} {none}"
    );
    assert_eq!(names, same);
}

/// 8 px open what is new, 4 px are between the parts of one message, at the zoom of 0.9.
#[test]
fn the_messages_keep_one_scale_from_top_to_bottom() {
    const NEAR: f64 = 1.1;
    let display = Display::start(1200, 1000).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({
        "what": "message", "chat": "dm-ines", "text": "while you were away", "count": 3,
    }));
    open_unread(&mut app, "Ines Okafor");
    let fresh = app.wait_for(".sd-new-divider");
    picture(&mut app, "scale.png");
    let rows = app.find(".message-row").unwrap();
    let next = rows.iter().find(|row| row.y > fresh.y).unwrap();
    // After it comes the space that opens a message with a name.
    let gap = next.y - fresh.y - fresh.height;
    assert!((gap - 7.2).abs() < NEAR, "{gap}");
    let days = app.find(".day").unwrap();
    assert!(!days.is_empty());
    for divider in days.iter().chain([&fresh]) {
        assert!((divider.height - 18.0).abs() < NEAR, "{divider:?}");
    }
    // The words of one message under those of another of the same person.
    let words = app.find(WORDS).unwrap();
    let steps: Vec<_> = words[words.len() - 3..]
        .windows(2)
        .map(|two| two[1].y - two[0].y)
        .collect();
    assert!(
        (steps[0] - words[words.len() - 1].height).abs() < NEAR,
        "{steps:?}"
    );

    open(&mut app, "Lucía Fenwick");
    let under = |all: &[Node], one: &Node| {
        let gaps = all.iter().map(|above| one.y - above.y - above.height);
        gaps.filter(|gap| *gap > -1.0).fold(f64::MAX, f64::min)
    };
    let words = app.wait_until(WORDS, |all| all.len() > 5);
    let reactions = app.find(".reactions").unwrap();
    assert!(!reactions.is_empty());
    for one in &reactions {
        let gap = under(&words, one);
        assert!((gap - 3.6).abs() < NEAR, "{gap} {one:?}");
    }
    let quotes = app.find(".quote").unwrap();
    let names = app.find(NAME).unwrap();
    for quote in &quotes {
        let name = names.iter().find(|name| name.y > quote.y).unwrap();
        let gap = name.y - quote.y - quote.height;
        assert!((gap - 3.6).abs() < NEAR, "{gap} {quote:?}");
    }
}

#[test]
fn emoji_alone_are_large_and_nothing_else_is() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    for text in ["a plain line", "2024", "\u{2764}\u{fe0f}"] {
        arrives(&mut app, text);
    }
    let words = app.find(WORDS).unwrap();
    let [plain, digits, heart] = &words[words.len() - 3..] else {
        panic!("three came");
    };
    assert!((plain.height - digits.height).abs() < 0.1);
    assert!(heart.height > 1.8 * plain.height, "{plain:?} {heart:?}");
}

/// Every time beside a message is all there: in front of the words, and in the pane.
#[track_caller]
fn times_fit(arguments: &[&str], name: &str) {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, arguments);
    open(&mut app, "Priya Castellan");
    for text in ["one", "two", "three"] {
        arrives(&mut app, text);
    }
    let words = app.find(WORDS).unwrap().pop().unwrap();
    app.hover_on(&words).unwrap();
    picture(&mut app, name);
    let pane = app.wait_for(".sd-message-pane");
    let times = app.wait_until(TIME, |all| all.len() > 1);
    let widest = |all: &[Node]| all.iter().map(|time| time.width).fold(0.0, f64::max);
    assert!(widest(&times) > 20.0);
    for time in &times {
        assert!(
            time.x >= pane.x && time.x + time.width <= words.x - 2.0,
            "{time:?} {words:?}"
        );
    }
    assert!(
        texts(&times).iter().all(|time| time.ends_with('M')),
        "{times:?}"
    );
}

#[test]
fn a_time_of_twelve_hours_fits_beside_a_message() {
    times_fit(&["twelve-hours"], "twelve-hours.png");
}

#[test]
fn it_fits_at_the_largest_text_too() {
    times_fit(&["twelve-hours", "large-text"], "twelve-hours-large.png");
}

#[test]
fn a_message_on_its_way_has_a_clock_until_it_is_sent() {
    const PENDING: &str = ".message-row.data-pending .pending-mark";
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    app.happens(&json!({"what": "slow", "call": "send", "ms": 1500}));
    display.type_text("on its way").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(PENDING, |all| all.len() == 1 && all[0].width > 1.0);
    picture(&mut app, "pending.png");
    app.wait_until(".message-row.data-pending", <[Node]>::is_empty);
    assert_eq!(app.find(".pending-mark").unwrap(), []);
    app.wait_until(WORDS, ends_with("on its way"));
}
