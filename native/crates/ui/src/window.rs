//! The window itself.

use std::fmt;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::Snowdrop;
use snowdrop_core::commands::DuplicateCommand;
use snowdrop_core::list::Entry;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_view::Overview;

use crate::context::Context;
use crate::modal::Modals;
use crate::rail::Rail;
use crate::sidebar::Sidebar;
use crate::style::{Mark, Style};
use crate::toasts::Toasts;
use crate::{fonts, keys, navigation};

#[derive(Debug)]
pub struct Options {
    /// How titles are sorted.
    pub order: TitleOrder,
    /// Leaves out the user's own CSS and themes.
    pub safe_mode: bool,
}

/// The window and what keeps it up to date.
pub struct Window {
    pub root: gtk::ApplicationWindow,
    _style: Style,
    _commands: Vec<Entry>,
    _rail: Rail,
    _sidebar: Sidebar,
    _modals: Modals,
    _toasts: Toasts,
}

impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window").finish_non_exhaustive()
    }
}

impl Window {
    /// Builds the window of `app`; it is shown with `present`.
    pub fn new(
        application: &gtk::Application,
        app: &Rc<Snowdrop>,
        options: Options,
    ) -> Result<Self, DuplicateCommand> {
        let runtime = app.app().runtime.clone();
        let demo = app.app().backend.kind() == "mock";
        let overview = Overview::new(runtime, &app.stores, &app.spaces, options.order, demo);
        let context = Context {
            app: Rc::clone(app),
            overview: Rc::new(overview),
        };
        let commands = navigation::register(&context)?;

        let root = gtk::ApplicationWindow::builder()
            .application(application)
            .title("Snowdrop")
            .default_width(1280)
            .default_height(800)
            .width_request(360)
            .height_request(560)
            .build();
        let window: &gtk::Window = root.upcast_ref();
        fonts::load(window);
        let style = Style::follow(window, &app.stores.settings, options.safe_mode);
        keys::listen(window, &context);
        note_input(&root, app);
        let stores = app.stores.clone();
        root.connect_is_active_notify(move |window| {
            let focused = window.is_active();
            stores.ui.update(|ui| ui.set_window_focused(focused));
        });

        let rail = Rail::new(&context);
        let sidebar = Sidebar::new(&context);
        let chat = gtk::Box::builder().hexpand(true).build();
        chat.hook("chat");
        let panes = gtk::Box::builder().vexpand(true).build();
        panes.hook("pane-area");
        panes.append(&rail.root);
        panes.append(&sidebar.root);
        panes.append(&chat);
        let shell = gtk::Box::new(gtk::Orientation::Vertical, 0);
        shell.hook("app");
        let toasts = Toasts::new(&context);
        let above = gtk::Overlay::builder().child(&panes).build();
        let modals = Modals::new(&context, &panes);
        above.add_overlay(&modals.root);
        above.add_overlay(&toasts.root);
        shell.append(&above);
        root.set_child(Some(&shell));
        Ok(Self {
            root,
            _style: style,
            _commands: commands,
            _rail: rail,
            _sidebar: sidebar,
            _modals: modals,
            _toasts: toasts,
        })
    }
}

/// Tells the app that the user is busy: no dialog opens by itself then.
fn note_input(window: &gtk::ApplicationWindow, app: &Rc<Snowdrop>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let with = Rc::clone(app);
    keys.connect_key_pressed(move |_, _, _, _| {
        with.note_input();
        gtk::glib::Propagation::Proceed
    });
    window.add_controller(keys);
    let clicks = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let with = Rc::clone(app);
    clicks.connect_pressed(move |_, _, _, _| with.note_input());
    window.add_controller(clicks);
}
