//! The look follows files that other programs write, and is written there when the user changes it.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::{demo, demo_with, picture, texts};
use serde_json::{Value, json};
use snowdrop_journey::{App, Colour, Display, Modifiers};
use snowdrop_theme::tokens::Token;

/// What is behind the spaces.
const RAIL: Colour = Colour(0x0f, 0x11, 0x15);

struct Files(PathBuf);

impl Files {
    fn of(display: &Display) -> Self {
        let folder = display.folder().join("config");
        fs::create_dir_all(folder.join("themes")).unwrap();
        Self(folder)
    }

    /// As such programs do: beside it, and then in its place.
    fn write(&self, name: &str, text: &str) {
        let beside = self.0.join(format!("{name}.new"));
        fs::write(&beside, text).unwrap();
        fs::rename(beside, self.0.join(name)).unwrap();
    }

    fn write_look(&self, look: &Value) {
        let config = json!({"version": 1, "appearance": look});
        self.write("config.json", &config.to_string());
    }

    fn write_theme(&self, background: &str) {
        self.write("themes/wallbash.json", &theme(background));
    }

    fn config(&self) -> Option<Value> {
        let text = fs::read_to_string(self.0.join("config.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Waits until the app wrote it.
    #[track_caller]
    fn has(&self, app: &mut App<'_>, is_there: impl Fn(&Value) -> bool) {
        let has = app.until(|_| self.config().filter(&is_there));
        assert!(has.is_some(), "{:?}", self.config());
    }
}

/// For what must not happen. The system tells of files in its own time, which no journey can stop.
fn a_while(app: &mut App<'_>) {
    std::thread::sleep(Duration::from_millis(600));
    common::a_while(app);
}

fn theme(background: &str) -> String {
    let tokens = json!({"bg-chat": background, "accent": "#33aa66"});
    json!({"id": "wallbash", "name": "Wallbash", "kind": "dark", "tokens": tokens}).to_string()
}

/// The chat is empty, so in its middle there is only the background.
#[track_caller]
fn background_is(app: &mut App<'_>, wanted: Colour) {
    let pane = app.wait_for(".chat-column");
    let place = (pane.x + pane.width * 0.9, pane.y + pane.height * 0.9);
    app.wait_for_colour(place, wanted);
}

fn follows(display: &Display) -> (App<'_>, Files) {
    let files = Files::of(display);
    (demo_with(display, &["config-folder"]), files)
}

#[test]
fn a_theme_that_another_program_writes_is_followed() {
    let display = Display::start(1200, 800).unwrap();
    let (mut app, files) = follows(&display);
    files.write_theme("#112233");
    files.write_look(&json!({"themeId": "wallbash"}));
    background_is(&mut app, Colour(0x11, 0x22, 0x33));
    files.write_theme("#223311");
    background_is(&mut app, Colour(0x22, 0x33, 0x11));
    // Written in place, a part at a time.
    let (file, whole) = (files.0.join("themes/wallbash.json"), theme("#334455"));
    for part in ["", &whole[..25], &whole] {
        fs::write(&file, part).unwrap();
        a_while(&mut app);
    }
    background_is(&mut app, Colour(0x33, 0x44, 0x55));
    a_while(&mut app);
    assert!(app.find(".toast").unwrap().is_empty());
    picture(&mut app, "followed.png");
    fs::remove_file(&file).unwrap();
    app.wait_until(".toast .title", |all| {
        texts(all).iter().any(|says| says.contains("Using Dusk"))
    });
}

#[test]
fn the_app_has_all_of_the_window() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let whole = app.wait_for(".sd-app");
    assert!((whole.width, whole.height) == (1200.0, 800.0), "{whole:?}");
    picture(&mut app, "no-title-bar.png");
}

#[test]
fn what_is_picked_stands_out() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    let accent = Colour(0x5f, 0xbf, 0x9f);
    let home = app.wait_for(".rail-item.accent .tile");
    let over = |by| (home.x + home.width / 2.0, home.y - by);
    // The ring is free of the tile.
    app.wait_for_colour(over(3.5), accent);
    app.wait_for_colour(over(1.0), RAIL);
    display.key(',', Modifiers::CTRL).unwrap();
    let icon = app.wait_for(".settings-item.data-current .icon-18");
    // Of the palette: the left end of its outline.
    app.wait_for_colour((icon.x + 1.5, icon.y + icon.height / 2.0), accent);
}

#[test]
fn a_file_that_can_not_be_read_changes_nothing() {
    let display = Display::start(1200, 800).unwrap();
    let (mut app, files) = follows(&display);
    let home = app.wait_for(".rail-item.accent .tile");
    // The ring around the space that is open.
    let edge = (home.x + home.width / 2.0, home.y - 3.5);
    files.write_look(&json!({"accent": "#ff0066"}));
    app.wait_for_colour(edge, Colour(0xff, 0x00, 0x66));
    files.write("config.json", r#"{ "appearance": { "accent": "#);
    app.wait_until(".toast .title", |all| {
        texts(all).iter().any(|says| says.contains("config.json"))
    });
    app.wait_for_colour(edge, Colour(0xff, 0x00, 0x66));
    files.write_look(&json!({"accent": "#0066ff"}));
    app.wait_for_colour(edge, Colour(0x00, 0x66, 0xff));
    // Nor is what another program wrote written over.
    a_while(&mut app);
    assert_eq!(
        files.config().unwrap()["appearance"],
        json!({"accent": "#0066ff"})
    );
}

#[test]
fn what_the_user_chooses_is_in_the_file() {
    let display = Display::start(1200, 900).unwrap();
    let (mut app, files) = follows(&display);
    display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
    common::press(&mut app, ".settings-item", "Appearance");
    app.click(".theme-picker").unwrap();
    let cards = app.wait_until(".theme-card", |cards| cards.len() > 4);
    // Until then there is nothing to write.
    assert_eq!(files.config(), None);
    app.click_on(&cards[1], snowdrop_journey::Button::Left)
        .unwrap();
    files.has(&mut app, |config| {
        config["appearance"]["themeId"].is_string()
    });
    let text = fs::read_to_string(files.0.join("config.json")).unwrap();
    assert!(!text.contains("connection") && !text.contains("daemonUrl"));
}

#[test]
fn every_theme_paints_the_chat_in_its_own_colour() {
    let display = Display::start(1200, 800).unwrap();
    let (mut app, files) = follows(&display);
    for theme in snowdrop_theme::builtin_themes() {
        files.write_look(&json!({"themeId": theme.id}));
        let hex = theme
            .tokens
            .get(Token::BgChat)
            .unwrap_or(Token::BgChat.default_value());
        let part = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
        background_is(&mut app, Colour(part(1), part(3), part(5)));
    }
}

#[test]
fn nothing_slides_when_motion_is_reduced() {
    let display = Display::start(1200, 800).unwrap();
    let (mut app, files) = follows(&display);
    files.write_look(&json!({"reducedMotion": "on", "accent": "#ff0066"}));
    let home = app.wait_for(".rail-item.accent .tile");
    app.wait_for_colour(
        (home.x + home.width / 2.0, home.y - 3.5),
        Colour(0xff, 0, 0x66),
    );
    common::narrow(&mut app);
    app.click(".sd-navigation-toggle").unwrap();
    let rail = app.wait_until(".sheet-layer .sd-rail", |rail| !rail.is_empty());
    assert!(rail[0].x >= 0.0, "{}", rail[0].x);
}
