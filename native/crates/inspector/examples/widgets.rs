//! A small window to try the driver and the inspector on.

use gtk::prelude::*;
use gtk::{gio, glib};

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(
        Some("local.snowdrop.widgets"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    app.connect_activate(|app| {
        snowdrop_inspector::start().expect("the socket is ours alone");
        let heard = gtk::Label::builder().css_classes(["heard"]).build();
        let field = gtk::Entry::builder().css_classes(["field"]).build();
        field.connect_activate(glib::clone!(
            #[weak]
            heard,
            move |field| heard.set_text(&field.text())
        ));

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
