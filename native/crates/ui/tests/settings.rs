//! The settings of the demo account, with real keys and clicks.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, demo_with, is_in_sight, key, nth, picture, texts};
use serde_json::json;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

const ITEM: &str = ".settings-item .";
const TITLE: &str = ".settings-page-title";
const LABEL: &str = ".setting-label";

fn is_focused(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| node.focused)
}

fn settings(app: &mut App<'_>) {
    app.display.key(',', Modifiers::CTRL).unwrap();
    app.wait_for(".settings");
}

fn titled(app: &mut App<'_>, titles: &[&str]) {
    app.wait_until(TITLE, |nodes| texts(nodes) == titles);
}

fn go(app: &mut App<'_>, page: &str) {
    let items = app.find(ITEM).unwrap();
    let item = items.iter().find(|node| node.text.as_deref() == Some(page));
    app.click_on(item.unwrap(), Button::Left).unwrap();
    titled(app, &[page]);
}

/// The control of the setting called `label`.
fn control(app: &mut App<'_>, label: &str, class: &str) -> Node {
    let labels = app.wait_until(LABEL, |nodes| texts(nodes).contains(&label));
    let label = labels.iter().find(|n| n.text.as_deref() == Some(label));
    let y = label.unwrap().y;
    let mut controls = app.find(class).unwrap();
    // Beside it, or just below.
    controls.retain(|one| one.y + one.height > y);
    controls.sort_by(|a, b| a.y.total_cmp(&b.y));
    controls.swap_remove(0)
}

#[test]
fn a_page_is_chosen_searched_for_and_left() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    titled(&mut app, &["Appearance"]);
    app.wait_until(".settings-list .field .", is_focused);
    // As wide as 62 zeros, which leaves its last word for a second line.
    let about = app.wait_for(".settings-page-about");
    let name = app.find(LABEL).unwrap().swap_remove(0);
    assert!(about.height > 1.5 * name.height, "{about:?} {name:?}");
    picture(&mut app, "settings-appearance.png");

    go(&mut app, "Behaviour");
    picture(&mut app, "settings-behaviour.png");
    let switch = control(&mut app, "Markdown formatting", ".switch-row");
    let was = switch.classes.contains(&"data-checked".to_owned());
    app.click_on(&switch, Button::Left).unwrap();
    app.wait_until(".switch-row", |all| {
        let there = all.iter().find(|one| (one.y - switch.y).abs() < 1.0);
        there.is_some_and(|one| one.classes.contains(&"data-checked".to_owned()) != was)
    });

    app.click(".settings-list .field").unwrap();
    app.wait_until(".settings-list .field .", is_focused);
    display.type_text("accent").unwrap();
    app.wait_for(".settings-found");
    app.wait_until(LABEL, |all| texts(all).contains(&"Accent colour"));
    app.wait_until(LABEL, |all| !texts(all).contains(&"Clock"));
    picture(&mut app, "settings-found.png");
    display.type_text("zzz").unwrap();
    let nothing = |all: &[Node]| texts(all) == ["No settings match “accentzzz”"];
    app.wait_until(".settings-nothing-title", nothing);

    // First the search goes, then the settings.
    key(&app, Key::ESCAPE);
    titled(&mut app, &["Behaviour"]);
    key(&app, Key::ESCAPE);
    app.wait_until(".settings", <[Node]>::is_empty);
}

#[test]
fn the_look_follows_what_is_chosen() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    app.click(".theme-picker").unwrap();
    let cards = app.wait_until(".theme-card", |cards| cards.len() > 4);
    picture(&mut app, "settings-themes.png");
    let beside = cards.iter().filter(|c| (c.y - cards[0].y).abs() < 1.0);
    assert!(beside.count() > 1);
    assert_eq!(cards.len(), 23);
    let families = app.find(".theme-family").unwrap();
    let wanted = "Snowdrop, Rosé Pine, Catppuccin, Gruvbox, Nord, Everforest, Tokyo Night, Dracula, \
                  Kanagawa";
    assert_eq!(texts(&families).join(", "), wanted);
    let is_on = |node: &Node| node.classes.contains(&"data-checked".to_owned());
    assert!(is_on(&cards[0]));
    app.click_on(&cards[1], Button::Left).unwrap();
    app.wait_until(".theme-card", |cards| {
        cards.len() > 1 && !is_on(&cards[0]) && is_on(&cards[1])
    });
    picture(&mut app, "settings-other-theme.png");
    app.click(".theme-picker").unwrap();
    app.wait_until(".theme-card", <[Node]>::is_empty);

    let dots = app.wait_until(".hue-choice", |dots| dots.len() > 3);
    app.click_on(&dots[2], Button::Left).unwrap();
    app.wait_until(".hue-choice", nth(2, is_on));
    // "Use the theme's accent" goes with the press, and the keyboard stays near.
    let reset = app.wait_for(".setting-row .button.small");
    app.click_on(&reset, Button::Left).unwrap();
    app.wait_until(".setting-row .button.small", <[Node]>::is_empty);
    app.wait_until(".colour-picker", is_focused);
}

#[test]
fn a_narrow_window_has_a_screen_for_the_list_and_one_for_a_page() {
    let display = Display::start(600, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    app.wait_until(TITLE, <[Node]>::is_empty);
    picture(&mut app, "settings-narrow-list.png");
    go(&mut app, "Accessibility");
    app.wait_until(".settings-page-heading", is_focused);
    app.wait_until(ITEM, <[Node]>::is_empty);
    picture(&mut app, "settings-narrow-page.png");
    app.click(".settings-bar .settings-back").unwrap();
    app.wait_until(".settings-item", is_focused);
    app.click(".settings-list .field").unwrap();
    app.wait_until(".settings-list .field .", is_focused);
    display.type_text("motion").unwrap();
    titled(&mut app, &["Accessibility"]);
    app.wait_until(".settings-list .field .", is_focused);
    picture(&mut app, "settings-narrow-found.png");
}

fn button(app: &mut App<'_>, text: &str) -> Node {
    let words = app.wait_until(".button .", |all| texts(all).contains(&text));
    let found = words.iter().find(|n| n.text.as_deref() == Some(text));
    found.unwrap().clone()
}

#[test]
fn a_shortcut_is_recorded_taken_and_reset() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "Keybinds");
    app.click(".settings-list .field").unwrap();
    app.wait_until(".settings-list .field .", is_focused);
    display.type_text("new message").unwrap();
    app.wait_until(LABEL, |all| texts(all).first() == Some(&"New message"));
    app.click(".key-recorder").unwrap();
    app.wait_for(".recorder-listens");
    // These are the switcher's.
    display.key('k', Modifiers::CTRL).unwrap();
    app.wait_for(".shortcut-question");
    app.wait_until(".shortcut-question .button", is_focused);
    picture(&mut app, "settings-shortcut-taken.png");
    key(&app, Key::ENTER);
    app.wait_until(".shortcut-question", <[Node]>::is_empty);
    app.wait_until(".key-recorder", is_focused);
    app.wait_until(".key-recorder .key", |keys| {
        texts(keys).starts_with(&["Ctrl", "K"])
    });

    // Choosing a page ends the search.
    go(&mut app, "Keybinds");
    app.wait_until(LABEL, |all| all.len() > 3);
    picture(&mut app, "settings-shortcuts.png");
    let reset = button(&mut app, "Reset all");
    app.click_on(&reset, Button::Left).unwrap();
    app.wait_until(".modal .", |all| {
        texts(all).contains(&"Reset all shortcuts?")
    });
    // Enter does no harm by accident, and Escape closes only the question.
    app.wait_until(".modal .button", is_focused);
    key(&app, Key::ESCAPE);
    app.wait_until(".modal", <[Node]>::is_empty);
    titled(&mut app, &["Keybinds"]);
}

#[test]
fn a_plugin_is_switched_on_and_set_up() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "Plugins");
    app.wait_until(".plugin-card", |cards| cards.len() == 7);
    picture(&mut app, "settings-plugins.png");
    app.click(".plugins .field").unwrap();
    app.wait_until(".plugins .field .", is_focused);
    display.type_text("keyword").unwrap();
    app.wait_until(".plugin-card", |cards| cards.len() == 1);
    let on = |all: &[Node]| all[0].classes.contains(&"data-on".to_owned());
    if !on(&app.find(".plugin-card").unwrap()) {
        app.click(".plugin-card .switch-row").unwrap();
        app.wait_until(".plugin-card", on);
    }
    app.click(".plugin-head .icon-button").unwrap();
    app.wait_until(".modal .field .", is_focused);
    display.type_text("lunch").unwrap();
    picture(&mut app, "settings-plugin.png");
    let reset = button(&mut app, "Reset to defaults");
    app.click_on(&reset, Button::Left).unwrap();
    let asks = |all: &[Node]| texts(all).contains(&"Reset Keyword Alerts settings?");
    app.wait_until(".modal-header .title", asks);
    let reset = button(&mut app, "Reset");
    app.click_on(&reset, Button::Left).unwrap();
    // Back in the plugin's own dialog, with nothing left to reset.
    app.wait_until(".modal-header .title", |all| {
        texts(all) == ["Keyword Alerts"]
    });
    app.wait_until(".modal .field .", |all| !texts(all).contains(&"lunch"));
    key(&app, Key::ESCAPE);
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(".plugin-head .icon-button", is_focused);
}

#[test]
fn a_test_notification_says_how_it_went() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "Notifications");
    let send = button(&mut app, "Send a test");
    app.click_on(&send, Button::Left).unwrap();
    app.wait_for(".setting-note");
    picture(&mut app, "settings-notifications.png");
}

/// The button of the bar that asks whether something on trial stays.
fn trial(app: &mut App<'_>, answer: &str) {
    app.wait_for(".trial");
    app.click(&format!(".trial-{answer}")).unwrap();
    app.wait_until(".trial", <[Node]>::is_empty);
}

#[test]
fn a_theme_from_a_file_is_tried_and_kept() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "Themes");
    let cards = app.wait_until(".theme-card", |cards| cards.len() > 4);
    app.hover_on(&cards[0]).unwrap();
    picture(&mut app, "settings-manage-themes.png");
    let choose = labelled(&mut app, "Choose file");
    app.click_on(&choose, Button::Left).unwrap();
    app.wait_for(".trial");
    app.wait_until(".setting-note-text", |all| {
        let says = texts(all);
        says.first()
            .is_some_and(|says| says.starts_with("Imported “Paper” and switched to it."))
    });
    picture(&mut app, "settings-trial.png");
    trial(&mut app, "revert");
    app.wait_until(".setting-note-text", |all| {
        texts(all) == ["Reverted. The imported theme was not kept."]
    });

    // Leaving takes it back too.
    let choose = labelled(&mut app, "Choose file");
    app.click_on(&choose, Button::Left).unwrap();
    app.wait_for(".trial");
    key(&app, Key::ESCAPE);
    app.wait_until(".settings", <[Node]>::is_empty);
    app.wait_until(".trial", <[Node]>::is_empty);
    settings(&mut app);
    go(&mut app, "Themes");
    let choose = labelled(&mut app, "Choose file");
    app.click_on(&choose, Button::Left).unwrap();
    trial(&mut app, "keep");
    // Now one of that name is there, so it is asked first.
    let choose = labelled(&mut app, "Choose file");
    app.click_on(&choose, Button::Left).unwrap();
    app.wait_until(".modal-header .title", |all| {
        texts(all) == ["Replace “Paper”?"]
    });
    app.wait_until(".modal .button", is_focused);
    key(&app, Key::ESCAPE);
    app.wait_until(".modal", <[Node]>::is_empty);
}

/// A button by its word, brought into sight.
fn labelled(app: &mut App<'_>, text: &str) -> Node {
    // On what is in sight of the page, however far it is scrolled.
    let page = app.wait_for(".settings-within");
    app.hover_at((page.middle().0, 600.0)).unwrap();
    let is_it =
        |node: &&Node| node.text.as_deref() == Some(text) && node.y > 60.0 && is_in_sight(node);
    app.scroll_until(5, ".button .", |all| all.iter().any(|node| is_it(&node)));
    // Until the page stands still, a click would go past it.
    let before = std::cell::Cell::new(None);
    let all = app.wait_until(".button .", |all| {
        let now = all.iter().find(is_it).map(|node| node.y);
        now.is_some() && before.replace(now) == now
    });
    all.into_iter().find(|node| is_it(&node)).unwrap()
}

#[test]
fn css_is_written_tried_and_cleared() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "Custom CSS");
    app.wait_for(".code-example");
    picture(&mut app, "settings-css-empty.png");
    app.click(".code-text").unwrap();
    app.wait_until(".code-text", is_focused);
    display.type_text(".settings-page-title {").unwrap();
    key(&app, Key::ENTER);
    key(&app, Key::TAB);
    display.type_text("color: red;").unwrap();
    key(&app, Key::ENTER);
    display.type_text("float: left; }").unwrap();
    app.wait_until(
        ".code-text",
        nth(0, |one| {
            one.text.as_deref() == Some(".settings-page-title {\n  color: red;\nfloat: left; }")
        }),
    );
    app.wait_until(".css-state", |all| texts(all) == ["Applied · 3 lines"]);
    app.wait_until(".css-left-out", |all| {
        texts(all).iter().any(|text| text.contains("float"))
    });
    picture(&mut app, "settings-css.png");
    trial(&mut app, "keep");
    // The keyboard gets out with Escape and Tab, and the settings are still there.
    app.click(".code-text").unwrap();
    app.wait_until(".code-text", is_focused);
    key(&app, Key::ESCAPE);
    key(&app, Key::TAB);
    app.wait_until(".css-foot .button", is_focused);
    key(&app, Key::ENTER);
    app.wait_until(".modal .button", is_focused);
    let clear = button(&mut app, "Clear CSS");
    app.click_on(&clear, Button::Left).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(".css-state", |all| texts(all) == ["Empty"]);
    app.wait_until(".code-text", |all| texts(all) == [""]);
    app.wait_until(".code-text", is_focused);
    app.click(".css-help-head").unwrap();
    app.wait_until(".css-hooks .", |all| all.len() > 10);
    picture(&mut app, "settings-css-hooks.png");
}

#[test]
fn an_emoji_is_added_and_removed() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo_with(&display, &["emoji"]);
    settings(&mut app);
    go(&mut app, "Custom emoji");
    let names =
        |all: &[Node]| -> Vec<String> { texts(all).iter().map(|&t| t.to_owned()).collect() };
    let before = names(&app.find(".emoji-tile-name").unwrap());
    app.click(".emoji-input").unwrap();
    app.wait_until(".emoji-input .", is_focused);
    display.type_text("Sunny2").unwrap();
    let choose = button(&mut app, "Choose image");
    app.click_on(&choose, Button::Left).unwrap();
    app.wait_until(".emoji-tile-name", |all| {
        names(all).contains(&":sunny2:".to_owned())
    });
    picture(&mut app, "settings-emoji.png");
    let text = app.wait_until(".segment .", |all| texts(all).contains(&"Text"));
    let text = text
        .iter()
        .find(|n| n.text.as_deref() == Some("Text"))
        .unwrap();
    app.click_on(text, Button::Left).unwrap();
    app.wait_for(".emoji-written");
    picture(&mut app, "settings-emoji-text.png");
    let tiles = app.find(".emoji-tile-name").unwrap();
    let at = names(&tiles)
        .iter()
        .position(|name| name == ":sunny2:")
        .unwrap();
    let remove = app.find(".emoji-tile-remove").unwrap().swap_remove(at);
    app.click_on(&remove, Button::Left).unwrap();
    app.wait_until(".modal-header .title", |all| {
        texts(all) == ["Remove :sunny2:?"]
    });
    let remove = button(&mut app, "Remove");
    app.click_on(&remove, Button::Left).unwrap();
    app.wait_until(".emoji-tile-name", |all| names(all) == before);
}

const FIELDS: &str = ".profile-form .field .input";

#[test]
fn a_profile_is_changed_left_and_saved() {
    let display = Display::start(1200, 800).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "My profile");
    let fields = app.wait_until(FIELDS, |all| all.len() == 3);
    assert_eq!(texts(&fields)[..2], ["Juniper", ""]);
    picture(&mut app, "settings-profile.png");
    app.click_on(&fields[1], Button::Left).unwrap();
    app.wait_until(FIELDS, nth(1, |field| field.focused));
    display.type_text("Marsh").unwrap();
    app.wait_until(
        FIELDS,
        nth(1, |field| field.text.as_deref() == Some("Marsh")),
    );
    app.wait_for(".unsaved-bar");

    // It waits while the user is elsewhere.
    go(&mut app, "Behaviour");
    app.wait_until(".unsaved-bar", <[Node]>::is_empty);
    go(&mut app, "My profile");
    app.wait_until(
        FIELDS,
        nth(1, |field| field.text.as_deref() == Some("Marsh")),
    );
    let photo = app.wait_until(".photo-actions .button", |all| !all.is_empty());
    app.click_on(&photo[0], Button::Left).unwrap();
    app.wait_until(".photo-actions .button", |all| {
        all.len() == 2 && all[0].enabled
    });
    let small = app.wait_until(".field-button", |all| all.len() == 2);
    app.click_on(&small[0], Button::Left).unwrap();
    app.wait_until(".field-button", |all| all.len() == 1);
    app.wait_until(FIELDS, nth(2, |field| field.focused));
    app.click(".field-button").unwrap();
    app.wait_for(".emoji-picker");
    display.type_text("wave").unwrap();
    app.wait_until(".emoji-choice", |all| !all.is_empty());
    key(&app, Key::ENTER);
    app.wait_until(".emoji-picker", <[Node]>::is_empty);
    app.wait_until(".field-button", |all| all.len() == 2);
    picture(&mut app, "settings-profile-changed.png");

    let buttons = app.find(".unsaved-bar .button").unwrap();
    app.click_on(&buttons[1], Button::Left).unwrap();
    app.wait_until(".profile-form .hint", |all| texts(all).contains(&"Saved."));
    app.wait_until(".unsaved-bar", <[Node]>::is_empty);
    app.wait_until(FIELDS, nth(0, |field| field.focused));
    picture(&mut app, "settings-profile-saved.png");
}

#[test]
fn someone_is_unblocked_and_the_focus_goes_to_the_next() {
    let display = Display::start(1200, 1000).unwrap();
    let mut app = demo_with(&display, &["blocked"]);
    settings(&mut app);
    go(&mut app, "Privacy & security");
    let names = |all: &[Node], is: &[&str]| texts(all) == is;
    app.wait_until(".blocked-name", |all| {
        names(all, &["Oren Blackwood", "Rafferty Obi", "Book Nook"])
    });
    picture(&mut app, "settings-privacy.png");
    let unblock = app.find(".blocked-line .button").unwrap();
    app.click_on(&unblock[0], Button::Left).unwrap();
    app.wait_until(".modal-header .title", |all| {
        texts(all) == ["Unblock Oren Blackwood?"]
    });
    app.wait_until(".modal .button", is_focused);
    let buttons = app.find(".modal .button").unwrap();
    app.click_on(buttons.last().unwrap(), Button::Left).unwrap();
    app.wait_until(".modal", <[Node]>::is_empty);
    app.wait_until(".blocked-name", |all| {
        names(all, &["Rafferty Obi", "Book Nook"])
    });
    app.wait_until(".blocked-line .button", nth(0, |button| button.focused));
}

#[test]
fn a_choice_that_can_not_be_saved_is_told_once() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    app.happens(&json!({"what": "disk_full"}));
    settings(&mut app);
    go(&mut app, "Notifications");
    let switches = |app: &mut App<'_>| {
        let switch = app
            .wait_until(".switch-row", |all| !all.is_empty())
            .remove(0);
        app.click_on(&switch, Button::Left).unwrap();
    };
    switches(&mut app);
    app.wait_until(".toast .title", |all| {
        texts(all) == ["Couldn’t save your changes: storage is full or blocked."]
    });
    switches(&mut app);
    common::a_while(&mut app);
    // The first may be gone by itself, but there is no second.
    assert!(app.find(".toast .title").unwrap().len() <= 1);
}

#[test]
fn css_on_trial_can_not_touch_what_asks_about_it() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "Custom CSS");
    app.click(".code-text").unwrap();
    app.wait_until(".code-text", is_focused);
    // First something harmless, to see how it is to look.
    display.type_text(".a { opacity: 1; } ").unwrap();
    let before = app.wait_for(".trial");
    let inside = |keep: &Node| (keep.x + 5.0, keep.y + 5.0);
    let place = inside(&app.wait_for(".trial-keep"));
    let colour = app.colour(place).unwrap();
    let hides = "opacity: 0; font-size: 0; color: red; background: red; margin: 400px; ";
    for part in [".trial", ".trial *", ".trial-keep", "*"] {
        display.type_text(&format!("{part} {{ {hides}")).unwrap();
        display.type_text("} ").unwrap();
    }
    app.wait_until(".trial-says", |says| {
        texts(says)
            .iter()
            .any(|says| says.contains("Reverting in 9s"))
    });
    let after = app.wait_for(".trial");
    assert_eq!((after.y, after.height), (before.y, before.height));
    // In the middle, with a number that is less wide by now.
    assert!((after.x - before.x).abs() < 6.0);
    let place = inside(&app.wait_for(".trial-keep"));
    app.wait_for_colour(place, colour);
    picture(&mut app, "settings-css-hides.png");
    trial(&mut app, "revert");
}

#[test]
fn the_arrows_go_round_a_choice() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    settings(&mut app);
    go(&mut app, "Appearance");
    let is_on = |node: &Node| node.classes.contains(&"data-checked".to_owned()) && node.focused;
    // The accents, of which the last leads to the first.
    let dots = app.wait_until(".hue-choice", |dots| dots.len() > 3);
    app.click_on(&dots[0], Button::Left).unwrap();
    app.wait_until(".hue-choice", nth(0, is_on));
    let last = dots.len() - 1;
    for (press, at) in [
        (Key::LEFT, last),
        (Key::RIGHT, 0),
        (Key::DOWN, 1),
        (Key::UP, 0),
        (Key::UP, last),
    ] {
        key(&app, press);
        app.wait_until(".hue-choice", nth(at, is_on));
    }
}
