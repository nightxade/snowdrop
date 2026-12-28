//! What the app is made of.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::collections::HashSet;
use std::rc::Rc;

use common::app::app_on;
use serde_json::json;
use snowdrop_core::signal_cli::Installed;
use snowdrop_core::testing::{FakeSignalCli, TestRuntime};
use snowdrop_theme::THEME_CREDITS;
use snowdrop_view::settings::about::{LEGAL, link_label, packages, signal_cli};

#[test]
fn everything_it_is_built_on_is_named_once_with_its_licence() {
    let all: Vec<_> = packages().collect();
    assert!(all.len() > 50);
    let names: HashSet<_> = all.iter().map(|one| one.name).collect();
    assert_eq!(names.len(), all.len());
    for name in ["gtk4", "GTK", "Inter", "Lucide", "rusqlite"] {
        assert!(names.contains(name), "{name}");
    }
    assert!(all.iter().all(|one| !one.licence.is_empty()));
    assert!(all.iter().all(|one| one.url.starts_with("https://")));
}

#[test]
fn a_link_is_named_after_its_file() {
    let palette = "https://raw.example.com/neovim/main/palette.lua";
    assert_eq!(link_label(palette), "palette.lua");
    assert_eq!(
        link_label("https://www.example.com/docs/colours/#top"),
        "colours"
    );
    assert_eq!(link_label("https://www.example.com/"), "www.example.com");
    for credit in THEME_CREDITS {
        assert!(credit.sources.iter().all(|url| !link_label(url).is_empty()));
    }
}

#[test]
fn it_tells_whose_signal_cli_runs() {
    let mut time = TestRuntime::starting_at(common::NOW);
    let care = Rc::<FakeSignalCli>::default();
    let with = Rc::clone(&care);
    let spaces = json!({"spaces":{},"rail":[]});
    let (app, _) = app_on(&time, &spaces, [], move |parts| {
        parts.signal_cli = Some(with);
    });
    let own = time.block_on(signal_cli(&app)).unwrap();
    assert!(own.about.contains("you installed") && own.release.is_none());
    assert_eq!(own.legal, LEGAL);

    care.installed.replace(Some(Installed {
        version: Some("0.14.1".to_owned()),
        path: "~/signal-cli".to_owned(),
    }));
    let downloaded = time.block_on(signal_cli(&app)).unwrap();
    assert!(
        downloaded
            .about
            .starts_with("Snowdrop downloaded signal-cli 0.14.1 ")
    );
    assert_eq!(
        downloaded.release.as_deref(),
        Some("https://github.com/AsamK/signal-cli/releases/tag/v0.14.1")
    );
    assert_ne!(downloaded.legal, LEGAL);

    let (demo, _) = app_on(&time, &spaces, [], |_| {});
    assert_eq!(time.block_on(signal_cli(&demo)), None);
}
