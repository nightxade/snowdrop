//! The driver and the inspector together, on a real window.

use std::process::Command;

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
