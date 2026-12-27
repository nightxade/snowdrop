//! The settings: what is where, and finding it.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::collections::HashSet;

use common::NOW;
use common::app::app_of;
use serde::Deserialize;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{Feature, PhonePrivacy};
use snowdrop_core::stores::privacy::PhonePrivacyState;
use snowdrop_core::testing::TestRuntime;
use snowdrop_theme::find_theme;
use snowdrop_view::settings::look::{accent_warning, typed_colour};
use snowdrop_view::settings::pages::{Group, Page};
use snowdrop_view::settings::phone::PhoneSetting;
use snowdrop_view::settings::search::{Index, pages};

type Entry = (String, String, String, Vec<String>);

#[derive(Deserialize)]
struct Written {
    group: String,
    title: String,
    description: String,
    keywords: Vec<String>,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Case<I, O> {
    input: I,
    output: O,
}

type Match = (String, bool, Vec<String>);

const fn group(group: Group) -> &'static str {
    match group {
        Group::You => "you",
        Group::General => "general",
        Group::Customise => "customise",
        Group::System => "system",
        Group::FromPlugins => "plugin-panels",
    }
}

#[test]
fn every_page_is_as_before() {
    let cases: Vec<Case<String, Written>> =
        serde_json::from_str(include_str!("golden/settings-pages.json")).unwrap();
    let own = Page::ALL.iter().filter(|page| page.plugin().is_none());
    assert_eq!(cases.len(), own.count());
    for Case { input, output } in cases {
        let page = Page::from_name(&input).unwrap();
        let info = page.info();
        assert_eq!(info.id, page);
        assert_eq!(group(info.group), output.group, "{input}");
        assert_eq!(info.title, output.title);
        assert_eq!(info.description, output.description);
        assert_eq!(info.keywords, output.keywords);
        let entry = |e: &snowdrop_view::settings::pages::Entry| {
            let keywords = e.keywords.iter().map(|&word| word.to_owned());
            let [id, label, about] = [e.id, e.label, e.about].map(str::to_owned);
            (id, label, about, keywords.collect())
        };
        let entries: Vec<Entry> = info.entries.iter().map(entry).collect();
        assert_eq!(entries, output.entries);
    }
}

#[test]
fn every_page_is_where_its_number_says() {
    for page in Page::ALL {
        assert_eq!(page.info().id, *page);
    }
}

#[test]
fn a_search_finds_what_it_did() {
    let cases: Vec<Case<String, Option<Vec<Match>>>> =
        serde_json::from_str(include_str!("golden/settings-search.json")).unwrap();
    let time = TestRuntime::starting_at(common::NOW);
    let (app, _backend) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
    let index = Index::new(&app);
    // What only the running app has.
    let lives = |id: &str| id.starts_with("plugin.") || id.starts_with("keybind.");
    for Case { input, output } in cases {
        let found = index.search(&input).map(|found| {
            let found = found.into_iter().filter_map(|found| {
                let kept = found.entries.into_iter().filter(|id| !lives(id));
                let mut entries: Vec<_> = kept.collect();
                entries.sort();
                let there = found.whole || !entries.is_empty();
                there.then(|| (found.page.name().to_owned(), found.whole, entries))
            });
            found.collect::<Vec<_>>()
        });
        assert_eq!(found, output, "{input}");
    }
}

#[test]
fn plugins_and_shortcuts_are_found_by_name() {
    let mut time = TestRuntime::starting_at(common::NOW);
    let (app, _backend) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
    time.settle();
    let find = |query: &str| Index::new(&app).search(query).unwrap();
    let ids = |query: &str| -> HashSet<String> {
        find(query)
            .into_iter()
            .flat_map(|found| found.entries)
            .collect()
    };
    assert!(ids("vim mode").contains("plugin.vim-mode"));
    assert!(
        ids("quick switcher")
            .iter()
            .any(|id| id.starts_with("keybind."))
    );
    assert!(!pages(&app).contains(&Page::VimKeys));
    app.stores
        .settings
        .update(|s| s.set_plugin_enabled("vim-mode", true));
    time.settle();
    assert!(pages(&app).contains(&Page::VimKeys));
    assert_eq!(find("vim keys").last().unwrap().page, Page::VimKeys);
}

#[test]
fn an_accent_that_is_hard_to_see_is_said_to_be() {
    let dusk = find_theme("dusk", &[]);
    assert_eq!(accent_warning(dusk, None), None);
    assert_eq!(accent_warning(dusk, Some("#5fbf9f")), None);
    let dark = accent_warning(dusk, Some("#202028")).unwrap();
    assert!(!dark.contains("Text on this colour"), "{dark}");
    assert!(dark.starts_with("It stands out only 1."), "{dark}");
    assert!(dark.contains("from the Dusk background (buttons and rings need 3:1). Pick a"));
}

#[test]
fn a_colour_is_taken_once_all_of_it_is_there() {
    assert_eq!(typed_colour("#5FBF9F").as_deref(), Some("#5fbf9f"));
    assert_eq!(typed_colour("5fbf9f").as_deref(), Some("#5fbf9f"));
    for text in ["", "#", "#5fbf9", "#5fbf9f0", "#5fbf9g", "##fbf9f"] {
        assert_eq!(typed_colour(text), None, "{text}");
    }
}

#[test]
fn a_setting_of_the_phone_is_changed_there() {
    let mut time = TestRuntime::starting_at(common::NOW);
    let (app, backend) = app_of(
        &time,
        &json!({"spaces": {}, "rail": []}),
        [Feature::PhonePrivacyUpdate],
    );
    time.settle();
    backend.take_asked();
    let set = |state| app.stores.session.update(|s| s.phone_privacy = state);
    let previews = PhoneSetting::LinkPreviews;

    // Nothing is known of a phone: it is Snowdrop's own.
    set(PhonePrivacyState::Unsupported);
    assert_eq!(
        (previews.now(&app).is_on, previews.now(&app).note),
        (true, None)
    );
    previews.change(&app, false);
    assert!(!previews.now(&app).is_on);
    previews.change(&app, true);

    set(PhonePrivacyState::Pending);
    let now = previews.now(&app);
    assert_eq!((now.is_on, now.is_pending), (false, true));

    let phone = |link_previews| {
        PhonePrivacyState::Ready(PhonePrivacy {
            link_previews,
            ..PhonePrivacy::default()
        })
    };
    set(phone(None));
    assert!(
        previews
            .now(&app)
            .note
            .unwrap()
            .starts_with("Your phone hasn’t")
    );
    set(phone(Some(false)));
    let now = previews.now(&app);
    assert_eq!((now.is_on, now.is_pending), (false, false));
    assert!(now.note.unwrap().starts_with("Synced with your phone"));
    previews.change(&app, true);
    time.settle();
    assert!(app.stores.settings.get().behaviour.link_previews);
    let asked = backend.take_asked();
    assert!(
        asked
            .iter()
            .any(|asked| asked.contains("link_previews: Some(true)")),
        "{asked:?}"
    );
}

mod shortcuts {
    use snowdrop_core::commands::core_ids::{NEW_MESSAGE, QUICK_SWITCHER};
    use snowdrop_view::settings::keys::{Line, Refused, choose, groups, reassign};

    use super::*;

    fn line(app: &Snowdrop, id: &str) -> Line {
        let lines = groups(app).into_iter().flat_map(|group| group.lines);
        lines.into_iter().find(|line| line.id == id).unwrap()
    }

    fn label(app: &Snowdrop, id: &str) -> Option<String> {
        line(app, id).keys.map(|keys| keys.label())
    }

    #[test]
    fn a_shortcut_is_changed_removed_and_put_back() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let first = label(&app, QUICK_SWITCHER);
        assert!(!line(&app, QUICK_SWITCHER).is_changed);

        assert_eq!(choose(&app, QUICK_SWITCHER, "Mod+Shift+J"), Ok(()));
        let now = line(&app, QUICK_SWITCHER);
        assert_eq!(now.about, "Changed");
        assert!(now.is_changed);
        assert_eq!(label(&app, QUICK_SWITCHER).as_deref(), Some("Ctrl+Shift+J"));

        assert_eq!(choose(&app, QUICK_SWITCHER, ""), Ok(()));
        assert_eq!(label(&app, QUICK_SWITCHER), None);
        // Its own keys again are no change.
        assert_eq!(choose(&app, QUICK_SWITCHER, "Mod+K"), Ok(()));
        assert_eq!(label(&app, QUICK_SWITCHER), first);
        assert!(app.stores.settings.get().keybinds.is_empty());
    }

    #[test]
    fn keys_of_another_command_are_only_taken_after_asking() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let Err(Refused::Taken(taken)) = choose(&app, NEW_MESSAGE, "Mod+K") else {
            panic!("the switcher has these keys");
        };
        assert_eq!(taken.label, "Ctrl+K");
        assert_eq!(taken.by, line(&app, QUICK_SWITCHER).title);
        assert!(app.stores.settings.get().keybinds.is_empty());

        reassign(&app, NEW_MESSAGE, &taken);
        assert_eq!(label(&app, NEW_MESSAGE).as_deref(), Some("Ctrl+K"));
        assert_eq!(label(&app, QUICK_SWITCHER), None);
    }

    #[test]
    fn keys_that_are_for_typing_are_refused() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let refused = choose(&app, NEW_MESSAGE, "J");
        assert!(matches!(refused, Err(Refused::Problem(why)) if why.starts_with("Add Ctrl")));
        assert!(app.stores.settings.get().keybinds.is_empty());
    }

    #[test]
    fn two_commands_with_the_same_keys_say_so() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        // As an older version, or another hand, could have written it.
        app.stores
            .settings
            .update(|s| s.set_keybind(NEW_MESSAGE, Some("Mod+K")));
        let clash = line(&app, NEW_MESSAGE).clash.unwrap();
        let other = line(&app, QUICK_SWITCHER).title;
        assert_eq!(
            clash,
            format!("Also used by {other}. Only the first one listed runs.")
        );
    }
}

mod plugins {
    use snowdrop_core::records::Json;
    use snowdrop_plugins::{ALL, Plugin};
    use snowdrop_view::settings::plugins::{Filter, Only, count, is_customised, reset, tags};

    use super::*;

    fn plugin(id: &str) -> &'static Plugin {
        ALL.iter().find(|plugin| plugin.id == id).unwrap()
    }

    #[test]
    fn plugins_are_found_by_words_tag_and_whether_they_are_on() {
        let vim = plugin("vim-mode");
        let looks = |query: &str, only, tag| {
            let query = query.to_owned();
            Filter { query, only, tag }.lets_through(vim, false)
        };
        assert!(looks("", Only::All, None));
        assert!(looks("  VIM  mode ", Only::Off, None));
        assert!(!looks("vim banana", Only::All, None));
        assert!(!looks("", Only::On, None));
        assert!(looks("", Only::All, Some(vim.tags[0])));
        let other = tags().into_iter().find(|tag| !vim.tags.contains(tag));
        assert!(!looks("", Only::All, other));
    }

    #[test]
    fn a_reset_keeps_what_the_plugin_keeps_for_itself() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let settings = &app.stores.settings;
        let (one, hidden) = ALL
            .iter()
            .find_map(|one| Some((*one, one.settings.iter().find(|s| s.is_hidden)?)))
            .unwrap();
        settings.update(|s| s.set_plugin_setting(one.id, hidden.key, Json::Bool(true)));
        assert!(!is_customised(one, &settings.get()));
        let shown = one.settings.iter().find(|s| !s.is_hidden).unwrap();
        settings.update(|s| s.set_plugin_setting(one.id, shown.key, Json::Bool(true)));
        assert!(is_customised(one, &settings.get()));
        reset(&app, one);
        assert!(!is_customised(one, &settings.get()));
        assert!(
            settings.get().plugins[one.id]
                .settings
                .contains_key(hidden.key)
        );
    }

    #[test]
    fn it_says_how_many_are_on() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let settings = &app.stores.settings;
        settings.update(|s| ALL.iter().for_each(|p| s.set_plugin_enabled(p.id, false)));
        settings.update(|s| s.set_plugin_enabled("vim-mode", true));
        assert_eq!(
            count(&settings.get(), ALL.len()),
            format!("1 of {} on", ALL.len())
        );
        assert_eq!(
            count(&settings.get(), 2),
            format!("1 of {} on · showing 2", ALL.len())
        );
    }
}

mod themes {
    use std::rc::Rc;
    use std::time::Duration;

    use snowdrop_view::settings::themes::{Outcome, ThemeImport, delete, export};

    use super::*;

    const THEME: &str = r##"{"id":"trial","name":"Trial","tokens":{"accent":"#ff0000"}}"##;

    fn on(app: &Snowdrop) -> String {
        app.stores.settings.get().appearance.theme_id.clone()
    }

    /// The name of the user's own theme with this id.
    fn own(app: &Snowdrop, id: &str) -> Option<String> {
        let settings = app.stores.settings.get();
        let own = settings.custom_themes.iter().find(|t| t.id == id);
        own.map(|theme| theme.name.clone())
    }

    #[test]
    fn a_theme_that_is_kept_stays() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let import = ThemeImport::new(&app);
        assert!(import.open(THEME.as_bytes()).is_none());
        assert_eq!(on(&app), "trial");
        assert_eq!(import.trial().left(), Some(10));
        let report = import.report().unwrap();
        assert_eq!(report.outcome, Outcome::Done);
        assert_eq!(report.lines, ["Imported “Trial” and switched to it."]);
        import.keep();
        assert_eq!(import.trial().left(), None);
        drop(import);
        assert_eq!(on(&app), "trial");
    }

    #[test]
    fn leaving_the_page_or_waiting_takes_it_back() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let before = on(&app);
        let import = ThemeImport::new(&app);
        import.open(THEME.as_bytes());
        drop(import);
        assert_eq!((on(&app), own(&app, "trial")), (before.clone(), None));

        let mut time = time;
        let import = ThemeImport::new(&app);
        import.open(THEME.as_bytes());
        time.advance(Duration::from_secs(9));
        assert_eq!(import.trial().left(), Some(1));
        assert_eq!(on(&app), "trial");
        time.advance(Duration::from_secs(1));
        assert_eq!((on(&app), own(&app, "trial")), (before, None));
        let report = import.report().unwrap();
        assert_eq!(report.lines, ["Reverted. The imported theme was not kept."]);
    }

    #[test]
    fn a_theme_it_replaced_comes_back() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let before = on(&app);
        let import = ThemeImport::new(&app);
        import.open(br#"{"id":"trial","name":"Original","tokens":{}}"#);
        import.keep();
        app.stores
            .settings
            .update(|s| s.appearance.theme_id.clone_from(&before));

        // The user is asked before one of theirs is written over.
        let asked = import.open(THEME.as_bytes()).unwrap();
        assert_eq!(own(&app, "trial").as_deref(), Some("Original"));
        import.apply(asked);
        assert_eq!(own(&app, "trial").as_deref(), Some("Trial"));
        // Again, while it is still on trial.
        let again = import.open(THEME.as_bytes()).unwrap();
        import.apply(again);
        import.revert();
        assert_eq!(on(&app), before);
        assert_eq!(own(&app, "trial").as_deref(), Some("Original"));
    }

    #[test]
    fn a_theme_picked_meanwhile_stays_on() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let import = ThemeImport::new(&app);
        import.open(THEME.as_bytes());
        app.stores
            .settings
            .update(|s| "linen".clone_into(&mut s.appearance.theme_id));
        drop(import);
        assert_eq!((on(&app).as_str(), own(&app, "trial")), ("linen", None));
    }

    #[test]
    fn a_file_that_is_no_theme_says_why() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let before = on(&app);
        let import = ThemeImport::new(&app);
        assert!(import.open(b"[]").is_none());
        let report = import.report().unwrap();
        assert_eq!(report.outcome, Outcome::Refused);
        assert_eq!(report.lines, ["A theme must be a JSON object."]);
        assert_eq!((on(&app), import.trial().left()), (before, None));
    }

    #[test]
    fn a_deleted_theme_can_be_brought_back() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let import = ThemeImport::new(&app);
        import.open(THEME.as_bytes());
        import.keep();
        delete(&app, "trial");
        assert_eq!((on(&app).as_str(), own(&app, "trial")), ("dusk", None));
        let undo = {
            let ui = app.stores.ui.get();
            let toast = ui.toasts().last().unwrap();
            assert_eq!(toast.message, "Deleted the theme “Trial”");
            Rc::clone(&toast.action.as_ref().unwrap().run)
        };
        undo();
        assert_eq!(own(&app, "trial").as_deref(), Some("Trial"));
    }

    #[test]
    fn a_theme_of_the_app_is_exported_as_a_copy() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let (name, file) = export(&app, find_theme("linen", &[]));
        assert_eq!(name, "linen-copy.snowdrop-theme.json");
        let import = ThemeImport::new(&app);
        assert!(import.open(file.as_bytes()).is_none());
        assert_eq!(on(&app), "linen-copy");
        import.keep();
        let own = app.stores.settings.get().custom_themes[0].to_theme();
        assert_eq!(export(&app, &own).0, "linen-copy.snowdrop-theme.json");
    }
}

mod css {
    use std::time::Duration;

    use snowdrop_view::settings::css::OwnCss;

    use super::*;

    fn applied(app: &Snowdrop) -> String {
        app.stores.settings.get().custom_css.clone()
    }

    const PAUSE: Duration = Duration::from_millis(300);

    #[test]
    fn it_is_applied_after_a_pause_and_stays_when_kept() {
        let mut time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let css = OwnCss::new(&app);
        assert_eq!(css.state(), "Empty");
        css.write("a {}\nb {}");
        assert_eq!(css.state(), "Applying…");
        assert_eq!((applied(&app).as_str(), css.trial().left()), ("", Some(10)));
        time.advance(PAUSE);
        assert_eq!(css.state(), "Applied · 2 lines");
        assert_eq!(applied(&app), "a {}\nb {}");
        css.keep();
        assert_eq!(css.trial().left(), None);

        // That is what a revert goes back to from now on.
        css.write("c {}");
        time.advance(PAUSE);
        assert_eq!(applied(&app), "c {}");
        css.revert();
        assert_eq!(applied(&app), "a {}\nb {}");
        assert_eq!(css.draft(), "a {}\nb {}");
        // Back at what was kept there is nothing to try.
        css.write("c {}");
        css.write("a {}\nb {}");
        assert_eq!(css.trial().left(), None);
    }

    #[test]
    fn it_goes_back_by_itself_and_each_change_starts_the_time_again() {
        let mut time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let css = OwnCss::new(&app);
        css.write("a {}");
        time.advance(Duration::from_secs(8));
        css.write("b {}");
        assert_eq!(css.trial().left(), Some(10));
        time.advance(Duration::from_secs(9));
        assert_eq!(applied(&app), "b {}");
        time.advance(Duration::from_secs(1));
        assert_eq!((applied(&app), css.draft()), (String::new(), String::new()));
        let ui = app.stores.ui.get();
        let toast = ui.toasts().last().unwrap();
        assert_eq!(toast.message, "Custom CSS reverted: it was not kept");
    }

    #[test]
    fn leaving_the_page_takes_it_back_but_not_what_was_taken_out() {
        let mut time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let css = OwnCss::new(&app);
        css.write("a {}");
        time.advance(PAUSE);
        css.write("b {}");
        drop(css);
        assert_eq!(applied(&app), "");
        time.advance(PAUSE);
        assert_eq!(applied(&app), "");

        app.stores.settings.update(|s| s.custom_css = "a {}".into());
        let css = OwnCss::new(&app);
        css.write("");
        drop(css);
        assert_eq!(applied(&app), "");
    }

    #[test]
    fn too_much_is_refused_and_what_loads_something_is_named() {
        let mut time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let css = OwnCss::new(&app);
        css.write("a {}");
        css.keep();
        css.write(&"x".repeat(100_001));
        assert!(
            css.problem()
                .unwrap()
                .starts_with("That CSS is too large (100 kB max)")
        );
        time.advance(PAUSE);
        assert_eq!((applied(&app), css.draft()), ("a {}".into(), "a {}".into()));
        css.write("@import 'https://example.com/a.css';");
        assert!(
            css.problem()
                .unwrap()
                .contains("can’t load anything from the internet")
        );
        css.clear();
        assert_eq!((applied(&app), css.problem()), (String::new(), None));
    }
}

mod profile {
    use std::rc::Rc;
    use std::sync::Arc;

    use snowdrop_core::backend::{AvatarChange, Media, ProfileUpdate};
    use snowdrop_core::error::{Error, ErrorKind};
    use snowdrop_core::testing::FakeBackend;
    use snowdrop_domain::contact::Contact;
    use snowdrop_view::settings::profile::{Field, ProfileEdits, Shown};

    use super::*;

    struct Fixture {
        time: TestRuntime,
        app: Rc<Snowdrop>,
        backend: Rc<FakeBackend>,
        edits: ProfileEdits,
    }

    fn sam() -> Contact {
        Contact {
            profile_given_name: Some("Sam".to_owned()),
            profile_family_name: Some("Park".to_owned()),
            about: Some("Out on the water".to_owned()),
            about_emoji: Some("🛶".to_owned()),
            is_self: true,
            ..common::me()
        }
    }

    fn photo() -> Media {
        Media {
            content_type: "image/jpeg".to_owned(),
            bytes: Arc::from(b"new".as_slice()),
        }
    }

    impl Fixture {
        fn new() -> Self {
            let time = TestRuntime::starting_at(NOW);
            let spaces = json!({"spaces": {}, "rail": []});
            let (app, backend) = app_of(&time, &spaces, [Feature::Profile]);
            app.stores.session.update(|s| s.me = Some(sam()));
            let edits = ProfileEdits::new(&app);
            Self {
                time,
                app,
                backend,
                edits,
            }
        }

        fn now(&self) -> Shown {
            self.edits.now().unwrap()
        }
    }

    #[test]
    fn it_shows_what_is_saved_until_something_is_typed() {
        let f = Fixture::new();
        let now = f.now();
        let texts = [&now.given_name, &now.family_name, &now.about, &now.emoji];
        assert_eq!(texts, ["Sam", "Park", "Out on the water", "🛶"]);
        assert!(!now.is_changed && !now.can_save());
        f.edits.write(Field::GivenName, "Sam ");
        assert!(!f.now().is_changed, "it would be saved as it is");
        f.edits.write(Field::GivenName, "Samir");
        assert!(f.now().can_save());
        // What was not touched follows the phone.
        let elsewhere = Contact {
            profile_family_name: Some("Parker".to_owned()),
            ..sam()
        };
        f.app.stores.session.update(|s| s.me = Some(elsewhere));
        let now = f.now();
        assert_eq!([&now.given_name, &now.family_name], ["Samir", "Parker"]);
        f.edits.discard();
        assert_eq!(f.now().given_name, "Sam");
        assert!(!f.now().is_changed);
    }

    #[test]
    fn nobody_is_there_before_the_connection() {
        let f = Fixture::new();
        f.app.stores.session.update(|s| s.me = None);
        assert!(f.edits.now().is_none());
    }

    #[test]
    fn a_first_name_is_needed() {
        let f = Fixture::new();
        f.edits.write(Field::GivenName, "  ");
        let now = f.now();
        assert!(now.is_changed && now.needs_name && !now.can_save());
        assert_eq!(now.face.initials, "SP");
    }

    #[test]
    fn a_text_ends_where_signal_would_cut_it() {
        let f = Fixture::new();
        f.edits.write(Field::GivenName, &"a".repeat(12));
        assert_eq!(f.now().left(Field::GivenName), None);
        f.edits.write(Field::GivenName, &"a".repeat(13));
        let left = f.now().left(Field::GivenName).unwrap();
        assert_eq!((left.count, left.is_little), (13, false));
        f.edits.write(Field::GivenName, &"a".repeat(30));
        assert_eq!(f.now().given_name.len(), 26);
        let left = f.now().left(Field::GivenName).unwrap();
        assert_eq!((left.count, left.is_little), (0, true));
        // Bytes run out first: 25 each.
        f.edits.write(Field::FamilyName, &"👨‍👩‍👧‍👦".repeat(6));
        let now = f.now();
        assert_eq!(now.family_name.len(), 125);
        let left = now.left(Field::FamilyName).unwrap();
        assert_eq!((left.count, left.is_little), (3, true));
        f.edits.write(Field::About, "two\r\nlines");
        assert_eq!(f.now().about, "twolines");
    }

    #[test]
    fn an_emoji_goes_with_the_text_about_them() {
        let f = Fixture::new();
        f.edits.pick_emoji("🌊🌊");
        assert_eq!(f.now().emoji, "🌊");
        f.edits.write(Field::About, "");
        assert_eq!(f.now().emoji, "");
        f.edits.write(Field::About, "Back");
        assert_eq!(f.now().emoji, "", "it was given up with the text");
    }

    #[test]
    fn a_photo_waits_to_be_saved() {
        let f = Fixture::new();
        f.edits.photo(None);
        let now = f.now();
        assert!(now.is_busy());
        assert_eq!(now.status(), "Preparing photo…");
        f.edits.photo(Some(Ok(photo())));
        let now = f.now();
        assert_eq!(now.photo, Some(photo()));
        assert!(now.can_save());
        f.edits.remove_photo();
        let now = f.now();
        assert!(now.photo.is_none() && now.face.portrait.is_none() && now.can_save());
        f.edits.photo(Some(Err("Not a picture.".to_owned())));
        assert_eq!(f.now().problem.as_deref(), Some("Not a picture."));
        f.edits.open();
        assert_eq!(f.now().problem, None);
    }

    #[test]
    fn saving_sends_all_of_it_once() {
        let mut f = Fixture::new();
        f.edits.write(Field::GivenName, " Samir ");
        f.edits.remove_photo();
        let slow = f.backend.update_profile.held();
        f.edits.save();
        f.edits.save();
        f.time.settle();
        assert!(f.now().is_saving());
        let update = ProfileUpdate {
            given_name: "Samir".to_owned(),
            family_name: "Park".to_owned(),
            about: "Out on the water".to_owned(),
            about_emoji: "🛶".to_owned(),
            avatar: AvatarChange::Remove,
        };
        let asked = f.backend.take_asked();
        let sent = asked.iter().filter(|asked| asked.starts_with("profile"));
        assert_eq!(sent.collect::<Vec<_>>(), [&format!("profile {update:?}")]);
        let saved = Contact {
            profile_given_name: Some("Samir".to_owned()),
            ..sam()
        };
        slow.send(Ok(saved)).unwrap();
        f.time.settle();
        let now = f.now();
        assert_eq!((now.given_name.as_str(), now.status()), ("Samir", "Saved."));
        assert!(!now.is_changed);
        f.edits.write(Field::GivenName, "Sam");
        assert_eq!(f.now().status(), "");
    }

    #[test]
    fn what_cannot_be_saved_stays() {
        let mut f = Fixture::new();
        f.edits.write(Field::GivenName, "Samir");
        let refused = Err(Error::new(ErrorKind::Io, ""));
        f.backend.update_profile.once(refused);
        f.edits.save();
        f.time.settle();
        let now = f.now();
        assert_eq!(
            now.problem.as_deref(),
            Some("Couldn't save your profile. Check your connection and try again.")
        );
        assert!(now.can_save());
        assert_eq!(now.given_name, "Samir");
    }
}

mod blocked {
    use snowdrop_core::stores::views::TitleOrder;
    use snowdrop_domain::ConversationId;
    use snowdrop_domain::contact::Contact;
    use snowdrop_domain::conversation::Conversation;
    use snowdrop_view::settings::blocked::{Blocked, Entry};

    use super::*;

    fn names(entries: &[Entry]) -> Vec<[&str; 2]> {
        entries
            .iter()
            .map(|entry| [entry.name.as_str(), entry.detail.as_str()])
            .collect()
    }

    fn block(app: &Snowdrop, id: &str, name: &str, blocked: bool) {
        let contact = Contact {
            id: id.into(),
            name: name.to_owned(),
            blocked,
            ..Contact::default()
        };
        app.stores.contacts.update(|c| c.upsert(contact));
    }

    #[test]
    fn people_and_groups_are_listed_by_name() {
        let time = TestRuntime::starting_at(NOW);
        let (app, _) = app_of(&time, &json!({"spaces": {}, "rail": []}), []);
        let order = TitleOrder::new("en").unwrap();
        assert!(Blocked::of(&app, &order).is_empty());
        block(&app, "b", "Zelda", true);
        block(&app, "a", "émile", true);
        block(&app, "c", "Bram", false);
        let crew = ConversationId::group("g");
        let group = Conversation {
            blocked: true,
            ..Conversation::group(crew.clone(), "Old crew", vec!["b".into()])
        };
        app.stores.conversations.update(|c| c.upsert(group));
        let all = Blocked::of(&app, &order);
        assert_eq!(names(&all.people), [["émile", ""], ["Zelda", ""]]);
        assert_eq!(names(&all.groups), [["Old crew", "Group, 1 member"]]);

        // The focus goes on to what is beside the one that left.
        let ids: Vec<_> = all.people.iter().map(|entry| entry.chat.clone()).collect();
        block(&app, "a", "émile", false);
        let now = Blocked::of(&app, &order);
        assert_eq!(now.beside(&all, &ids[0]).as_ref(), Some(&ids[1]));
        app.stores
            .conversations
            .update(|c| c.remove_many(std::slice::from_ref(&crew)));
        let last = Blocked::of(&app, &order);
        assert_eq!(last.beside(&all, &crew).as_ref(), Some(&ids[1]));
        block(&app, "b", "Zelda", false);
        let none = Blocked::of(&app, &order);
        assert_eq!(none.beside(&last, &ids[1]), None);
    }
}
