//! GTK itself reads every stylesheet the engine writes: nothing here is taken on trust.

use std::path::PathBuf;
use std::process::Command;

use snowdrop_journey::Display;
use snowdrop_theme::builtin_themes;
use snowdrop_theme::engine::{Appearance, ReducedMotion, Shell};
use snowdrop_theme::gtk_css::{self, Origin};

/// Runs the checking program on a display nobody sees.
fn gtk_check(arguments: &[String]) -> (bool, String) {
    // Cargo builds the examples beside the tests.
    let mut program = std::env::current_exe().expect("this test is a file");
    program.pop();
    program.pop();
    let display = Display::start(800, 600).expect("a private display");
    let mut command = Command::new(program.join("examples/gtk_check"));
    display.attach(&mut command);
    let output = command
        .args(arguments)
        .output()
        .expect("the checking program runs");
    let mut said = String::from_utf8_lossy(&output.stdout).into_owned();
    said.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), said)
}

fn save(folder: &tempfile::TempDir, name: &str, css: &str) -> String {
    let path: PathBuf = folder.path().join(name);
    std::fs::write(&path, css).expect("the sheet is written");
    path.display().to_string()
}

fn loads(sheets: &[(String, String)]) {
    let folder = tempfile::tempdir().expect("a folder");
    let files: Vec<String> = sheets
        .iter()
        .map(|(name, css)| save(&folder, name, css))
        .collect();
    let (ok, said) = gtk_check(&files);
    let count = format!("loaded {}", files.len());
    assert!(ok && said.contains(&count), "{said}");
}

#[test]
fn every_built_in_theme_loads_in_every_shape() {
    let mut sheets = Vec::new();
    for theme in builtin_themes() {
        for (shell, motion, zoom, accent) in [
            (Shell::Standard, ReducedMotion::System, 1.0, None),
            (Shell::Tui, ReducedMotion::On, 0.67, Some("#d4744a")),
        ] {
            let appearance = Appearance {
                theme_id: theme.id.clone(),
                shell,
                reduced_motion: motion,
                zoom,
                accent: accent.map(str::to_owned),
                saturation: 0.5,
                ..Appearance::default()
            };
            let out = gtk_css::stylesheet(&appearance, "", true);
            assert_eq!(out.problems, [], "{}", theme.id);
            sheets.push((format!("{}-{zoom}.css", theme.id), out.elements + &out.css));
        }
    }
    loads(&sheets);
}

/// The fenced blocks of this language.
fn fenced<'a>(text: &'a str, language: &str) -> Vec<&'a str> {
    let open = format!("```{language}\n");
    text.split(&open)
        .skip(1)
        .filter_map(|rest| rest.split_once("```").map(|(block, _)| block))
        .collect()
}

#[test]
fn the_examples_of_the_theming_guide_load() {
    let guide = include_str!("../../../../docs/THEMING.md");
    let mut examples: Vec<String> = fenced(guide, "css")
        .into_iter()
        .map(str::to_owned)
        .collect();
    for block in fenced(guide, "json") {
        let theme: serde_json::Value = serde_json::from_str(block).expect("a theme file");
        examples.push(theme["css"].as_str().unwrap().to_owned());
    }
    assert!(examples.len() >= 2);
    let sheets: Vec<(String, String)> = examples
        .iter()
        .enumerate()
        .map(|(at, css)| {
            let out = gtk_css::translate(css, Origin::Custom, 0.9);
            assert_eq!(out.problems, [], "{css}");
            (format!("guide-{at}.css"), out.elements + &out.css)
        })
        .collect();
    loads(&sheets);
}

/// One sample of everything the translator lets through: GTK must take each.
const EVERYTHING: &str = include_str!("everything.css");

#[test]
fn everything_the_translator_lets_through_loads() {
    let mut sheets = Vec::new();
    for (name, zoom) in [("everything.css", 1.0), ("zoomed.css", 1.8)] {
        let out = gtk_css::translate(EVERYTHING, Origin::Custom, zoom);
        assert_eq!(out.problems, []);
        sheets.push((name.to_owned(), out.elements + &out.css));
    }
    loads(&sheets);
}

/// The check itself must be able to fail.
#[test]
fn gtk_reports_what_it_cannot_read() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = save(&folder, "bad.css", "label {\n  position: absolute;\n}\n");
    let (ok, said) = gtk_check(&[file]);
    assert!(!ok && said.contains("bad.css:2:"), "{said}");
}

/// Custom properties cascade in GTK as on the web, so the TUI values beat a theme's and the
/// window's classes switch them.
#[test]
fn tokens_cascade_in_gtk_as_on_the_web() {
    let folder = tempfile::tempdir().expect("a folder");
    let css = ":root { --c: rgb(1, 0, 0); }\n\
               :root.data-shell-tui { --c: rgb(2, 0, 0); }\n\
               :root:not(.data-reduced-motion-off).still { --c: rgb(3, 0, 0); }\n\
               :root { --c: rgb(4, 0, 0); }\n\
               :root label.sd-probe { color: var(--c); }\n";
    let file = save(&folder, "cascade.css", css);
    let classes = [
        "",
        "data-shell-tui",
        "still",
        "still data-reduced-motion-off",
    ];
    let mut arguments = vec!["--probe".to_owned(), file];
    arguments.extend(classes.map(str::to_owned));
    let (ok, said) = gtk_check(&arguments);
    assert!(ok, "{said}");
    let seen: Vec<&str> = said.lines().filter(|l| l.ends_with(" 0 0")).collect();
    assert_eq!(seen, ["4 0 0", "2 0 0", "3 0 0", "4 0 0"], "{said}");
}
