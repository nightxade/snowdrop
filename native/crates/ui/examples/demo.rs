//! The window on the demo account. Nothing is stored. With `folder` the first two spaces are in a
//! folder.

use std::cell::OnceCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_app::connections::{Connection, Demo};
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::records::MemoryRecords;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::MemoryConfig;
use snowdrop_ui::{Options, Window, runtime};

struct Silent;

impl Desktop for Silent {
    fn show(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> futures_util::future::LocalBoxFuture<'static, bool> {
        Box::pin(std::future::ready(true))
    }

    fn close(&self, _: &str) {}
}

fn main() -> glib::ExitCode {
    let application = gtk::Application::new(
        Some("local.snowdrop.demo"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    let window: Rc<OnceCell<Window>> = Rc::default();
    application.connect_activate(move |application| {
        snowdrop_inspector::start().expect("the socket is ours alone");
        let runtime = runtime();
        let connections: Rc<[Box<dyn Connection>]> = Rc::new([Box::new(Demo::default())]);
        let app = Snowdrop::new(Parts::new(
            runtime.clone(),
            Rc::new(MemoryRecords::default()),
            Rc::new(MemoryConfig::default()),
            connections,
            Rc::new(Silent),
        ));
        let app = Rc::new(app.expect("the demo opens"));
        // Nothing arrives by itself, so that a journey finds the list as it left it.
        app.stores
            .settings
            .update(|s| s.connection.mock_liveliness = false);
        let options = Options {
            order: TitleOrder::new("en-GB").expect("a locale"),
            safe_mode: false,
        };
        let opened = Window::new(application, &app, options).expect("each command is there once");
        opened.root.present();
        assert!(window.set(opened).is_ok(), "it is activated once");
        runtime
            .spawn(async move {
                app.start().await.expect("the demo starts");
                if std::env::args().any(|argument| argument == "folder") {
                    app.spaces.update(|spaces| {
                        let ids: Vec<_> = spaces.data().ordered_ids().take(2).cloned().collect();
                        let folder = spaces.create_folder(&ids[0], &ids[1], Some("Club"));
                        spaces.toggle_folder(&folder.expect("two spaces make one"));
                    });
                }
            })
            .detach();
    });
    // The arguments are the example's own.
    application.run_with_args(&["demo"])
}
