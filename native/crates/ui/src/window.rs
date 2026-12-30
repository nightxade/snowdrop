//! The window itself.

use std::cell::Cell;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio};
use snowdrop_app::Snowdrop;
use snowdrop_core::commands::DuplicateCommand;
use snowdrop_core::list::Entry;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::{Store, Subscription};
use snowdrop_domain::numbers::Numbers;
use snowdrop_domain::time::DateFormat;
use snowdrop_player::Output;
use snowdrop_view::compose::Microphone;
use snowdrop_view::compose::{PollDrafts, Staging, StickerShelf};
use snowdrop_view::emoji::Collection;
use snowdrop_view::settings::connection::ConnectionEdits;
use snowdrop_view::settings::profile::ProfileEdits;
use snowdrop_view::{Files, Overview, Portraits, Voices};

use crate::chat::{self, Chat, Handle, MembersHandle};
use crate::context::Context;
use crate::front::{self, Front};
use crate::layout::Shell;
use crate::modal::Modals;
use crate::navigation::Follower;
use crate::parts::no_title_bar;
use crate::picking::Wanted;
use crate::rail::Rail;
use crate::room::Room;
use crate::sidebar::Sidebar;
use crate::sounds::Speaker;
use crate::style::{Mark, Style};
use crate::toasts::Toasts;
use crate::{
    banner, behind, boxed, drag, first, fonts, keys, navigation, picture, rail, settings, sidebar,
    viewer, vim, zoom,
};

/// Calls back with what was chosen, if anything was.
pub type ChooseFiles = dyn Fn(&gtk::Window, Wanted, Box<dyn FnOnce(Vec<gio::File>)>);

pub struct Options {
    /// How titles are sorted.
    pub order: TitleOrder,
    /// How dates are written, and where the user is.
    pub dates: DateFormat,
    /// How numbers are.
    pub numbers: Numbers,
    /// Opens a web address the user pressed, outside of the app.
    pub open_link: Box<dyn Fn(&str)>,
    /// Has the user choose files. [`crate::choose_files`] opens the system's dialog.
    pub choose_files: Box<ChooseFiles>,
    /// Where files from chats are kept when the user asks for that.
    pub downloads: PathBuf,
    /// Closes the app, and opens it anew in a new window.
    pub start_over: Box<dyn Fn()>,
    /// Where sounds go.
    pub sound: Output,
    /// What voice notes are recorded with.
    pub microphone: Rc<dyn Microphone>,
    /// There is a tray the app can go on in without its window.
    pub has_tray: bool,
    /// Leaves out the user's own CSS and themes.
    pub safe_mode: bool,
}

impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options").finish_non_exhaustive()
    }
}

/// The window and what keeps it up to date.
pub struct Window {
    pub root: gtk::ApplicationWindow,
    _style: Style,
    _status: boxed::Status,
    _commands: Vec<Entry>,
    _following: [Subscription; 2],
    _layout: Shell,
    _rail: Rail,
    _sidebar: Sidebar,
    _chat: Rc<Chat>,
    _modals: Modals,
    _settings: settings::Layer,
    _over: Rc<Front>,
    _viewer: Rc<viewer::Layer>,
    _toasts: Toasts,
    _zoomed: zoom::Notice,
    _setup: first::Layer,
    _vim: vim::Following,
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
        let safe_mode = options.safe_mode;
        let context = context_of(app, options);
        let mut commands = navigation::register(&context)?;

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
        let style = Style::follow(window, &app.stores.settings, safe_mode);
        crate::cursor::follow(window);
        keys::offer(window, &context);
        keys::listen(window, &context);
        let vim = vim::let_go(&context, window);
        zoom::listen(&root, &context);
        note_input(&root, app);
        begin_nowhere(window);
        let stores = app.stores.clone();
        root.connect_is_active_notify(move |window| {
            let focused = window.is_active();
            stores.ui.update(|ui| ui.set_window_focused(focused));
        });

        // It looks before anything changes.
        let follower = Follower::new(&context, window);
        let rail = Rail::new(&context);
        let sidebar = Sidebar::new(&context);
        let chat = Rc::new(Chat::new(&context));
        commands.extend(chat::register(&context, root.upcast_ref())?);
        copy_messages(&root, &chat);
        let following = follower.follow();
        let navigation = gtk::Box::builder()
            .css_classes(["navigation"])
            .hexpand(false)
            .build();
        navigation.append(&rail.root);
        navigation.append(&sidebar.root);
        let beside = chat.beside();
        let layout = Shell::new(&context, root.upcast_ref(), &navigation, &chat.root, beside);
        let shell = gtk::Box::new(gtk::Orientation::Vertical, 0);
        shell.hook("app");
        let toasts = Toasts::new(&context, &shell);
        let below = gtk::Box::new(gtk::Orientation::Vertical, 0);
        if let Some(banner) = banner::of_demo(&context) {
            below.append(&banner);
        }
        below.append(&layout.root);
        let status = boxed::Status::new(&context);
        below.append(&status.root);
        let above = gtk::Overlay::builder().child(&below).build();
        above.add_overlay(&context.drag.layer());
        let settings = settings::Layer::new(&context, &below);
        above.add_overlay(&settings.root);
        let over = Front::new(&context.around(), &settings.root, |front| front.close());
        above.add_overlay(&over.root);
        *context.over.0.borrow_mut() = Rc::downgrade(&over);
        let modals = Modals::new(&context, &below);
        above.add_overlay(&modals.root);
        let viewer = viewer::Layer::new(&context, &below);
        above.add_overlay(&viewer.root);
        above.add_overlay(&toasts.root);
        let zoomed = zoom::Notice::new(&context);
        above.add_overlay(&zoomed.root);
        let setup = first::Layer::new(&context, &above);
        let whole = gtk::Box::new(gtk::Orientation::Vertical, 0);
        whole.append(&above);
        whole.append(&setup.root);
        let holder = Room::around(&whole);
        layout.follow(&holder);
        // Above the room, whose size nothing in it can change.
        let top = gtk::Overlay::builder().child(&holder).build();
        context.top.set(Some(&top));
        shell.append(&top);
        root.set_child(Some(&shell));
        Ok(Self {
            root,
            _style: style,
            _status: status,
            _commands: commands,
            _following: following,
            _layout: layout,
            _rail: rail,
            _sidebar: sidebar,
            _chat: chat,
            _modals: modals,
            _settings: settings,
            _over: over,
            _viewer: viewer,
            _toasts: toasts,
            _zoomed: zoomed,
            _setup: setup,
            _vim: vim,
        })
    }
}

/// Leaves the keyboard nowhere when the window appears. GTK gives it to the first button, and then
/// keys are for that and not for the app.
fn begin_nowhere(window: &gtk::Window) {
    let was_nowhere = Rc::new(Cell::new(false));
    let at_first = Rc::clone(&was_nowhere);
    window.connect_realize(move |window| at_first.set(GtkWindowExt::focus(window).is_none()));
    window.connect_show(move |window| {
        if was_nowhere.take() {
            GtkWindowExt::set_focus(window, None::<&gtk::Widget>);
        }
    });
}

/// What the parts of the window share.
fn context_of(app: &Rc<Snowdrop>, options: Options) -> Context {
    let runtime = app.app().runtime.clone();
    let demo = app.app().backend.kind() == "mock";
    let order = Rc::new(options.order);
    let overview = Overview::new(runtime, &app.stores, &app.spaces, Rc::clone(&order), demo);
    let files = Files::new(Rc::clone(app));
    Context {
        app: Rc::clone(app),
        overview: Rc::new(overview),
        dates: Rc::new(options.dates),
        numbers: Rc::new(options.numbers),
        order,
        open_link: options.open_link.into(),
        rail: rail::Handle::default(),
        chats: sidebar::Handle::default(),
        drag: drag::Handle::default(),
        chat: Handle::default(),
        members: MembersHandle::default(),
        side: Store::default(),
        layout: Store::default(),
        navigation: Store::default(),
        left: navigation::Leaving::default(),
        behind_side: behind::Handle::default(),
        viewer: viewer::Handle::default(),
        portraits: Portraits::new(app),
        voices: Voices::new(&files, Rc::new(Speaker(options.sound))),
        microphone: options.microphone,
        files,
        staging: Staging::new(app),
        polls: PollDrafts::default(),
        shelf: StickerShelf::default(),
        own_emoji: Collection::new(app, |media| Box::pin(picture::size_of(media))),
        profile: ProfileEdits::new(app),
        connection: ConnectionEdits::new(app),
        choose_files: options.choose_files.into(),
        downloads: options.downloads.into(),
        exporting: Store::default(),
        start_over: options.start_over.into(),
        sound: options.sound,
        over: front::Handle::default(),
        top: settings::trial::Top::default(),
        is_safe: options.safe_mode,
        // Asked before the window has its own answer to that.
        desktop_is_still: gtk::Settings::default()
            .is_some_and(|desktop| !desktop.is_gtk_enable_animations()),
        has_tray: options.has_tray,
    }
}

/// Ctrl+C copies what is selected in a message, unless what has the focus has a use for it: the
/// text of a message can be selected without the keyboard going there.
fn copy_messages(window: &gtk::ApplicationWindow, chat: &Rc<Chat>) {
    let keys = gtk::EventControllerKey::new();
    let chat = Rc::downgrade(chat);
    keys.connect_key_pressed(move |_, key, _, state| {
        let is_copy = state.contains(gdk::ModifierType::CONTROL_MASK)
            && matches!(key, gdk::Key::c | gdk::Key::Insert);
        let copied = is_copy && chat.upgrade().is_some_and(|chat| chat.copy());
        copied.into()
    });
    window.add_controller(keys);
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
