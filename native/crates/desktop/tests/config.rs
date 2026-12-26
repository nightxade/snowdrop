//! The settings in a real folder.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use common::{eventually, on_a_window, quiet, runtime};
use snowdrop_core::Store;
use snowdrop_core::config::{ConfigFiles, ConfigPath, ConfigSync, WriteOutcome};
use snowdrop_core::stores::settings::Settings;
use snowdrop_desktop::{ConfigFolder, Worker};

const QUIET: Duration = Duration::from_millis(20);

fn open(worker: Worker, folder: &Path) -> Rc<ConfigFolder> {
    ConfigFolder::open(&runtime(), worker, folder.to_owned(), QUIET).unwrap()
}

#[test]
fn what_others_change_is_reported_and_what_is_written_here_is_not() {
    on_a_window(|worker| async {
        let folder = tempfile::tempdir().unwrap();
        let config = open(worker, folder.path());
        let seen: Rc<RefCell<Vec<String>>> = Rc::default();
        let into = Rc::clone(&seen);
        let _watch = config.changes().subscribe(move |now| {
            into.borrow_mut()
                .push(now.css.text.clone().unwrap_or_default());
        });
        let css = |text: &str, base: Option<&str>| {
            config.write(ConfigPath::Css, text.to_owned(), base.map(str::to_owned))
        };
        assert_eq!(css("a {}", None).await.unwrap(), WriteOutcome::Written);
        quiet().await;
        assert!(seen.borrow().is_empty());

        let file = folder.path().join("custom.css");
        fs::write(&file, "b {}").unwrap();
        eventually("the change", || !seen.borrow().is_empty()).await;
        assert_eq!(*seen.borrow(), ["b {}"]);

        // Written over what is no longer there.
        let WriteOutcome::Conflict(there) = css("c {}", Some("a {}")).await.unwrap() else {
            panic!("no conflict");
        };
        assert_eq!(there.raw.as_deref(), Some("b {}"));
        let gone = config.remove(ConfigPath::Css, Some("b {}".to_owned()));
        assert_eq!(gone.await.unwrap(), WriteOutcome::Written);
        assert!(!file.exists() && config.read().css.raw.is_none());
    });
}

#[test]
fn a_theme_goes_into_its_own_folder_and_no_other() {
    on_a_window(|worker| async {
        let folder = tempfile::tempdir().unwrap();
        let config = open(worker, folder.path());
        let put = |name: &str| {
            let path = ConfigPath::Theme(name.to_owned());
            config.write(path, "{}".to_owned(), None)
        };
        put("mine.json").await.unwrap();
        assert!(folder.path().join("themes/mine.json").exists());
        assert_eq!(config.read().themes["mine.json"].raw.as_deref(), Some("{}"));
        assert!(put("../../away.json").await.is_err());
    });
}

#[test]
fn the_settings_follow_the_files_and_the_files_the_settings() {
    on_a_window(|worker| async {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("config.json");
        let sized = |size: u8| format!(r#"{{"version":1,"appearance":{{"fontSize":{size}}}}}"#);
        fs::write(&file, sized(18)).unwrap();
        let config = open(worker, folder.path());
        let settings = Store::new(Settings::default());
        let notices: Rc<RefCell<Vec<String>>> = Rc::default();
        let into = Rc::clone(&notices);
        let notify = move |notice| into.borrow_mut().push(notice);
        let sync = ConfigSync::new(&runtime(), &settings, config, notify);
        assert_eq!(settings.get().appearance.font_size, 18);
        fs::write(&file, sized(20)).unwrap();
        eventually("the new size", || settings.get().appearance.font_size == 20).await;
        settings.update(|s| s.appearance.font_size = 16);
        sync.flush().await;
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains(r#""fontSize": 16"#)
        );
        assert!(notices.borrow().is_empty());
    });
}
