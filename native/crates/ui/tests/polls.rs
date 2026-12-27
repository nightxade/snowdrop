//! A poll in the chat, in the demo, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo_with, enter_message, nth, open, picture, tab_to, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers};

const CHOICE: &str = ".poll-choice";

fn started(display: &Display) -> App<'_> {
    let mut app = demo_with(display, &["poll"]);
    open(&mut app, "Book Nook");
    app.wait_until(CHOICE, |choices| choices.len() == 3);
    app
}

/// Waits until this many chose each, and the user what is `own`.
fn stands(app: &mut App<'_>, counts: [&str; 3], own: Option<usize>) {
    app.wait_until(".poll-count", |now| texts(now) == counts);
    app.wait_until(CHOICE, |choices| {
        let is_chosen = |at: usize| choices[at].classes.iter().any(|c| c == "data-checked");
        choices.len() == 3 && (0..3).all(|at| is_chosen(at) == (own == Some(at)))
    });
}

#[test]
fn a_vote_moves_and_is_taken_back() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = started(&display);
    stands(&mut app, ["1", "1", "0"], None);
    let choices = app.find(CHOICE).unwrap();
    app.click_on(&choices[1], Button::Left).unwrap();
    stands(&mut app, ["1", "2", "0"], Some(1));
    picture(&mut app, "poll.png");
    app.click_on(&choices[2], Button::Left).unwrap();
    stands(&mut app, ["1", "1", "1"], Some(2));
    app.click_on(&choices[2], Button::Left).unwrap();
    stands(&mut app, ["1", "1", "0"], None);
}

#[test]
fn the_keyboard_votes_and_stays_where_it_is() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = started(&display);
    app.click(".poll-question").unwrap();
    app.wait_until(".message-row.data-current", |rows| {
        rows.iter().any(|row| row.focused)
    });
    enter_message(&mut app);
    let on = |app: &mut App<'_>, wanted: usize| {
        tab_to(app, CHOICE, |choices| choices[wanted].focused);
    };
    on(&mut app, 0);
    display.type_text(" ").unwrap();
    stands(&mut app, ["2", "1", "0"], Some(0));
    assert!(app.find(CHOICE).unwrap()[0].focused);
    on(&mut app, 1);
    display.type_text(" ").unwrap();
    stands(&mut app, ["1", "2", "0"], Some(1));
    assert!(app.find(CHOICE).unwrap()[1].focused);
}

#[test]
fn its_author_sees_who_voted_and_ends_it() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = started(&display);
    let choices = app.find(CHOICE).unwrap();
    app.click_on(&choices[1], Button::Left).unwrap();
    stands(&mut app, ["1", "2", "0"], Some(1));
    app.click(".poll-footer .button").unwrap();
    app.wait_until(".modal-header .title", |title| {
        texts(title) == ["Poll details"]
    });
    let voters = app.wait_until(".poll-votes .person-name", |names| names.len() == 3);
    assert_eq!(voters[2].text.as_deref(), Some("You"));
    assert_eq!(app.find(".poll-leads").unwrap().len(), 1);
    picture(&mut app, "poll-votes.png");
    app.click(".modal-footer .danger").unwrap();
    app.wait_until(".modal-header .title", |title| texts(title) == ["End poll"]);
    app.click(".modal-footer .danger").unwrap();
    app.wait_until(".modal", <[_]>::is_empty);
    app.wait_until(CHOICE, <[_]>::is_empty);
    app.wait_until(".poll-status", |status| {
        texts(status) == ["Poll · Final results"]
    });
    let voted = app.wait_for(".poll-voted");
    assert!((voted.width - voted.height).abs() < 0.5);
    picture(&mut app, "poll-over.png");
}

#[test]
fn tab_goes_past_a_poll() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = started(&display);
    app.click(".poll-question").unwrap();
    app.wait_until(".message-row.data-current", |rows| {
        rows.iter().any(|row| row.focused)
    });
    display.key(Key::TAB, Modifiers::NONE).unwrap();
    app.wait_until(".sd-composer .composer-text", nth(0, |one| one.focused));
}
