//! A small window to try the driver and the inspector on.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(
        Some("local.snowdrop.widgets"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    app.connect_activate(|app| {
        snowdrop_inspector::start().expect("the socket is ours alone");
        // Its frames would have the display and the app talk to each other without a question.
        let settings = gtk::Settings::default().expect("there is a display");
        settings.set_gtk_enable_animations(std::env::var_os("SPINS").is_some());
        settings.set_gtk_cursor_blink(false);
        let heard = gtk::Label::builder().css_classes(["heard"]).build();
        let field = gtk::Entry::builder().css_classes(["field"]).build();
        field.connect_activate(glib::clone!(
            #[weak]
            heard,
            move |field| heard.set_text(&field.text())
        ));

        let works = Rc::new(Cell::new(false));
        snowdrop_inspector::waits_while({
            let works = Rc::clone(&works);
            move || works.get()
        });
        let told = heard.downgrade();
        snowdrop_inspector::on_request(move |_| {
            works.set(true);
            let (works, told) = (Rc::clone(&works), told.clone());
            glib::spawn_future_local(async move {
                let work = || std::thread::sleep(Duration::from_millis(300));
                gio::spawn_blocking(work).await.expect("it only sleeps");
                works.set(false);
                if let Some(heard) = told.upgrade() {
                    heard.set_text("worked");
                }
            });
            Box::pin(std::future::ready(Ok(true.into())))
        });

        let choice = gtk::Button::builder()
            .label("Choose")
            .css_classes(["choice"])
            .build();
        let popover = gtk::Popover::builder().child(&choice).build();
        let menu = gtk::MenuButton::builder()
            .popover(&popover)
            .css_classes(["menu"])
            .build();
        choice.connect_clicked(glib::clone!(
            #[weak]
            heard,
            move |_| heard.set_text("chosen")
        ));

        let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for n in 0..200 {
            rows.append(
                &gtk::Label::builder()
                    .label(format!("Row {n}"))
                    .css_classes(["row"])
                    .build(),
            );
        }
        let list = gtk::ScrolledWindow::builder()
            .child(&rows)
            .vexpand(true)
            .css_classes(["list"])
            .build();

        let pair = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        for name in ["one", "other"] {
            let button = gtk::Button::builder()
                .label(name)
                .css_classes([name])
                .build();
            button.connect_clicked(glib::clone!(
                #[weak]
                heard,
                move |_| heard.set_text(name)
            ));
            pair.append(&button);
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        if std::env::var_os("SPINS").is_some() {
            content.append(&spinner());
        }
        content.append(&traps(&heard));
        content.append(&pair);
        content.append(&field);
        content.append(&menu);
        content.append(&heard);
        content.append(&list);
        gtk::ApplicationWindow::builder()
            .application(app)
            .default_width(600)
            .default_height(400)
            .child(&content)
            .build()
            .present();
    });
    app.run()
}

/// How long the buttons of [`traps`] can't be pressed.
const NOT_YET: Duration = Duration::from_millis(400);

/// `.begin` shows buttons that can't be pressed yet: one is busy, one still slides about,
/// and one is under another.
fn traps(heard: &gtk::Label) -> gtk::Fixed {
    let place = gtk::Fixed::new();
    let button = |name: &'static str, x: f64| {
        let button = gtk::Button::builder()
            .label(name)
            .css_classes([name])
            .build();
        button.connect_clicked(glib::clone!(
            #[weak]
            heard,
            move |button| {
                let early = ["data-busy", "moves"].map(|class| button.has_css_class(class));
                heard.set_text(if early.contains(&true) {
                    "too early"
                } else {
                    name
                });
            }
        ));
        place.put(&button, x, 0.0);
        button
    };
    let begin = button("begin", 0.0);
    let (busy, sliding) = (button("busy", 100.0), button("sliding", 200.0));
    let (_covered, cover) = (button("covered", 480.0), button("cover", 480.0));
    let late = [busy.clone(), sliding.clone(), cover.clone()];
    for button in &late {
        button.set_visible(false);
    }
    begin.connect_clicked(glib::clone!(
        #[weak]
        place,
        move |_| {
            for button in &late {
                button.set_visible(true);
            }
            busy.add_css_class("data-busy");
            sliding.add_css_class("moves");
            let since = std::time::Instant::now();
            let (busy, sliding, cover) = (busy.clone(), sliding.clone(), cover.clone());
            place.add_tick_callback(move |place, _| {
                let part = since.elapsed().as_secs_f64() / NOT_YET.as_secs_f64();
                let swing = (part.min(1.0) * 16.0).sin().abs();
                place.move_(&sliding, 200.0 + 200.0 * swing, 0.0);
                if part < 1.0 {
                    return glib::ControlFlow::Continue;
                }
                busy.remove_css_class("data-busy");
                sliding.remove_css_class("moves");
                cover.set_visible(false);
                glib::ControlFlow::Break
            });
        }
    ));
    place
}

/// Turns without end.
fn spinner() -> gtk::Label {
    let look = gtk::CssProvider::new();
    look.load_from_string(
        ".spinner { animation: spin 0.2s linear infinite; }
         @keyframes spin { to { transform: rotate(360deg); } }",
    );
    let display = gtk::gdk::Display::default().expect("there is one");
    gtk::style_context_add_provider_for_display(
        &display,
        &look,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    gtk::Label::builder()
        .label("spins")
        .css_classes(["spinner"])
        .build()
}
