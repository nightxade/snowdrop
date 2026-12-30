//! The window there is before the app: it has the user protect or unlock its data.

use std::cell::RefCell;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::{Store, Subscription};
use snowdrop_view::gate::{Gate, Screen};

use super::bringing_over;
use super::key::Offering;
use super::locked::{Failed, Locked, Restart, Unusable};
use super::set_up::SetUp;
use super::{Ground, Shown};
use crate::behind::Around;
use crate::front::Front;
use crate::icon::{Icon, Shape};
use crate::parts::no_title_bar;
use crate::style::{Mark, Style};
use crate::{context, fonts};

pub struct GateOptions {
    /// As far as they can be read before anything is unlocked.
    pub settings: Store<Settings>,
    pub open_link: Box<dyn Fn(&str)>,
    /// Where a recovery key is saved when the user asks for that.
    pub downloads: PathBuf,
    /// Leaves out the user's own CSS and themes.
    pub safe_mode: bool,
}

impl fmt::Debug for GateOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GateOptions").finish_non_exhaustive()
    }
}

/// What the screens share.
#[derive(Clone)]
pub struct Hall {
    pub gate: Gate,
    pub open_link: Rc<dyn Fn(&str)>,
    pub downloads: Rc<PathBuf>,
    pub front: Rc<Front>,
}

impl Hall {
    pub fn spawn(&self, work: impl Future<Output = ()> + 'static) {
        self.gate.runtime().spawn(work).detach();
    }
}

pub struct GateWindow {
    pub root: gtk::ApplicationWindow,
    _style: Style,
    _shown: Rc<RefCell<Option<Rc<dyn Shown>>>>,
    _watching: Subscription,
}

impl fmt::Debug for GateWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GateWindow").finish_non_exhaustive()
    }
}

/// Something is under way, and there is nothing to do but wait.
struct Wait(gtk::Box);

impl Wait {
    fn new() -> Self {
        let root = gtk::Box::builder()
            .css_classes(["first-wait"])
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        crate::parts::name(&root, "Opening");
        let icon = Icon::new(Shape::Loader, 28);
        icon.mark("spinning", true);
        icon.set_hexpand(true);
        icon.set_halign(gtk::Align::Center);
        root.append(&icon);
        Self(root)
    }
}

impl Shown for Wait {
    fn root(&self) -> &gtk::Box {
        &self.0
    }

    fn first(&self) -> Option<gtk::Widget> {
        None
    }
}

fn build(hall: &Hall, screen: &Screen) -> Rc<dyn Shown> {
    match screen {
        Screen::Wait | Screen::Open => Rc::new(Wait::new()),
        Screen::SetUp(status) => SetUp::new(hall, *status),
        Screen::OfferRecovery => Offering::new(hall),
        Screen::Locked(status) => Locked::new(hall, *status),
        Screen::Unusable(why) => Rc::new(Unusable::new(hall, *why)),
        Screen::Restart(left) => Rc::new(Restart::new(hall, left)),
        Screen::Failed(why) => Rc::new(Failed::new(hall, why)),
        Screen::BringOver(ways) => bringing_over::Offering::new(hall, *ways),
        Screen::BroughtOver(brought) => Rc::new(bringing_over::Done::new(hall, *brought)),
    }
}

impl GateWindow {
    pub fn new(application: &gtk::Application, gate: &Gate, options: GateOptions) -> Self {
        let root = gtk::ApplicationWindow::builder()
            .application(application)
            .title("Snowdrop")
            .default_width(1280)
            .default_height(800)
            .width_request(360)
            .height_request(560)
            .titlebar(&no_title_bar())
            .build();
        let window: &gtk::Window = root.upcast_ref();
        fonts::load(window);
        fonts::draw_as_measured(window);
        crate::cursor::follow(window);
        let style = Style::follow(window, &options.settings, options.safe_mode);
        let settings = options.settings;
        let scale: Rc<dyn Fn() -> f64> = Rc::new(move || context::scale(&settings.get()));
        let ground = Ground::new(Rc::clone(&scale));
        let around = Around {
            runtime: gate.runtime().clone(),
            scale,
            chat: crate::chat::Handle::default(),
            chats: crate::sidebar::Handle::default(),
        };
        let front = Front::new(&around, &ground.root, |front| front.close());
        let above = gtk::Overlay::builder().child(&ground.root).build();
        above.add_overlay(&front.root);
        let holder = gtk::Box::builder().build();
        holder.hook("app");
        above.set_hexpand(true);
        holder.append(&above);
        root.set_child(Some(&holder));

        let hall = Hall {
            gate: gate.clone(),
            open_link: options.open_link.into(),
            downloads: Rc::new(options.downloads),
            front,
        };
        let shown: Rc<RefCell<Option<Rc<dyn Shown>>>> = Rc::default();
        let (now, column) = (Rc::clone(&shown), ground.column.downgrade());
        let watching = gate.screen().watch(Clone::clone, move |screen| {
            let Some(column) = column.upgrade() else {
                return;
            };
            hall.front.clear();
            let next = build(&hall, screen);
            if let Some(before) = now.take() {
                column.remove(before.root());
            }
            column.append(next.root());
            if let Some(first) = next.first() {
                first.grab_focus();
            }
            now.replace(Some(next));
        });
        Self {
            root,
            _style: style,
            _shown: shown,
            _watching: watching,
        }
    }
}
