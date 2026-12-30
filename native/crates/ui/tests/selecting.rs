//! Text selected over several messages, with the mouse.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{
    COMPOSER, PANE, WORDS, a_while, demo, demo_with, fill, item, open, picture, press, texts,
};
use snowdrop_journey::{App, Button, Display, Modifiers, Node};

const PRIYA: &str = "Priya Castellan";
const HER_CHAT: &str = "dm-priya";

/// The texts in view that say `filler` and a number.
fn fillers(app: &mut App<'_>) -> Vec<Node> {
    let pane = app.wait_for(PANE);
    let words = app.find(WORDS).unwrap().into_iter();
    let is_filler = |node: &Node| {
        node.text
            .as_deref()
            .is_some_and(|t| t.starts_with("filler"))
    };
    let is_seen = |node: &Node| node.y > pane.y && node.y + node.height < pane.y + pane.height;
    words.filter(|w| is_filler(w) && is_seen(w)).collect()
}

fn start(node: &Node) -> (f64, f64) {
    (node.x + 0.5, node.y + node.height / 2.0)
}

/// Drags within one message, which its label does by itself.
#[test]
fn a_part_of_one_message_can_be_seen_to_be_selected() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 2);
    let all = fillers(&mut app);
    let corner = (all[1].x + 1.0, all[1].y + 2.0);
    // The message looks different too once it was pressed.
    app.click_at(end(&all[1]), Button::Left).unwrap();
    app.hover(COMPOSER).unwrap();
    let before = app.colour(corner).unwrap();
    drag(&mut app, start(&all[1]), end(&all[1]));
    app.hover(COMPOSER).unwrap();
    picture(&mut app, "selecting-one.png");
    assert_ne!(app.colour(corner).unwrap(), before);
}

/// Far right of what it says, but in the same line.
fn end(node: &Node) -> (f64, f64) {
    (node.x + 300.0, node.y + node.height / 2.0)
}

fn drag(app: &mut App<'_>, from: (f64, f64), to: (f64, f64)) {
    app.hover_at(from).unwrap();
    app.display.press(Button::Left).unwrap();
    for part in [0.3, 0.6, 1.0] {
        let at = |from: f64, to: f64| from + (to - from) * part;
        app.hover_at((at(from.0, to.0), at(from.1, to.1))).unwrap();
    }
    app.display.release(Button::Left).unwrap();
}

/// What Ctrl+C takes, seen in the composer.
fn copied(app: &mut App<'_>) -> String {
    app.display.key('c', Modifiers::CTRL).unwrap();
    app.click(COMPOSER).unwrap();
    app.display.key('a', Modifiers::CTRL).unwrap();
    app.display.key('v', Modifiers::CTRL).unwrap();
    let field = app.wait_until(COMPOSER, |field| {
        field.iter().any(|field| field.text.as_deref() != Some(""))
    });
    field[0].text.clone().unwrap()
}

fn with_fillers(display: &Display, count: u32) -> App<'_> {
    let mut app = demo(display);
    open(&mut app, PRIYA);
    fill(&mut app, HER_CHAT, count);
    let last = format!("filler {count}");
    app.wait_until(WORDS, |all| texts(all).last() == Some(&last.as_str()));
    app
}

#[test]
fn text_is_copied_from_one_message_into_another() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 4);
    let all = fillers(&mut app);
    let [first, .., last] = &all[..] else {
        panic!("{all:?}")
    };
    drag(&mut app, start(first), end(last));
    picture(&mut app, "selecting.png");
    assert_eq!(copied(&mut app), "filler 1\nfiller 2\nfiller 3\nfiller 4");
}

#[test]
fn dragging_up_selects_the_same() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 4);
    let all = fillers(&mut app);
    drag(&mut app, end(&all[2]), start(&all[1]));
    assert_eq!(copied(&mut app), "filler 2\nfiller 3");
}

#[test]
fn it_says_who_wrote_what_and_when() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 2);
    app.click(COMPOSER).unwrap();
    display.type_text("mine\n").unwrap();
    app.wait_until(WORDS, |all| texts(all).last() == Some(&"mine"));
    let all = app.find(WORDS).unwrap();
    let [.., first, last] = &all[..] else {
        panic!("{all:?}")
    };
    drag(&mut app, start(first), end(last));
    let text = copied(&mut app);
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines[..2], ["filler 2", ""], "{text}");
    assert!(lines[2].starts_with("Juniper Hale, Today at "), "{text}");
    assert_eq!(lines[3..], ["mine"], "{text}");
}

#[test]
fn what_is_selected_can_be_seen_until_the_next_press() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 3);
    let all = fillers(&mut app);
    // Between two words, where nothing else is drawn.
    let between = |node: &Node| (node.x + 1.0, node.y + 2.0);
    let before = app.colour(between(&all[1])).unwrap();
    drag(&mut app, start(&all[0]), end(&all[2]));
    app.hover(COMPOSER).unwrap();
    let marked = app.colour(between(&all[1])).unwrap();
    assert_ne!(before, marked);
    app.click_at(start(&all[0]), Button::Left).unwrap();
    app.hover(COMPOSER).unwrap();
    app.wait_for_colour(between(&all[1]), before);
}

#[test]
fn a_click_with_shift_selects_from_the_last_one() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 4);
    let all = fillers(&mut app);
    app.click_at(start(&all[1]), Button::Left).unwrap();
    display.hold(Modifiers::SHIFT).unwrap();
    app.click_at(end(&all[3]), Button::Left).unwrap();
    // It begins in the same place each time.
    app.click_at(end(&all[2]), Button::Left).unwrap();
    display.hold(Modifiers::NONE).unwrap();
    assert_eq!(copied(&mut app), "filler 2\nfiller 3");
}

#[test]
fn the_word_a_double_click_took_stays_whole() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 3);
    let all = fillers(&mut app);
    let (x, y) = start(&all[1]);
    app.click_at((x + 12.0, y), Button::Left).unwrap();
    display.press(Button::Left).unwrap();
    app.hover_at(start(&all[0])).unwrap();
    display.release(Button::Left).unwrap();
    assert_eq!(copied(&mut app), "filler 1\nfiller");
}

#[test]
fn the_list_goes_on_under_a_pointer_that_left_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 120);
    let last = fillers(&mut app).pop().unwrap();
    let pane = app.wait_for(PANE);
    app.hover_at(end(&last)).unwrap();
    display.press(Button::Left).unwrap();
    // Rows are let go of on the way, also the one it began in.
    app.hover_at((last.x, pane.y + 100.0)).unwrap();
    app.hover_at((last.x, pane.y - 60.0)).unwrap();
    app.wait_until(WORDS, |all| texts(all).contains(&"filler 20"));
    // Back inside it stands still.
    app.hover_at((last.x + 0.5, pane.y + 200.0)).unwrap();
    a_while(&mut app);
    let seen = fillers(&mut app);
    display.release(Button::Left).unwrap();
    let text = copied(&mut app);
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.last(), Some(&"filler 120"));
    let from: usize = lines[0].trim_start_matches("filler ").parse().unwrap();
    assert!(texts(&seen).contains(&lines[0]), "{} in {seen:?}", lines[0]);
    let wanted: Vec<_> = (from..=120).map(|n| format!("filler {n}")).collect();
    let lines: Vec<_> = lines.iter().filter(|l| l.starts_with("filler")).collect();
    assert_eq!(lines, wanted.iter().collect::<Vec<_>>());
}

#[test]
fn what_is_hidden_is_in_no_copy_over_several_messages() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let tiles = app.wait_until(".rail-item.hue .tile", |tiles| !tiles.is_empty());
    app.click_on(&tiles[0], Button::Left).unwrap();
    app.wait_for(".space-name");
    app.wait_until(".sd-conversation-row .title", |all| {
        texts(all).contains(&"Orchard · Release Train")
    });
    open(&mut app, "Orchard · Release Train");
    common::without_members(&mut app);
    let covered = app.wait_for(".covered");
    let words = app.find(WORDS).unwrap();
    let above = words.iter().rfind(|w| w.y + w.height < covered.y).unwrap();
    let below = words.iter().find(|w| w.y > covered.y).unwrap();
    drag(&mut app, start(above), end(below));
    picture(&mut app, "selecting-hidden.png");
    let text = copied(&mut app);
    assert!(text.contains("done "), "{text}");
    assert!(
        !text.contains("snacks") && !text.contains('\u{fffc}'),
        "{text}"
    );
}

#[test]
fn a_message_that_arrives_leaves_the_selection_alone() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 3);
    let all = fillers(&mut app);
    drag(&mut app, start(&all[0]), end(&all[1]));
    fill(&mut app, HER_CHAT, 2);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&"filler 2"));
    assert_eq!(copied(&mut app), "filler 1\nfiller 2");
}

#[test]
fn a_picture_or_a_button_is_pressed_and_not_selected_from() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["files"]);
    open(&mut app, "Lucía Fenwick");
    let pane = app.wait_for(PANE);
    let is_seen = |node: &Node| node.y > pane.y && node.y + node.height < pane.y + pane.height;
    let pictures = app.wait_until(".opens-attachment", |all| all.iter().any(is_seen));
    let button = pictures.into_iter().rfind(is_seen).unwrap();
    app.hover_on(&button).unwrap();
    display.press(Button::Left).unwrap();
    app.hover_at((pane.x + pane.width - 60.0, pane.y + pane.height - 40.0))
        .unwrap();
    display.release(Button::Left).unwrap();
    app.click(COMPOSER).unwrap();
    app.display.key('c', Modifiers::CTRL).unwrap();
    app.display.key('v', Modifiers::CTRL).unwrap();
    a_while(&mut app);
    assert_eq!(app.wait_for(COMPOSER).text.as_deref(), Some(""));
}

#[test]
fn a_link_that_is_selected_from_is_not_followed() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["link"]);
    open(&mut app, "Lucía Fenwick");
    let link = app.wait_for(".sd-message-body .link");
    let words = app.find(WORDS).unwrap();
    let above = words.iter().rfind(|w| w.y + w.height < link.y).unwrap();
    drag(&mut app, link.middle(), start(above));
    a_while(&mut app);
    assert!(app.find(".toast").unwrap().is_empty());
    let text = copied(&mut app);
    assert!(text.starts_with(above.text.as_deref().unwrap()), "{text}");
    assert!(text.contains("https://exa"), "{text}");
}

#[test]
fn a_selection_ends_with_the_message_it_ends_in() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = with_fillers(&display, 3);
    let all = fillers(&mut app);
    let corner = (all[0].x + 1.0, all[0].y + 2.0);
    let before = app.colour(corner).unwrap();
    drag(&mut app, start(&all[0]), end(&all[2]));
    app.hover(COMPOSER).unwrap();
    assert_ne!(app.colour(corner).unwrap(), before);
    app.click_on(&all[2], Button::Right).unwrap();
    let delete = item(&mut app, "Delete for me");
    app.click_on(&delete, Button::Left).unwrap();
    press(&mut app, ".modal .button", "Delete for me");
    app.wait_until(WORDS, |all| !texts(all).contains(&"filler 3"));
    app.hover(COMPOSER).unwrap();
    app.wait_for_colour(corner, before);
}

#[test]
fn what_happened_in_the_chat_is_copied_with_the_messages_around_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    open(&mut app, "Annika Moreau");
    fill(&mut app, "dm-annika", 1);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&"filler"));
    let event = app.wait_until(".system-text", |all| !all.is_empty());
    let event = event.last().unwrap();
    let words = app.find(WORDS).unwrap();
    let above = words.iter().rfind(|w| w.y + w.height < event.y).unwrap();
    drag(&mut app, start(above), end(words.last().unwrap()));
    picture(&mut app, "selecting-event.png");
    let text = copied(&mut app);
    let says = event.text.as_deref().unwrap();
    assert!(text.lines().any(|line| line == says), "{says:?} in {text}");
}

#[test]
fn in_the_boxed_layout_it_goes_over_the_columns() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo_with(&display, &["tui"]);
    open(&mut app, PRIYA);
    fill(&mut app, HER_CHAT, 3);
    app.wait_until(WORDS, |all| texts(all).last() == Some(&"filler 3"));
    let all = fillers(&mut app);
    drag(&mut app, start(&all[0]), end(&all[2]));
    picture(&mut app, "selecting-boxed.png");
    assert_eq!(copied(&mut app), "filler 1\nfiller 2\nfiller 3");
}
