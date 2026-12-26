//! The window on the demo account. Nothing is stored. With `folder` the first two spaces are in a
//! folder, with `slow` every call takes a while, and with `offline` the connection is lost once
//! the chats are there. It is always the same afternoon: the demo makes up its messages from the
//! time.

use std::cell::OnceCell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_app::connections::{Connection, Demo};
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::Runtime;
use snowdrop_core::records::MemoryRecords;
use snowdrop_core::runtime::Platform;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::testing::MemoryConfig;
use snowdrop_domain::ids::Millis;
use snowdrop_ui::{Options, Window, runtime};

/// 30 September 2026, 15:30 UTC.
const START: Millis = 1_790_782_200_000;

/// The main loop, with a clock that was set to `START` when the program began.
struct Afternoon {
    main_loop: Runtime,
    ahead: Millis,
}

impl Afternoon {
    fn new() -> Self {
        let main_loop = runtime();
        let ahead = START - main_loop.now();
        Self { main_loop, ahead }
    }
}

impl Platform for Afternoon {
    fn now(&self) -> Millis {
        self.main_loop.now() + self.ahead
    }

    fn after(&self, delay: Duration, then: Box<dyn FnOnce()>) {
        let main_loop = self.main_loop.clone();
        self.spawn(Box::pin(async move {
            main_loop.sleep(delay).await;
            then();
        }));
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.main_loop.spawn(task).detach();
    }
}

struct Silent;

impl Desktop for Silent {
    fn show(&self, _: &str, _: &str, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(std::future::ready(true))
    }

    fn close(&self, _: &str) {}
}

fn is_asked_for(what: &str) -> bool {
    std::env::args().any(|argument| argument == what)
}

fn main() -> glib::ExitCode {
    let application = gtk::Application::new(
        Some("local.snowdrop.demo"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    let window: Rc<OnceCell<Window>> = Rc::default();
    application.connect_activate(move |application| {
        snowdrop_inspector::start().expect("the socket is ours alone");
        let runtime = Runtime::new(Afternoon::new());
        let demo = Demo(snowdrop_demo::Options {
            zone: jiff::tz::TimeZone::UTC,
            latency: Duration::from_millis(if is_asked_for("slow") { 700 } else { 0 }),
            ..snowdrop_demo::Options::default()
        });
        let connections: Rc<[Box<dyn Connection>]> = Rc::new([Box::new(demo)]);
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
        let root = opened.root.downgrade();
        assert!(window.set(opened).is_ok(), "it is activated once");
        runtime
            .spawn(async move {
                app.start().await.expect("the demo starts");
                if is_asked_for("offline") {
                    app.app()
                        .backend
                        .disconnect()
                        .await
                        .expect("it goes offline");
                }
                if is_asked_for("folder") {
                    app.spaces.update(|spaces| {
                        let ids: Vec<_> = spaces.data().ordered_ids().take(2).cloned().collect();
                        let folder = spaces.create_folder(&ids[0], &ids[1], Some("Club"));
                        spaces.toggle_folder(&folder.expect("two spaces make one"));
                    });
                }
                if let Some(root) = root.upgrade() {
                    root.add_css_class("demo-ready");
                }
            })
            .detach();
    });
    // The arguments are the example's own.
    application.run_with_args(&["demo"])
}
