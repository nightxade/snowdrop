//! The sheet of shortcuts.

mod common;

use std::rc::Rc;

use common::app::app_of;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::commands::core_ids as core;
use snowdrop_core::testing::TestRuntime;
use snowdrop_view::{shortcuts, vim_keys};

fn app() -> (TestRuntime, Rc<Snowdrop>) {
    let mut time = TestRuntime::starting_at(common::NOW);
    let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
    time.settle();
    (time, app)
}

fn ways(app: &Snowdrop, title: &str) -> Vec<String> {
    let groups = shortcuts(app);
    let mut all = groups.values().flatten();
    let found = all.find(|shortcut| shortcut.title == title);
    let ways = found.map(|shortcut| shortcut.ways.iter().map(|way| way.join(" ")).collect());
    ways.unwrap_or_default()
}

#[test]
fn a_command_has_its_keys_and_the_other_ways_to_type_it() {
    let (_time, app) = app();
    assert_eq!(ways(&app, "Zoom in"), ["Ctrl+=", "Ctrl++", "Ctrl+Shift++"]);
    assert_eq!(ways(&app, "Zoom out"), ["Ctrl+-"]);
    assert_eq!(ways(&app, "Reset zoom to 100%"), ["Ctrl+0"]);
    let wheel = "Zoom with the mouse wheel or a pinch";
    assert_eq!(ways(&app, wheel), ["Ctrl+wheel"]);
    assert_eq!(ways(&app, "Move between items"), ["↑", "↓"]);
    // It has none.
    assert!(ways(&app, "Open command palette").is_empty());
}

#[test]
fn the_users_own_keys_take_the_place_of_all_others() {
    let (_time, app) = app();
    let keys = |keys: &str| {
        app.stores.settings.update(|s| {
            s.keybinds.insert(core::ZOOM_IN.to_owned(), keys.to_owned());
        });
    };
    keys("Mod+Shift+Z");
    assert_eq!(ways(&app, "Zoom in"), ["Ctrl+Shift+Z"]);
    keys("");
    assert!(ways(&app, "Zoom in").is_empty());
}

#[test]
fn vims_keys_are_there_while_it_is_on() {
    let (mut time, app) = app();
    let before = shortcuts(&app).len();
    assert!(vim_keys(&app).is_empty());
    app.stores
        .settings
        .update(|s| s.set_plugin_enabled("vim-mode", true));
    time.settle();
    let groups = shortcuts(&app);
    assert!(groups.len() > before);
    assert_eq!(groups.last().map(|(_, all)| all[0].is_sequence), Some(true));
    let vims = vim_keys(&app);
    assert_eq!(vims.len(), groups.len() - before);
    assert_eq!(vims[0].0, "Navigation");
}
