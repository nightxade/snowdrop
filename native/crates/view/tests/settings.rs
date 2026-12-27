//! The settings: what is where, and finding it.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::collections::HashSet;

use common::app::app_of;
use serde::Deserialize;
use serde_json::json;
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
