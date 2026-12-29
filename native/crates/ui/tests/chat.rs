//! The open chat of the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{COMPOSER, ROW, demo, demo_with, item, nth, open, picture, texts, without_members};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const MESSAGE: &str = ".message-row";
/// Where the name of a new space goes.
const NAME: &str = ".space-top .input";

/// Opens a chat of a space, by the place of the space on the rail.
fn open_in_space(app: &mut App<'_>, space: usize, title: &str) {
    let tiles = app.find(".rail-item.hue .tile").unwrap();
    app.click_on(&tiles[space], Button::Left).unwrap();
    app.wait_for(".space-name");
    app.wait_until(".sd-conversation-row .title", |titles| {
        texts(titles).contains(&title)
    });
    open(app, title);
    app.wait_until(MESSAGE, |rows| !rows.is_empty());
}

/// The texts in the chat, as they are drawn: something stands in for what is hidden.
fn bodies(app: &mut App<'_>) -> Vec<String> {
    let bodies = app.find(".sd-message-body").unwrap();
    assert!(!bodies.is_empty());
    let labels = app.find(".sd-message-body .words").unwrap();
    texts(&labels).into_iter().map(str::to_owned).collect()
}

fn body(app: &mut App<'_>, part: &str) -> Node {
    let labels = app.wait_until(".sd-message-body .words", |labels| {
        texts(labels).iter().any(|text| text.contains(part))
    });
    let has = |node: &Node| node.text.as_deref().is_some_and(|text| text.contains(part));
    labels.into_iter().find(has).unwrap()
}

#[test]
fn a_chat_shows_its_messages_from_the_newest() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    let rows = app.wait_until(MESSAGE, |rows| rows.len() > 5);
    let pane = app.wait_for(".sd-message-pane");
    let last = rows.last().unwrap();
    let end = pane.y + pane.height;
    // 24 px at nine tenths, which is what 100% is drawn at.
    assert!((end - last.y - last.height - 21.6).abs() <= 1.0, "{last:?}");
    // All text begins at the same place, below a name or not.
    let names = app.find(".message-name-text").unwrap();
    let words = app.find(".sd-message-body .words").unwrap();
    assert!(names.len() > 2 && words.len() > names.len());
    for text in names.iter().chain(&words) {
        assert!((text.x - names[0].x).abs() < 0.1, "{text:?}");
    }
    picture(&mut app, "chat.png");
}

#[test]
fn a_spoiler_is_uncovered_by_a_click_and_nothing_moves() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open_in_space(&mut app, 2, "Nan's Recipe Box");
    // It is above what is on show at first.
    display.move_pointer(700, 400).unwrap();
    display.scroll(-6).unwrap();
    app.wait_until(".covered", |covered| {
        covered.first().is_some_and(|covered| covered.y > 100.0)
    });
    let hidden = body(&mut app, "Plum crumble");
    assert!(!hidden.text.as_deref().unwrap().contains("orange"));
    let covered = app.find(".covered").unwrap();
    app.click_on(&covered[0], Button::Left).unwrap();
    let shown = body(&mut app, "splash of orange juice");
    assert!((shown.height - hidden.height).abs() < 0.1);
    picture(&mut app, "spoiler.png");
}

#[test]
fn a_selection_is_copied_without_what_is_hidden() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open_in_space(&mut app, 0, "Orchard · Release Train");
    without_members(&mut app);
    body(&mut app, "you are on the smoke tests");
    let covered = app.wait_for(".covered");
    #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
    let (hidden, width, y) = (
        covered.x as i32,
        covered.width as i32,
        (covered.y + covered.height / 2.0) as i32,
    );
    display.move_pointer(hidden - 60, y).unwrap();
    display.press(Button::Left).unwrap();
    for x in [hidden - 20, hidden + width / 2, hidden + width + 20] {
        display.move_pointer(x, y).unwrap();
    }
    display.release(Button::Left).unwrap();
    display.key('c', Modifiers::CTRL).unwrap();
    // Into the name of a new space, to see it.
    let tiles = app.find(".rail-item .tile").unwrap();
    app.click_on(tiles.last().unwrap(), Button::Left).unwrap();
    app.wait_until(NAME, |name| name.iter().any(|name| name.focused));
    display.key('v', Modifiers::CTRL).unwrap();
    app.wait_until(
        NAME,
        nth(0, |one| {
            one.text.as_deref().is_some_and(|text| {
                text.contains("done ") && !text.contains("snacks") && !text.contains('\u{fffc}')
            })
        }),
    );
}

#[test]
fn a_link_is_followed_by_a_click() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["link"]);
    open(&mut app, "Lucía Fenwick");
    body(&mut app, "All of it is at");
    let link = app.wait_for(".sd-message-body .link");
    app.hover_on(&link).unwrap();
    picture(&mut app, "link.png");
    app.click_on(&link, Button::Left).unwrap();
    app.wait_until(".toast .title", |toasts| {
        texts(toasts) == ["Opened https://example.com/route"]
    });
    // It stays for as long as the keyboard is on it.
    common::tab_to(&mut app, ".toast", common::focused);
}

#[test]
fn a_quote_leads_to_the_message_it_is_of() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    app.wait_until(MESSAGE, |rows| rows.len() > 5);
    let quotes = app.find(".quote-button").unwrap();
    let pane = app.wait_for(".sd-message-pane");
    let quote = quotes.iter().find(|quote| quote.y > pane.y).unwrap();
    app.click_on(quote, Button::Left).unwrap();
    let there = app.wait_for(".data-flash");
    // The list glides there.
    app.wait_until(".message-item", |all| {
        let one = all.iter().find(|one| one.id == there.id);
        one.is_some_and(|one| one.y >= pane.y && one.y + one.height <= pane.y + pane.height)
    });
    picture(&mut app, "quoted.png");
    // It stands out only for a moment.
    app.wait_until(".data-flash", <[Node]>::is_empty);
}

#[test]
fn a_chat_that_was_read_long_ago_opens_where_the_new_messages_begin() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["behind"]);
    let is_unread = |row: &Node| row.classes.iter().any(|c| c == "data-unread");
    app.wait_until(ROW, nth(0, is_unread));
    open(&mut app, "Lucía Fenwick");
    // Its own space above it belongs to it.
    let divider = app.wait_for(".sd-new-divider");
    let pane = app.wait_for(".sd-message-pane");
    assert!(
        (divider.y - 8.0 - pane.y - 48.0).abs() <= 1.0,
        "{divider:?}"
    );
    // The end was not seen, so nothing is read until it is.
    assert!(is_unread(&app.find(ROW).unwrap()[0]));
    app.hover_on(&pane).unwrap();
    display.scroll(200).unwrap();
    picture(&mut app, "behind.png");
    app.wait_until(ROW, nth(0, |row| !is_unread(row)));
}

#[test]
fn older_messages_come_while_the_reader_goes_up() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open_in_space(&mut app, 0, "Orchard · Engineering");
    app.hover(".sd-message-pane").unwrap();
    for _ in 0..100 {
        display.scroll(-8).unwrap();
        if bodies(&mut app)
            .iter()
            .any(|text| text.contains("socket.on("))
        {
            break;
        }
    }
    // It is made before it is in sight.
    app.scroll_until(-2, ".code-block", |all| {
        all.first().is_some_and(|block| block.y > 100.0)
    });
    let block = app.wait_for(".code-block");
    assert!(block.height > 60.0, "{block:?}");
    app.click_on(&block, Button::Left).unwrap();
    display.key(Key::HOME, Modifiers::NONE).unwrap();
    picture(&mut app, "code.png");
}

#[test]
fn a_message_that_did_not_go_out_can_be_dropped() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["refused"]);
    open(&mut app, "Annika Moreau");
    body(&mut app, "Are you coming?");
    let actions = app.wait_until(".note-action", |actions| !actions.is_empty());
    picture(&mut app, "failed.png");
    // Review, retry, delete.
    assert_eq!(actions.len(), 3);
    app.click_on(&actions[2], Button::Left).unwrap();
    app.wait_until(".sd-message-body .words", |labels| {
        !texts(labels).contains(&"Are you coming?")
    });
}

#[test]
fn what_is_drawn_behind_the_text_stays_behind_it_when_zoomed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open_in_space(&mut app, 0, "Orchard · Release Train");
    let covered = app
        .wait_until(".covered", |parts| !parts.is_empty())
        .remove(0);
    display.key('=', Modifiers::CTRL).unwrap();
    display.key('=', Modifiers::CTRL).unwrap();
    let zoomed = app.wait_until(".covered", |c| {
        !c.is_empty() && c[0].height > covered.height
    });
    let text = body(&mut app, "you are on the smoke tests");
    for part in &zoomed {
        assert!(part.y >= text.y - 1.0, "{part:?} {text:?}");
        assert!(part.y + part.height <= text.y + text.height + 1.0);
        assert!(part.x + part.width <= text.x + text.width + 1.0);
    }
    picture(&mut app, "zoomed.png");
}

#[test]
fn the_way_to_the_latest_shows_far_from_it() {
    const PILL: &str = ".sd-jump-to-present";
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    picture(&mut app, "nothing-open.png");
    open(&mut app, "Lucía Fenwick");
    app.wait_until(MESSAGE, |rows| rows.len() > 5);
    assert!(app.find(PILL).unwrap().is_empty());
    app.hover(".sd-message-pane").unwrap();
    display.scroll(-20).unwrap();
    app.wait_for(PILL);
    picture(&mut app, "latest.png");
    app.click(PILL).unwrap();
    app.wait_until(PILL, <[Node]>::is_empty);
    app.wait_until(".sd-message-body .words", |labels| {
        texts(labels).contains(&"no rush at all")
    });
}

#[test]
fn a_chat_begins_with_who_it_is_with() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    app.wait_until(MESSAGE, |rows| rows.len() > 5);
    app.hover(".sd-message-pane").unwrap();
    for _ in 0..200 {
        display.scroll(-10).unwrap();
        if !app.find(".sd-conversation-intro").unwrap().is_empty() {
            break;
        }
    }
    let title = app.wait_for(".intro-title");
    assert_eq!(title.text.as_deref(), Some("Lucía Fenwick"));
    picture(&mut app, "intro.png");
}

#[test]
fn the_news_above_can_be_gone_to() {
    const BAR: &str = ".sd-new-messages-bar";
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["behind"]);
    open(&mut app, "Lucía Fenwick");
    app.wait_for(".sd-new-divider");
    assert!(app.find(BAR).unwrap().is_empty());
    // Past where they begin.
    app.hover(".sd-message-pane").unwrap();
    display.scroll(6).unwrap();
    let bar = app.wait_for(BAR);
    picture(&mut app, "news.png");
    app.click(".bar-jump").unwrap();
    app.wait_until(BAR, <[Node]>::is_empty);
    let divider = app.wait_for(".sd-new-divider");
    assert!(divider.y > bar.y && divider.y < 200.0, "{divider:?}");
    // By key to the end.
    app.click(".sd-message-pane").unwrap();
    display.key(Key::PAGE_DOWN, Modifiers::SHIFT).unwrap();
    app.wait_until(".sd-new-divider", <[Node]>::is_empty);
}

#[test]
fn a_chat_marked_as_unread_stays_so_until_something_is_done_in_it() {
    const MARKED: &str = ".sd-conversation-row.data-selected.data-unread";
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Lucía Fenwick");
    app.wait_until(MESSAGE, |rows| rows.len() > 5);
    let mark = |app: &mut App<'_>| {
        app.wait_until(MARKED, <[Node]>::is_empty);
        let row = app.wait_for(".sd-conversation-row.data-selected");
        app.click_on(&row, Button::Right).unwrap();
        let unread = item(app, "Mark as unread");
        app.click_on(&unread, Button::Left).unwrap();
        app.wait_for(MARKED);
    };
    mark(&mut app);
    // To go over it is nothing.
    app.hover(".sd-message-pane").unwrap();
    app.wait_for(MARKED);
    display.scroll(-1).unwrap();
    app.wait_until(MARKED, <[Node]>::is_empty);
    mark(&mut app);
    app.click(".sd-message-pane").unwrap();
    app.wait_until(MARKED, <[Node]>::is_empty);
}

#[test]
fn one_message_at_a_time_stands_out() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    open(&mut app, "Priya Castellan");
    for text in ["alpha", "bravo"] {
        app.happens(&json!({"what": "message", "chat": "dm-priya", "text": text}));
    }
    for text in ["alpha", "bravo"] {
        let words = body(&mut app, text);
        app.click_on(&words, Button::Left).unwrap();
        app.wait_until(".message-row.data-current", |all| {
            all.iter().any(|row| row.focused)
        });
        display.key('r', Modifiers::NONE).unwrap();
        app.wait_until(COMPOSER, |field| field.len() == 1 && field[0].focused);
        display.type_text(&format!("to {text}")).unwrap();
        display.key(Key::ENTER, Modifiers::NONE).unwrap();
        body(&mut app, &format!("to {text}"));
    }
    app.wait_until(".message-row.data-pending", <[Node]>::is_empty);
    let stands_out = |app: &mut App<'_>, words: &Node| {
        app.wait_until(".data-flash", |rows| {
            rows.len() == 1 && (rows[0].y..rows[0].y + rows[0].height).contains(&words.y)
        });
    };
    let (alpha, bravo) = (body(&mut app, "alpha"), body(&mut app, "bravo"));
    for (from_end, answered) in [(1, bravo), (2, alpha)] {
        // The jump may have made them anew.
        let quotes = app.find(".quote-button").unwrap();
        let quote = &quotes[quotes.len() - from_end];
        app.click_on(quote, Button::Left).unwrap();
        stands_out(&mut app, &answered);
    }
}

/// It may be pressed just as the message is read.
#[test]
fn a_quote_stays_while_its_message_is_received_and_read() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["keys"]);
    open(&mut app, "Priya Castellan");
    app.happens(&json!({"what": "message", "chat": "dm-priya", "text": "alpha"}));
    let words = body(&mut app, "alpha");
    app.click_on(&words, Button::Left).unwrap();
    app.wait_until(".message-row.data-current", |all| {
        all.iter().any(|row| row.focused)
    });
    display.key('r', Modifiers::NONE).unwrap();
    app.wait_until(COMPOSER, |field| field.len() == 1 && field[0].focused);
    display.type_text("to alpha").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    body(&mut app, "to alpha");
    let last = |app: &mut App<'_>| app.find(".quote-button").unwrap().pop().unwrap().id;
    let before = last(&mut app);
    app.wait_until(".sd-message-status", |marks| {
        let read = "data-status-read".to_owned();
        marks
            .last()
            .is_some_and(|mark| mark.classes.contains(&read))
    });
    assert_eq!(last(&mut app), before);
}

#[test]
fn a_chat_marked_unread_is_read_when_it_is_opened_again() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Priya Castellan");
    let is_marked = |app: &mut App<'_>, marked: bool| {
        app.wait_until(".sd-conversation-row.data-unread .title", |all| {
            texts(all).contains(&"Priya Castellan") == marked
        });
    };
    let row = common::row(&mut app, "Priya Castellan");
    app.click_on(&row, Button::Right).unwrap();
    let entry = common::item(&mut app, "Mark as unread");
    app.click_on(&entry, Button::Left).unwrap();
    is_marked(&mut app, true);
    open(&mut app, "Ines Okafor");
    is_marked(&mut app, true);
    open(&mut app, "Priya Castellan");
    is_marked(&mut app, false);
}
