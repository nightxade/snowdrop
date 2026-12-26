//! Loads stylesheets into GTK and reports what it cannot read. Run by `tests/gtk.rs` on a private
//! display; it refuses any other. No window is ever shown.
//!
//! Arguments: the stylesheets to load. With `--probe <file>` first, it prints the colour a label
//! in an unshown window gets from that sheet, once for each following list of window classes.

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;

use gtk::prelude::*;

fn load(path: &str) -> (gtk::CssProvider, Vec<String>) {
    let provider = gtk::CssProvider::new();
    let errors = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&errors);
    provider.connect_parsing_error(move |_, section, error| {
        let line = section.start_location().lines() + 1;
        seen.borrow_mut().push(format!("{line}: {error}"));
    });
    match std::fs::read_to_string(path) {
        Ok(css) => provider.load_from_string(&css),
        Err(error) => errors.borrow_mut().push(error.to_string()),
    }
    let errors = errors.borrow().clone();
    (provider, errors)
}

fn main() -> ExitCode {
    if std::env::var("GDK_BACKEND").as_deref() != Ok("broadway") {
        eprintln!("only on a private Broadway display");
        return ExitCode::FAILURE;
    }
    if let Err(error) = gtk::init() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, sheet, classes @ ..] = &arguments[..]
        && flag == "--probe"
    {
        probe(sheet, classes);
        return ExitCode::SUCCESS;
    }
    let mut failed = false;
    for path in &arguments {
        for error in load(path).1 {
            println!("{path}:{error}");
            failed = true;
        }
    }
    println!("loaded {}", arguments.len());
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn probe(sheet: &str, classes: &[String]) {
    let (provider, errors) = load(sheet);
    for error in errors {
        println!("error {error}");
    }
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_USER,
    );
    for list in classes {
        let window = gtk::Window::new();
        for class in list.split_whitespace() {
            window.add_css_class(class);
        }
        let label = gtk::Label::new(Some("x"));
        label.add_css_class("sd-probe");
        window.set_child(Some(&label));
        let colour = label.color();
        let byte = |v: f32| (v * 255.0).round();
        println!(
            "{} {} {}",
            byte(colour.red()),
            byte(colour.green()),
            byte(colour.blue())
        );
        window.destroy();
    }
}
