//! The program from its first start to its end, with everything in it real but signal-cli and the
//! desktop.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use common::{
    Computer, ROW, TITLE, press, protect, set_passphrase, texts, titled, unlock, use_account,
};
use snowdrop_journey::{App, Modifiers, Node};

#[track_caller]
fn is_away(app: &mut App<'_>) {
    app.wait_until(".sd-app", <[Node]>::is_empty);
}

#[test]
fn what_the_user_set_up_is_there_at_the_next_start() {
    let computer = Computer::new();
    let mut app = computer.start(&[]);
    protect(&mut app);
    use_account(&mut app);
    app.click(ROW).unwrap();
    app.wait_until(".message-row .words", |all| {
        texts(all) == ["fake message 1", "fake message 2"]
    });
    press(&mut app, ".request-actions .button .", "Accept");
    app.click(".composer-text").unwrap();
    app.wait_until(".composer-text", |all| all.iter().any(|one| one.focused));
    computer.display.type_text("not sent yet").unwrap();
    app.wait_until(".composer-text", |all| texts(all) == ["not sent yet"]);
    // Just typed: it is stored on the way out.
    computer.desktop().choose("Quit Snowdrop");
    assert!(app.ended().success());

    // Nothing of it can be read on the disk.
    for file in ["records.db", "messages.db"] {
        let bytes = std::fs::read(computer.kept().join(file)).unwrap();
        for word in ["fake message", "Fake Friend", "not sent yet"] {
            let found = bytes
                .windows(word.len())
                .any(|part| part == word.as_bytes());
            assert!(!found, "{word:?} is in {file}");
        }
    }

    let mut app = computer.start(&[]);
    unlock(&mut app);
    app.wait_until(ROW, |rows| rows.len() == 1);
    app.click(ROW).unwrap();
    app.wait_until(".composer-text", |all| texts(all) == ["not sent yet"]);
}

#[test]
fn the_icon_says_how_many_are_unread() {
    let computer = Computer::new();
    let mut app = computer.start(&[]);
    protect(&mut app);
    use_account(&mut app);
    computer.desktop().click_icon();
    computer
        .desktop()
        .wait_until_icon_says("Snowdrop — 2 unread");
    computer.desktop().choose("Mark all as read");
    computer.desktop().wait_until_icon_says("Snowdrop");
}

#[test]
fn closing_the_window_leaves_the_program_in_the_tray() {
    let computer = Computer::new();
    let mut app = computer.start(&[]);
    protect(&mut app);
    use_account(&mut app);
    // A click on the icon takes the window away, and one more brings it back.
    computer.desktop().click_icon();
    is_away(&mut app);
    computer.desktop().click_icon();
    app.wait_until(ROW, |rows| rows.len() == 1);
    app.close();
    is_away(&mut app);
    // So does starting it once more.
    assert!(computer.start_again(&[]).success());
    app.wait_until(ROW, |rows| rows.len() == 1);
    // In safe mode it opens anew.
    assert!(computer.start_again(&["--safe"]).success());
    app.wait_until(".toast .title", |all| {
        texts(all).iter().any(|text| text.starts_with("Safe mode"))
    });
    computer.desktop().choose("Quit Snowdrop");
    assert!(app.ended().success());
}

#[test]
fn erasing_everything_leads_back_to_the_first_start() {
    let computer = Computer::new();
    let mut app = computer.start(&[]);
    protect(&mut app);
    use_account(&mut app);
    computer.display.key(',', Modifiers::CTRL).unwrap();
    press(&mut app, ".settings-item .", "Privacy & security");
    press(&mut app, ".setting-section .button .", "Erase…");
    app.wait_until(".modal .field .", |all| all.iter().any(|one| one.focused));
    computer.display.type_text("ERASE").unwrap();
    app.wait_until(".modal-footer .button", |all| all.iter().all(|b| b.enabled));
    press(&mut app, ".modal .button .", "Erase and restart");
    app.started_again().unwrap();
    titled(&mut app, "Protect your data");
    for file in ["keys.json", "records.db", "messages.db"] {
        assert!(!computer.kept().join(file).exists(), "{file} is left");
    }
}

#[test]
fn it_starts_in_the_tray_when_there_is_one() {
    let computer = Computer::new();
    let mut app = computer.start_unseen(&["--start-in-tray"]);
    computer.desktop().wait_until_icon_says("Snowdrop");
    // The window is made, and nobody sees it.
    assert!(app.find(TITLE).unwrap().is_empty());
    computer.desktop().choose("Show Snowdrop");
    titled(&mut app, "Protect your data");
}

/// The bar of a desktop can start after it, when the user logs in.
#[test]
fn it_starts_in_a_tray_that_comes_a_little_later() {
    let mut computer = Computer::without_a_desktop();
    computer.set("SNOWDROP_TRAY_COMES", Path::new("later"));
    let mut app = computer.start_unseen(&["--start-in-tray"]);
    assert!(app.find(TITLE).unwrap().is_empty());
    let desktop = computer.start_desktop();
    desktop.wait_until_icon_says("Snowdrop");
    // Several looks for a tray later it is still content with this one.
    sleep(Duration::from_secs(1));
    assert!(app.find(TITLE).unwrap().is_empty());
    desktop.choose("Show Snowdrop");
    titled(&mut app, "Protect your data");
}

#[test]
fn without_a_tray_the_window_is_all_there_is() {
    let computer = Computer::without_a_desktop();
    let mut app = computer.start(&["--start-in-tray"]);
    titled(&mut app, "Protect your data");
    protect(&mut app);
    app.close();
    assert!(app.ended().success());
}

#[test]
fn closing_a_window_that_waits_for_the_passphrase_ends_the_program() {
    let computer = Computer::new();
    let mut app = computer.start(&[]);
    titled(&mut app, "Protect your data");
    app.close();
    assert!(app.ended().success());
}

#[test]
fn the_user_looks_at_the_demo_before_they_use_their_account() {
    let computer = Computer::new();
    let mut app = computer.start(&[]);
    protect(&mut app);
    press(
        &mut app,
        ".welcome-demo .",
        "Not ready to link? Try the demo first",
    );
    app.wait_until(ROW, |rows| rows.len() > 3);
    press(
        &mut app,
        ".sd-demo-banner .button .",
        "Use your Signal account",
    );
    use_account(&mut app);
    assert!(app.find(".sd-demo-banner").unwrap().is_empty());
}

/// Has the program bring over what the old app has, up to the choice of what to connect to.
fn bring_over(app: &mut App<'_>) {
    set_passphrase(app);
    titled(app, "Bring over your chats?");
    press(app, ".segment .", "Passphrase");
    app.click(".first-fields .field").unwrap();
    app.wait_until(".first-fields .field .", |all| {
        all.iter().any(|one| one.focused)
    });
    app.display.type_text("a made-up passphrase").unwrap();
    press(app, ".first-actions .button .", "Bring them over");
    titled(app, "Your chats are here");
    press(app, ".first-actions .button .", "Go on");
    app.wait_for(".welcome-demo");
}

#[test]
fn what_the_app_before_this_one_had_is_brought_over() {
    let mut computer = Computer::new();
    computer.has_old_app();
    computer.set(
        "FAKE_SIGNAL_CLI_ACCOUNTS",
        Path::new(r#"[{"number":"+15550100","aci":"11111111-1111-4111-8111-111111111111"}]"#),
    );
    let old = computer
        .display
        .folder()
        .join("data/local.snowdrop.desktop");
    let keys = std::fs::read(old.join("keys.json")).unwrap();
    let mut app = computer.start(&[]);
    bring_over(&mut app);
    // The look it was set to: a light one.
    let look = std::fs::read_to_string(
        computer
            .display
            .folder()
            .join("snowdrop-native/config.json"),
    );
    assert!(look.unwrap().contains("linen"));
    use_account(&mut app);
    app.click(ROW).unwrap();
    app.wait_until(".message-row .words", |all| {
        let all = texts(all);
        all.contains(&"See you at the lake?") && all.contains(&"fake message 2")
    });
    // What was still to be sent is there, and goes nowhere by itself.
    app.wait_until(".note-action", |all| {
        let retries = texts(all).into_iter().filter(|label| *label == "Retry");
        retries.count() == 5
    });
    assert_eq!(std::fs::read(old.join("keys.json")).unwrap(), keys);
    assert!(!computer.kept().join("messages.arriving.db").exists());
    computer.desktop().choose("Quit Snowdrop");
    assert!(app.ended().success());

    // It is asked once.
    let mut app = computer.start(&[]);
    unlock(&mut app);
    app.wait_until(ROW, |rows| rows.len() == 1);
}

#[test]
fn chats_that_were_not_wanted_can_still_be_had_until_there_is_an_account() {
    let computer = Computer::new();
    computer.has_old_app();
    let mut app = computer.start(&[]);
    set_passphrase(&mut app);
    titled(&mut app, "Bring over your chats?");
    press(&mut app, ".first-actions .button .", "Start without them");
    app.wait_for(".welcome-demo");
    computer.desktop().choose("Quit Snowdrop");
    assert!(app.ended().success());
    let mut app = computer.start(&[]);
    unlock(&mut app);
    titled(&mut app, "Bring over your chats?");
}
