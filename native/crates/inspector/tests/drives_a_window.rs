//! The driver and the inspector together, on a real window.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::process::Command;
use std::time::Duration;

use snowdrop_journey::{App, Button, Display, Key, Modifiers};

fn widgets() -> Command {
    // Cargo builds the examples beside the tests.
    let mut program = std::env::current_exe().expect("this test is a file");
    program.pop();
    program.pop();
    Command::new(program.join("examples/widgets"))
}

#[test]
fn typed_text_arrives_as_typed() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    app.click(".field").unwrap();
    display.type_text("Héllo, wörld 日本 👍!").unwrap();
    display.key(Key::ENTER, Modifiers::NONE).unwrap();
    app.wait_until(".heard", |heard| {
        heard[0].text.as_deref() == Some("Héllo, wörld 日本 👍!")
    });

    display.key('a', Modifiers::CTRL).unwrap();
    display.type_text("x\n").unwrap();
    app.wait_until(".heard", |heard| heard[0].text.as_deref() == Some("x"));
}

/// Asked once, before the key has arrived: nobody has to guess how long that takes.
#[test]
fn the_app_answers_after_what_was_pressed_before() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    app.click(".field").unwrap();
    for text in ["one", "other"] {
        display.hold_back(Duration::from_millis(300)).unwrap();
        display.key('a', Modifiers::CTRL).unwrap();
        display.type_text(&format!("{text}\n")).unwrap();
        let heard = app.find(".heard").unwrap().remove(0);
        assert_eq!(heard.text.as_deref(), Some(text));
    }
}

/// Otherwise a window with a spinner is never at rest: each frame asks for the next.
#[test]
fn what_turns_without_end_stops() {
    let display = Display::start(800, 600).unwrap();
    let mut program = widgets();
    program.env("SPINS", "yes");
    let mut app = App::start(&display, program).unwrap();
    let spinner = app.wait_for(".spinner");
    // Which waits for it to stand still.
    app.click_on(&spinner, Button::Left).unwrap();
}

#[test]
fn a_menu_is_found_where_it_is_drawn() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    assert!(app.find(".choice").unwrap().is_empty());
    app.click(".menu").unwrap();
    app.click(".choice").unwrap();
    app.wait_until(".heard", |heard| heard[0].text.as_deref() == Some("chosen"));
}

#[test]
fn the_pointer_goes_from_one_thing_to_the_other() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    for name in ["one", "other", "one"] {
        app.click(&format!(".{name}")).unwrap();
        app.wait_until(".heard", |heard| heard[0].text.as_deref() == Some(name));
    }
}

/// What was found may not be ready for the pointer yet. A click waits for that, as a person does.
fn pressed_as_soon_as_it_is_there(name: &str) {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    app.click(".begin").unwrap();
    app.wait_until(".busy", |all| all.len() == 1);
    let it = app.wait_for(&format!(".{name}"));
    app.click_on(&it, Button::Left).unwrap();
    app.wait_until(".heard", |heard| {
        let text = heard[0].text.as_deref();
        assert!([Some("begin"), Some(name)].contains(&text), "{text:?}");
        text == Some(name)
    });
}

#[test]
fn a_click_waits_for_what_is_busy() {
    pressed_as_soon_as_it_is_there("busy");
}

#[test]
fn a_click_waits_for_what_moves() {
    pressed_as_soon_as_it_is_there("sliding");
}

#[test]
fn a_click_waits_for_what_is_covered() {
    pressed_as_soon_as_it_is_there("covered");
}

#[test]
fn nothing_is_told_while_the_app_works() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    app.happens(&true.into());
    // Asked once.
    assert_eq!(
        app.find(".heard").unwrap()[0].text.as_deref(),
        Some("worked")
    );
}

#[test]
fn a_click_on_what_is_gone_says_so() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    app.click(".begin").unwrap();
    let cover = app.wait_for(".cover");
    app.wait_until(".cover", <[_]>::is_empty);
    let error = app.click_on(&cover, Button::Left).unwrap_err();
    assert!(error.to_string().contains("gone"), "{error}");
}

#[test]
fn the_wheel_scrolls_what_is_under_the_pointer() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    let before = app.wait_until(".list .row", |rows| rows.len() == 200)[0].y;
    app.hover(".list").unwrap();
    display.scroll(3).unwrap();
    app.wait_until(".list .row", |rows| rows[0].y < before - 50.0);
    display.scroll(-3).unwrap();
    app.wait_until(".list .row", |rows| (rows[0].y - before).abs() < 1.0);
}

#[test]
fn a_picture_of_the_window_can_be_saved() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    app.wait_for(".field");
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("window.png");
    app.screenshot(&file).unwrap();
    assert!(std::fs::metadata(&file).unwrap().len() > 1000);
    display.click(5, 5, Button::Right).unwrap();
}

/// With nothing else going on that would have it laid out.
#[test]
fn the_window_follows_the_size_of_the_display() {
    let display = Display::start(800, 600).unwrap();
    let mut app = App::start(&display, widgets()).unwrap();
    let list = |app: &mut App<'_>| app.find(".list").unwrap().remove(0);
    let before = list(&mut app).height;
    for height in [380, 340] {
        // It is done with what came before once it answers.
        list(&mut app);
        display.resize(800, height).unwrap();
        app.wait_until(".list", |list| {
            list[0].height <= before + f64::from(height - 400)
        });
    }
}
