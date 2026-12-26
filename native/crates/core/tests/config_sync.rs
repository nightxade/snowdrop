//! The settings and the config files, kept in step.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use snowdrop_core::Store;
use snowdrop_core::config::{ConfigSync, Extra, Sections, serialise};
use snowdrop_core::records::Json;
use snowdrop_core::stores::settings::{Appearance, Settings};
use snowdrop_core::testing::{MemoryConfig, TestRuntime};
use snowdrop_theme::ThemeKind;
use snowdrop_theme::custom::CustomTheme;
use snowdrop_theme::engine::Shell;

const SETTLE: u64 = 750;

fn mine(id: &str, accent: &str) -> CustomTheme {
    let tokens = [
        ("accent", accent),
        ("bg-chat", "#101010"),
        ("text", "#f0f0f0"),
    ];
    CustomTheme {
        id: id.to_owned(),
        name: id.to_owned(),
        kind: ThemeKind::Dark,
        tokens: tokens.map(|(k, v)| (k.to_owned(), v.to_owned())).to_vec(),
        css: String::new(),
    }
}

fn theme(id: &str, accent: &str) -> String {
    mine(id, accent).export()
}

fn look(fields: &str) -> String {
    format!(r#"{{"version":1,"appearance":{{{fields}}}}}"#)
}

struct Fixture {
    time: TestRuntime,
    files: Rc<MemoryConfig>,
    settings: Store<Settings>,
    sync: Option<ConfigSync>,
    notices: Rc<RefCell<Vec<String>>>,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        Self::with(Settings::default(), files)
    }

    fn with(settings: Settings, there: &[(&str, &str)]) -> Self {
        let time = TestRuntime::starting_at(0);
        let files = Rc::new(MemoryConfig::default());
        for (name, text) in there {
            files.put(&[(name, Some(text))]);
        }
        let settings = Store::new(settings);
        let notices: Rc<RefCell<Vec<String>>> = Rc::default();
        let into = Rc::clone(&notices);
        let notify = move |notice| into.borrow_mut().push(notice);
        let sync = ConfigSync::new(&time.runtime, &settings, Rc::clone(&files) as _, notify);
        Self {
            time,
            files,
            settings,
            sync: Some(sync),
            notices,
        }
    }

    fn wait(&mut self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
        self.time.settle();
    }

    /// Long enough for a write, not for a file to count as bad.
    fn written(&mut self) -> Vec<String> {
        self.wait(200);
        self.files.take_calls()
    }

    fn flush(&mut self) {
        let done = self.sync.as_ref().unwrap().flush();
        self.time.block_on(done);
    }

    fn look(&self) -> Appearance {
        self.settings.get().appearance.clone()
    }

    fn theme_id(&self) -> String {
        self.look().theme_id
    }

    fn accent(&self) -> Option<String> {
        self.look().accent
    }

    fn set(&self, change: impl FnOnce(&mut Settings)) {
        self.settings.update(change);
    }

    fn set_accent(&self, accent: &str) {
        self.set(|s| s.appearance.accent = Some(accent.to_owned()));
    }

    fn pick(&self, theme: &str) {
        self.set(|s| theme.clone_into(&mut s.appearance.theme_id));
    }

    fn themes(&self) -> Vec<String> {
        let settings = self.settings.get();
        settings
            .custom_themes
            .iter()
            .map(|t| t.id.clone())
            .collect()
    }

    /// The accent of an imported theme.
    fn token(&self, id: &str) -> String {
        let settings = self.settings.get();
        let theme = settings.custom_themes.iter().find(|t| t.id == id).unwrap();
        let mut tokens = theme.tokens.iter();
        tokens.find(|(name, _)| name == "accent").unwrap().1.clone()
    }

    fn notices(&self) -> Vec<String> {
        self.notices.borrow().clone()
    }

    /// What `config.json` holds at `section.field`.
    fn stored(&self, section: &str, field: &str) -> Option<Json> {
        let json = Json::parse(&self.files.text("config.json")?)?;
        json.get(section)?.get(field).cloned()
    }

    fn stored_text(&self, section: &str, field: &str) -> Option<String> {
        self.stored(section, field)?.as_str().map(str::to_owned)
    }

    /// Every theme shown from now on.
    fn watch_theme(&self) -> (Rc<RefCell<Vec<String>>>, snowdrop_core::Subscription) {
        let seen: Rc<RefCell<Vec<String>>> = Rc::default();
        let into = Rc::clone(&seen);
        let watch = self.settings.watch(
            |s| s.appearance.theme_id.clone(),
            move |id| into.borrow_mut().push(id.clone()),
        );
        (seen, watch)
    }
}

fn on_wallbash(accent: &str) -> Fixture {
    Fixture::new(&[
        ("config.json", &look(r#""themeId":"wallbash""#)),
        ("themes/wallbash.json", &theme("wallbash", accent)),
    ])
}

// At the start

#[test]
fn the_files_are_applied_and_nothing_is_written_for_it() {
    let mut f = Fixture::new(&[
        (
            "config.json",
            &look(r##""accent":"#00ff00","fontSize":18"##),
        ),
        ("custom.css", "body { color: red; }"),
        ("themes/mine.json", &theme("mine", "#aa3300")),
    ]);
    let look = f.look();
    assert_eq!(
        (look.accent.as_deref(), look.font_size),
        (Some("#00ff00"), 18)
    );
    assert_eq!(f.settings.get().custom_css, "body { color: red; }");
    assert_eq!(f.themes(), ["mine"]);
    assert!(f.written().is_empty() && f.notices().is_empty());
}

#[test]
fn a_tool_can_supply_a_theme_and_select_it() {
    let f = on_wallbash("#aa3300");
    assert_eq!(f.theme_id(), "wallbash");
}

#[test]
fn an_empty_folder_changes_nothing() {
    let mut f = Fixture::new(&[]);
    assert!(*f.settings.get() == Settings::default());
    assert!(f.written().is_empty() && f.notices().is_empty());
}

// Edits made outside

#[test]
fn an_edit_applies_at_once_and_the_file_stays_as_it_was_written() {
    let mut f = Fixture::new(&[("config.json", &look(""))]);
    let by_hand = r##"{ "appearance": {"accent":"#ff00ff"} }"##;
    f.files.outside("config.json", Some(by_hand));
    assert_eq!(f.accent().as_deref(), Some("#ff00ff"));
    assert!(f.written().is_empty());
    assert_eq!(f.files.text("config.json").unwrap(), by_hand);
}

#[test]
fn css_is_sanitised() {
    let f = Fixture::new(&[]);
    let css = "@import url(https://evil.example/x.css);\na { color: red; }";
    f.files.outside("custom.css", Some(css));
    let clean = f.settings.get().custom_css.clone();
    assert!(clean.contains("color: red") && !clean.contains("evil"));
}

#[test]
fn a_selected_theme_file_that_changes_repaints() {
    let f = on_wallbash("#111111");
    let new = theme("wallbash", "#222222");
    f.files.outside("themes/wallbash.json", Some(&new));
    assert_eq!(f.token("wallbash"), "#222222");
    assert_eq!(f.theme_id(), "wallbash");
}

#[test]
fn a_named_theme_takes_effect_when_its_file_appears() {
    let f = Fixture::new(&[("config.json", &look(r#""themeId":"wallbash""#))]);
    assert_eq!(f.theme_id(), "dusk");
    let new = theme("wallbash", "#aa3300");
    f.files.outside("themes/wallbash.json", Some(&new));
    assert_eq!(f.theme_id(), "wallbash");
}

#[test]
fn a_selected_theme_that_disappears_becomes_dusk_and_returns_with_its_file() {
    let mut f = on_wallbash("#aa3300");
    f.files.outside("themes/wallbash.json", None);
    // Not at once: a tool may be replacing the file.
    f.wait(SETTLE - 1);
    assert_eq!(f.theme_id(), "wallbash");
    assert!(f.notices().is_empty());
    f.wait(1);
    assert_eq!(f.theme_id(), "dusk");
    assert!(f.themes().is_empty());
    let notices = f.notices();
    assert!(notices.len() == 1 && notices[0].contains("\"wallbash\""));
    // The fallback does not go into the file.
    assert!(f.written().is_empty());
    let back = theme("wallbash", "#aa3300");
    f.files.outside("themes/wallbash.json", Some(&back));
    assert_eq!(f.theme_id(), "wallbash");
    // Gone again is told again.
    f.files.outside("themes/wallbash.json", None);
    f.wait(SETTLE);
    assert_eq!(f.notices().len(), 2);
}

#[test]
fn a_theme_that_is_not_selected_goes_with_its_file() {
    let files = [("themes/a.json", theme("a", "#aa3300"))];
    let mut f = Fixture::new(&files.each_ref().map(|(n, t)| (*n, t.as_str())));
    f.files.outside("themes/a.json", None);
    assert!(f.themes().is_empty());
    f.wait(SETTLE);
    assert!(f.notices().is_empty());
}

#[test]
fn naming_another_theme_selects_it() {
    let f = Fixture::new(&[
        ("themes/a.json", &theme("a", "#aa3300")),
        ("themes/b.json", &theme("b", "#aa3300")),
    ]);
    let named = look(r#""themeId":"b""#);
    f.files.outside("config.json", Some(&named));
    assert_eq!(f.theme_id(), "b");
}

#[test]
fn a_file_whose_theme_gets_another_id_keeps_its_place() {
    let f = Fixture::new(&[
        ("themes/a.json", &theme("a", "#aa3300")),
        ("themes/b.json", &theme("b", "#aa3300")),
    ]);
    let renamed = theme("z", "#aa3300");
    f.files.outside("themes/a.json", Some(&renamed));
    assert_eq!(f.themes(), ["z", "b"]);
}

// Bad files

#[test]
fn a_bad_config_keeps_the_last_good_values_and_is_told_once() {
    let mut f = Fixture::new(&[("config.json", &look(r##""accent":"#00ff00""##))]);
    for _ in 0..2 {
        f.files.outside("config.json", Some(r#"{ "appearance": "#));
        f.wait(SETTLE);
        f.wait(SETTLE);
    }
    assert_eq!(f.accent().as_deref(), Some("#00ff00"));
    let told = "config.json is not valid JSON. Snowdrop keeps its last good settings.";
    assert_eq!(f.notices(), [told]);
    let good = look(r##""accent":"#0000ff""##);
    f.files.outside("config.json", Some(&good));
    assert_eq!(f.accent().as_deref(), Some("#0000ff"));
    // Bad again after it was fine is news.
    f.files.outside("config.json", Some("{"));
    f.wait(SETTLE);
    assert_eq!(f.notices().len(), 2);
}

#[test]
fn a_bad_theme_is_named_and_the_one_it_had_stays() {
    let mut f = Fixture::new(&[("themes/t.json", &theme("t", "#123456"))]);
    let no_token = r#"{"id":"bad","name":"Bad","tokens":{"nope":"x"}}"#;
    f.files.outside("themes/bad.json", Some(no_token));
    f.files.outside("themes/t.json", Some("{broken"));
    // A built-in id is not for the taking.
    let dusk = theme("dusk", "#123456");
    f.files.outside("themes/dusk.json", Some(&dusk));
    f.wait(SETTLE);
    let notices = f.notices().join("\n");
    for name in ["themes/bad.json", "themes/t.json", "themes/dusk.json"] {
        assert!(notices.contains(name), "{name}: {notices}");
    }
    assert_eq!(f.themes(), ["t"]);
    assert_eq!(f.token("t"), "#123456");
}

#[test]
fn two_files_cannot_have_the_same_theme() {
    let f = Fixture::new(&[
        ("themes/a.json", &theme("same", "#111111")),
        ("themes/b.json", &theme("same", "#222222")),
    ]);
    assert_eq!(f.token("same"), "#111111");
    let told = r#"themes/b.json: the theme id "same" is already used by themes/a.json."#;
    assert_eq!(f.notices(), [told]);
}

#[test]
fn a_write_in_progress_is_not_told() {
    let mut f = on_wallbash("#111111");
    let full = theme("wallbash", "#222222");
    for part in ["", &full[..full.len() / 2]] {
        f.files.outside("themes/wallbash.json", Some(part));
        f.files
            .outside("config.json", Some(r#"{ "appearance": { "acc"#));
        f.wait(100);
        assert_eq!(
            (f.theme_id(), f.token("wallbash")),
            ("wallbash".into(), "#111111".into())
        );
    }
    f.files.outside("themes/wallbash.json", Some(&full));
    let whole = look(r##""themeId":"wallbash","accent":"#0000ff""##);
    f.files.outside("config.json", Some(&whole));
    f.wait(SETTLE * 3);
    assert!(f.notices().is_empty());
    assert_eq!(f.token("wallbash"), "#222222");
    assert_eq!(f.accent().as_deref(), Some("#0000ff"));
}

#[test]
fn replacing_the_selected_theme_never_shows_dusk() {
    let mut f = on_wallbash("#111111");
    let (seen, _watch) = f.watch_theme();
    f.files.outside("themes/wallbash.json", None);
    f.wait(100);
    let new = theme("wallbash", "#333333");
    f.files.outside("themes/wallbash.json", Some(&new));
    f.wait(SETTLE * 3);
    assert!(f.notices().is_empty());
    assert_eq!(*seen.borrow(), ["wallbash"]);
    assert_eq!(f.token("wallbash"), "#333333");
}

#[test]
fn a_config_that_comes_before_its_theme_never_shows_dusk() {
    let mut f = Fixture::new(&[("themes/other.json", &theme("other", "#111111"))]);
    f.pick("other");
    f.written();
    let (seen, _watch) = f.watch_theme();
    let named = look(r#""themeId":"wallbash""#);
    f.files.outside("config.json", Some(&named));
    f.wait(100);
    let new = theme("wallbash", "#111111");
    f.files.outside("themes/wallbash.json", Some(&new));
    f.wait(SETTLE * 3);
    assert!(f.notices().is_empty());
    assert_eq!(*seen.borrow(), ["other", "wallbash"]);
}

#[test]
fn a_missing_theme_is_told_once() {
    let mut f = Fixture::new(&[("config.json", &look(r#""themeId":"wallbash""#))]);
    f.wait(SETTLE);
    assert_eq!(f.notices().len(), 1);
    let again = look(r#""themeId":"wallbash","fontSize":18"#);
    f.files.outside("config.json", Some(&again));
    f.wait(SETTLE);
    assert_eq!(f.look().font_size, 18);
    assert_eq!(f.notices().len(), 1);
}

#[test]
fn notes_on_ignored_settings_are_told_once() {
    let f = Fixture::new(&[("config.json", &look(r#""fontScale":1.2"#))]);
    let again = look(r#""fontScale":1.3"#);
    f.files.outside("config.json", Some(&again));
    let told = "config.json: Ignored appearance.fontScale: replaced by appearance.fontSize.";
    assert_eq!(f.notices(), [told]);
}

// Changes in the app

#[test]
fn a_burst_of_changes_is_written_once_and_not_taken_for_an_edit() {
    let mut f = Fixture::new(&[("config.json", &look(""))]);
    f.set_accent("#abcdef");
    f.wait(100);
    f.set(|s| s.appearance.font_size = 18);
    f.wait(149);
    assert!(f.files.take_calls().is_empty());
    f.wait(1);
    assert_eq!(f.files.take_calls(), ["write config.json"]);
    assert_eq!(f.stored_text("appearance", "accent").unwrap(), "#abcdef");
    assert_eq!(f.stored("appearance", "fontSize"), Some(Json::from(18u8)));
    f.wait(2000);
    assert!(f.files.take_calls().is_empty() && f.notices().is_empty());
}

#[test]
fn unknown_keys_in_the_file_are_kept() {
    let mut f = Fixture::new(&[("config.json", r#"{"mine":{"keep":true}}"#)]);
    f.set(|s| s.behaviour.markdown = false);
    f.written();
    assert_eq!(f.stored("mine", "keep"), Some(Json::from(true)));
    assert_eq!(f.stored("behaviour", "markdown"), Some(Json::from(false)));
}

#[test]
fn the_file_keeps_the_theme_the_user_picked_while_dusk_stands_in() {
    let mut f = on_wallbash("#aa3300");
    f.files.outside("themes/wallbash.json", None);
    f.wait(SETTLE);
    f.set_accent("#abcdef");
    f.written();
    assert_eq!(f.stored_text("appearance", "accent").unwrap(), "#abcdef");
    assert_eq!(f.stored_text("appearance", "themeId").unwrap(), "wallbash");
    f.pick("linen");
    f.written();
    assert_eq!(f.stored_text("appearance", "themeId").unwrap(), "linen");
}

#[test]
fn an_edit_that_landed_before_the_write_is_not_lost() {
    let mut f = Fixture::new(&[("config.json", &look(r##""accent":"#111111","zoom":1.5"##))]);
    f.set(|s| {
        s.appearance.accent = Some("#333333".to_owned());
        s.appearance.font_size = 18;
        s.set_keybind("mine", Some("A"));
        s.set_plugin_enabled("vim-mode", true);
    });
    let edited = r##"{"appearance":{"accent":"#222222","zoom":1.25,"shell":"tui"},
        "keybinds":{"theirs":"B"},"plugins":{"clear-urls":{"enabled":true}}}"##;
    f.files.put(&[("config.json", Some(edited))]);
    f.written();
    let settings = f.settings.get().clone();
    let look = &settings.appearance;
    assert_eq!(look.accent.as_deref(), Some("#333333"), "the user's wins");
    assert_eq!((look.font_size, look.shell), (18, Shell::Tui));
    assert_eq!(look.zoom.to_string(), "1.25");
    assert_eq!(settings.keybinds.len(), 2);
    assert_eq!(settings.plugins.len(), 2);
    let expected = serialise(&Sections::from(&settings), &Extra::default());
    assert_eq!(f.files.text("config.json").unwrap(), expected);
}

#[test]
fn an_edit_reported_while_a_change_waits_does_not_undo_it() {
    let mut f = Fixture::new(&[("config.json", &look(""))]);
    f.set_accent("#333333");
    f.pick("linen");
    let edited = look(r#""zoom":1.25,"themeId":"dusk""#);
    f.files.outside("config.json", Some(&edited));
    assert_eq!(f.accent().as_deref(), Some("#333333"));
    f.written();
    assert_eq!(f.stored_text("appearance", "accent").unwrap(), "#333333");
    assert_eq!(f.stored_text("appearance", "themeId").unwrap(), "linen");
    assert_eq!(f.stored("appearance", "zoom"), Some(Json::from(1.25)));
}

#[test]
fn something_the_user_removed_stays_removed_through_an_edit() {
    let bound = r#"{"keybinds":{"a":"A","b":"B"}}"#;
    let mut f = Fixture::new(&[("config.json", bound)]);
    f.set(|s| s.set_keybind("a", None));
    let edited = r#"{"keybinds":{"a":"A","b":"C"}}"#;
    f.files.put(&[("config.json", Some(edited))]);
    f.written();
    let keybinds = f.settings.get().keybinds.clone();
    assert_eq!(
        keybinds.into_iter().collect::<Vec<_>>(),
        [("b".into(), "C".into())]
    );
}

#[test]
fn css_goes_into_its_file_over_what_is_there() {
    let mut f = Fixture::new(&[("custom.css", "a { color: red; }")]);
    f.set(|s| s.custom_css = "a { color: blue; }".to_owned());
    f.files.put(&[("custom.css", Some("a { color: green; }"))]);
    f.written();
    assert_eq!(f.files.text("custom.css").unwrap(), "a { color: blue; }");
    assert_eq!(f.settings.get().custom_css, "a { color: blue; }");
    // It is written now: another change leaves it alone.
    f.set_accent("#00ff00");
    assert_eq!(f.written(), ["write config.json"]);
}

#[test]
fn an_imported_theme_gets_a_file_and_loses_it_again() {
    let mut f = Fixture::new(&[]);
    f.set(|s| s.save_custom_theme(mine("mine", "#445566")));
    assert_eq!(f.written(), ["write themes/mine.json"]);
    f.set(|s| s.remove_custom_theme("mine"));
    assert_eq!(f.written(), ["remove themes/mine.json"]);
    f.set_accent("#00ff00");
    assert_eq!(f.written(), ["write config.json"]);
    assert_eq!(f.files.text("themes/mine.json"), None);
}

#[test]
fn a_changed_theme_goes_into_the_file_it_came_from() {
    let mut f = Fixture::new(&[("themes/some.json", &theme("wallbash", "#111111"))]);
    f.set(|s| s.custom_themes[0].set_token("accent", "#222222"));
    f.files.put(&[("themes/some.json", Some("{}"))]);
    f.written();
    let expected = theme("wallbash", "#222222");
    assert_eq!(f.files.text("themes/some.json").unwrap(), expected);
    f.set(|s| s.remove_custom_theme("wallbash"));
    f.files.put(&[("themes/some.json", Some("{}"))]);
    f.written();
    assert_eq!(f.files.text("themes/some.json"), None);
}

#[test]
fn a_new_theme_does_not_take_the_file_of_another() {
    let mut f = Fixture::new(&[("themes/mine.json", &theme("other", "#111111"))]);
    f.set(|s| s.save_custom_theme(mine("mine", "#445566")));
    assert_eq!(f.written(), ["write themes/mine-theme.json"]);
}

#[test]
fn plugins_are_switched_in_the_file_and_their_own_settings_stay_out() {
    let mut f = Fixture::new(&[]);
    f.set(|s| {
        s.set_plugin_enabled("vim-mode", true);
        s.set_plugin_setting("keyword-alerts", "keywords", Json::from("dinner"));
        s.connection.account = Some("+15551234567".to_owned());
    });
    f.written();
    let text = f.files.text("config.json").unwrap();
    assert!(text.contains("vim-mode"));
    for private in ["dinner", "keyword-alerts", "+1555"] {
        assert!(!text.contains(private), "{private}");
    }
    // What the file does not say of a plugin is not a reason to forget its settings.
    f.files.outside("config.json", Some("{}"));
    let plugins = f.settings.get().plugins.clone();
    assert_eq!(plugins.keys().collect::<Vec<_>>(), ["keyword-alerts"]);
}

#[test]
fn a_private_setting_writes_no_file() {
    let mut f = Fixture::new(&[]);
    f.set(|s| s.connection.account = Some("+15551234567".to_owned()));
    assert!(f.written().is_empty());
}

#[test]
fn a_flush_writes_now_and_a_failed_write_is_told_once_and_tried_again() {
    let mut f = Fixture::new(&[]);
    f.files.broken.replace(Some("disk full"));
    f.set_accent("#abcdef");
    f.wait(200);
    f.set_accent("#abcde0");
    f.wait(200);
    let told =
        "Snowdrop could not save its settings to the config folder (disk full). It will try again.";
    assert_eq!(f.notices(), [told]);
    f.files.broken.take();
    f.flush();
    assert_eq!(f.stored_text("appearance", "accent").unwrap(), "#abcde0");
    f.files.broken.replace(Some("disk full"));
    f.set_accent("#abcde1");
    f.flush();
    assert_eq!(f.notices().len(), 2);
}

#[test]
fn it_ends_when_dropped() {
    let mut f = Fixture::new(&[]);
    f.set_accent("#abcdef");
    f.sync = None;
    f.set_accent("#abcde0");
    assert!(f.written().is_empty());
    let edited = look(r##""accent":"#111111""##);
    f.files.outside("config.json", Some(&edited));
    assert_eq!(f.accent().as_deref(), Some("#abcde0"));
}

#[test]
fn a_removed_or_bad_file_is_written_over_by_the_next_change() {
    let mut f = Fixture::new(&[("config.json", &look(""))]);
    f.files.outside("config.json", None);
    f.set_accent("#abcdef");
    f.written();
    assert_eq!(f.stored_text("appearance", "accent").unwrap(), "#abcdef");
    f.files.outside("config.json", Some("{ nope"));
    f.set_accent("#abcde0");
    f.written();
    assert_eq!(f.stored_text("appearance", "accent").unwrap(), "#abcde0");
    f.wait(SETTLE);
    assert!(f.notices().is_empty(), "it is fine again");
}

#[test]
fn settings_that_are_not_in_the_files_yet_are_written_at_the_start() {
    let theme_only_here = Settings {
        custom_themes: vec![mine("mine", "#445566")],
        ..Settings::default()
    };
    let mut f = Fixture::with(theme_only_here, &[]);
    assert_eq!(f.written(), ["write themes/mine.json"]);
}
