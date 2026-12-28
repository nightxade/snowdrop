//! What there is to do before there are chats, and the strips that say what the app is on.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{ROW, nth, picture, start, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

fn titled(app: &mut App<'_>, title: &str) {
    app.wait_until(".first-title", |all| texts(all) == [title]);
}

fn press(app: &mut App<'_>, selector: &str, label: &str) {
    let of = |all: &[Node]| {
        let found = all.iter().find(|one| one.text.as_deref() == Some(label));
        found.cloned()
    };
    let all = app.wait_until(selector, |all| of(all).is_some());
    app.click_on(&of(&all).unwrap(), Button::Left).unwrap();
}

#[test]
fn the_user_chooses_what_to_connect_to() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = start(&display, &["welcome"]);
    app.wait_until(".welcome-choice", nth(0, |one| one.focused));
    picture(&mut app, "setup-welcome.png");
    // Keys for the chats mean nothing yet.
    display.key('n', Modifiers::CTRL).unwrap();
    press(
        &mut app,
        ".welcome-demo .",
        "Not ready to link? Try the demo first",
    );
    app.wait_for(".demo-ready");
    app.wait_for(".sd-demo-banner");
    assert!(app.find(".modal").unwrap().is_empty());
    assert!(app.find(".welcome-choice").unwrap().is_empty());
}

#[test]
fn the_way_out_of_the_demo_leads_to_the_account() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = common::demo_with(&display, &["signal-cli"]);
    picture(&mut app, "setup-demo-banner.png");
    press(
        &mut app,
        ".sd-demo-banner .button .",
        "Use your Signal account",
    );
    app.wait_for(".demo-tidy");
    app.wait_until(".welcome-choice", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".demo-ready");
    assert!(app.find(".sd-demo-banner").unwrap().is_empty());
}

#[test]
fn a_phone_links_this_computer() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = start(&display, &["unlinked"]);
    titled(&mut app, "Link Snowdrop to your phone");
    app.wait_until(".first-form .field .", nth(0, |one| one.focused));
    picture(&mut app, "setup-link.png");
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("Desk").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".link-code .qr");
    app.wait_until(".link-name .", |all| {
        texts(all).contains(&"Linking as Desk.")
    });
    picture(&mut app, "setup-code.png");

    press(&mut app, ".link-name .", "Change name");
    app.wait_until(".first-form .field .", nth(0, |one| one.focused));
    assert!(app.find(".link-code .qr").unwrap().is_empty());
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".link-code .qr");
    // Nobody scans it.
    display.key(Key::F8, Modifiers::NONE).unwrap();
    app.wait_until(".link-placeholder .", |all| {
        texts(all).contains(&"Code expired")
    });
    app.wait_until(".first-form .button", nth(0, |one| one.focused));
    picture(&mut app, "setup-expired.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".link-code .qr");
    display.key(Key::F7, Modifiers::NONE).unwrap();
    app.wait_for(".demo-ready");
    app.wait_until(ROW, |rows| !rows.is_empty());
}

#[test]
fn a_narrow_window_has_the_code_above() {
    let display = Display::start(420, 800).unwrap();
    let mut app = start(&display, &["unlinked"]);
    titled(&mut app, "Link Snowdrop to your phone");
    app.wait_for(".link-side");
    let (code, side) = (
        app.find(".link-code").unwrap(),
        app.find(".link-side").unwrap(),
    );
    assert!(side[0].y >= code[0].y + code[0].height);
    picture(&mut app, "setup-narrow.png");
}

#[test]
fn signal_cli_is_fetched_first() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = start(&display, &["missing"]);
    titled(&mut app, "Get signal-cli");
    app.wait_until(".first-actions .button", nth(0, |one| one.focused));
    picture(&mut app, "setup-download.png");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    titled(&mut app, "Link Snowdrop to your phone");
}

#[test]
fn a_signal_cli_that_is_not_there_can_be_named() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = start(&display, &["misplaced"]);
    titled(&mut app, "signal-cli isn’t available");
    app.wait_until(".first-form .field .", nth(0, |one| one.focused));
    display.type_text("signal-cli").unwrap();
    assert!(app.find(".first-form .hint").unwrap().is_empty());
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".first-form .hint", |all| {
        texts(all) == ["Enter the full path, starting with /."]
    });
    picture(&mut app, "setup-missing.png");
    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("/usr/bin/signal-cli").unwrap();
    app.wait_until(".first-form .hint", <[Node]>::is_empty);
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".demo-tidy");
}

#[test]
fn an_account_is_named_or_another_way_is_taken() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = start(&display, &["nameless"]);
    titled(&mut app, "Which account is this?");
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".first-form .hint", |all| {
        texts(all) == ["Enter the phone number the daemon was started with."]
    });
    picture(&mut app, "setup-account.png");
    press(&mut app, ".first-back .", "Use the demo or another daemon");
    app.wait_until(".welcome-choice", nth(0, |one| one.focused));
    press(
        &mut app,
        ".welcome-demo .",
        "Not ready to link? Try the demo first",
    );
    app.wait_for(".demo-tidy");
    app.wait_for(".demo-ready");
    app.wait_for(".sd-demo-banner");
}

/// How many are kept beyond the edge of the view is the list's business.
fn in_view(words: &[Node]) -> Vec<Node> {
    let is_in = |node: &&Node| node.y > 120.0;
    words.iter().filter(is_in).cloned().collect()
}

#[test]
fn a_computer_that_was_removed_is_linked_again() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = start(&display, &["removed"]);
    app.wait_until(ROW, |rows| !rows.is_empty());
    common::open(&mut app, "Priya Castellan");
    let before = app.wait_until(common::WORDS, |all| all.len() > 3);
    app.wait_until(".sd-connection-banner .", |all| {
        texts(all).contains(
            &"Signal no longer accepts this computer. Your messages stay on this computer.",
        )
    });
    picture(&mut app, "setup-removed.png");
    press(
        &mut app,
        ".sd-connection-banner .banner-act .",
        "Link again",
    );
    titled(&mut app, "Link Snowdrop again");
    press(&mut app, ".first-back .", "Cancel");
    app.wait_until(".first-title", <[Node]>::is_empty);

    press(
        &mut app,
        ".sd-connection-banner .banner-act .",
        "Link again",
    );
    titled(&mut app, "Link Snowdrop again");
    app.wait_until(".first-form .field .", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".link-code .qr");
    // It is another phone.
    display.key(Key::F8, Modifiers::NONE).unwrap();
    app.wait_until(".link-side .button .", |all| {
        texts(all).contains(&"Sign out first…")
    });
    picture(&mut app, "setup-other.png");
    press(&mut app, ".link-side .button .", "Get a new code");
    app.wait_for(".link-code .qr");
    display.key(Key::F7, Modifiers::NONE).unwrap();
    app.wait_until(".first-title", <[Node]>::is_empty);
    app.wait_until(".sd-connection-banner", <[Node]>::is_empty);
    // With the messages that were there.
    app.wait_until(common::WORDS, |all| {
        texts(&in_view(all)) == texts(&in_view(&before))
    });
}

#[test]
fn signing_out_is_offered_for_another_account() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = start(&display, &["removed", "encrypted"]);
    press(
        &mut app,
        ".sd-connection-banner .banner-act .",
        "Link again",
    );
    titled(&mut app, "Link Snowdrop again");
    app.wait_until(".first-form .field .", nth(0, |one| one.focused));
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_for(".link-code .qr");
    display.key(Key::F8, Modifiers::NONE).unwrap();
    press(&mut app, ".link-side .button .", "Sign out first…");
    app.wait_for(".modal");
    assert!(app.find(".first-title").unwrap().is_empty());
}

#[test]
fn a_lost_connection_is_told_and_tried_again() {
    let display = Display::start(1100, 800).unwrap();
    let mut app = common::demo_with(&display, &["offline"]);
    app.wait_until(".sd-connection-banner .", |all| {
        texts(all)
            .iter()
            .any(|text| text.starts_with("You're offline."))
    });
    picture(&mut app, "setup-offline.png");
    press(&mut app, ".sd-connection-banner .banner-act .", "Retry");
    app.wait_until(".sd-connection-banner", <[Node]>::is_empty);
}
