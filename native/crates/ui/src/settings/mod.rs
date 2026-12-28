//! The settings, over the whole window: their pages on the left, one of them on the right.

mod about;
mod accessibility;
mod appearance;
mod behaviour;
mod code_editor;
mod colour;
mod connection;
mod custom_css;
mod custom_emoji;
mod data;
mod encryption;
mod foot;
mod keep_focus;
mod keybinds;
mod notifications;
mod page;
mod plugin_settings;
mod plugins;
mod privacy;
mod profile;
mod rows;
mod slider;
mod theme_page;
mod themes;
pub mod trial;
mod vim_keys;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};

use gtk::accessible::{Property, State};
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::Modal;
use snowdrop_view::settings::pages::{Group, Page};
use snowdrop_view::settings::search::{Found, Index, pages};

use self::page::{PageView, shape};
use crate::arrange::{Arrange, AtMost, Place, Plan, Scale, arranged, px};
use crate::behind::Behind;
use crate::boxed;
use crate::context::Context;
use crate::controls::search_field;
use crate::icon::{Icon, Shape};
use crate::modal::dismiss;
use crate::parts::{icon_button, name};
use crate::roving::{Roving, make_item};
use crate::style::Mark;

/// The least of the window that the list of pages gets, and the widest a page is.
const LIST: f64 = 232.0;
const PAGE: f64 = 760.0;

/// Opens the settings over the window for as long as they are what is open.
pub struct Layer {
    pub root: gtk::Box,
    _inner: Rc<Inner>,
    _watching: Subscription,
}

impl fmt::Debug for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Layer").finish_non_exhaustive()
    }
}

struct Inner {
    context: Context,
    root: gtk::Box,
    behind: Behind,
    open: RefCell<Option<Rc<Open>>>,
}

impl Layer {
    pub fn new(context: &Context, behind: &impl IsA<gtk::Widget>) -> Self {
        let root = gtk::Box::builder()
            .css_classes(["settings-layer"])
            .visible(false)
            .build();
        let inner = Rc::new(Inner {
            context: context.clone(),
            root: root.clone(),
            behind: Behind::new(&context.around(), behind),
            open: RefCell::default(),
        });
        let this = Rc::downgrade(&inner);
        let watching = context.app.stores.ui.watch(
            |ui| ui.modal().filter(|modal| modal.is_full_screen()).cloned(),
            move |modal| {
                if let Some(this) = this.upgrade() {
                    this.show(modal.as_ref());
                }
            },
        );
        Self {
            root,
            _inner: inner,
            _watching: watching,
        }
    }
}

impl Inner {
    fn show(&self, modal: Option<&Modal>) {
        let gone = self.open.take();
        let Some(Modal::Settings { page }) = modal else {
            if let Some(gone) = gone {
                self.context.over.close_all();
                self.behind.give_back();
                self.root.set_visible(false);
                self.root.remove(&gone.root);
            }
            return;
        };
        match &gone {
            Some(gone) => self.root.remove(&gone.root),
            None => self.behind.note_opener(),
        }
        let open = Open::new(&self.context, page.as_deref());
        self.root.append(&open.root);
        self.root.set_visible(true);
        open.begin();
        self.behind.cut_off();
        self.open.replace(Some(open));
    }
}

/// Where there is no room for both, the list and a page are a screen each. While something is
/// searched for the field stays, with what was found below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    Both,
    List,
    Page,
    Found,
}

struct Panes {
    shows: Rc<Cell<Shows>>,
    scale: Scale,
}

impl Plan for Panes {
    fn widths(&self, children: &[gtk::Widget]) -> (i32, i32) {
        let widths = children
            .iter()
            .map(|child| child.measure(gtk::Orientation::Horizontal, -1));
        widths.fold((0, 0), |(least, best), (min, nat, ..)| {
            (least.max(min), best + nat)
        })
    }

    fn places(&self, children: &[gtk::Widget], width: i32, height: Option<i32>) -> Vec<Place> {
        let whole = Place {
            width,
            height: height.unwrap_or_default(),
            ..Place::default()
        };
        match (self.shows.get(), children) {
            (Shows::Both, [_, _]) => {
                let list = px(LIST * (self.scale)()).max(width / 4);
                vec![
                    Place {
                        width: list,
                        ..whole
                    },
                    Place {
                        x: list,
                        width: width - list,
                        ..whole
                    },
                ]
            }
            (Shows::Found, [field, _]) => {
                let (_, high, ..) = field.measure(gtk::Orientation::Vertical, width);
                let high = high.min(whole.height);
                vec![
                    Place {
                        height: high,
                        ..whole
                    },
                    Place {
                        y: high,
                        height: whole.height - high,
                        ..whole
                    },
                ]
            }
            _ => vec![whole; children.len()],
        }
    }
}

struct Item {
    page: Page,
    root: gtk::Button,
}

/// The side with the page, or with what was found.
struct Main {
    root: gtk::Box,
    bar: gtk::Box,
    all: gtk::Button,
    found: gtk::Label,
    nothing: gtk::Box,
    nothing_like: gtk::Label,
    sheet: gtk::ScrolledWindow,
    pages: gtk::Box,
    /// What pages have at the bottom of the window.
    feet: gtk::Box,
}

impl Main {
    fn new(context: &Context, scale: Scale) -> Self {
        let root = upright("settings-main");
        let bar = gtk::Box::builder().css_classes(["settings-bar"]).build();
        let (all, _) = with_icon(Shape::ArrowLeft, 16, "All settings", "settings-back");
        let gap = gtk::Box::builder().hexpand(true).build();
        let close = icon_button(Shape::X, "Close settings", "settings-close");
        let with = context.clone();
        close.connect_clicked(move |_| dismiss(&with));
        bar.append(&all);
        bar.append(&gap);
        bar.append(&close);
        root.append(&bar);
        let line = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .xalign(0.0)
                .wrap(true)
                .accessible_role(gtk::AccessibleRole::Status)
                .build()
        };
        let found = line("settings-found");
        let nothing_like = line("settings-nothing-title");
        let advice = line("settings-nothing-more");
        advice.set_text("Try a different word, like “theme”, “mentions” or “shortcut”.");
        let nothing = upright("settings-nothing");
        nothing.append(&nothing_like);
        nothing.append(&advice);
        let pages = upright("settings-pages");
        let place = Rc::clone(&scale);
        let inner = arranged("settings-inner", AtMost { width: PAGE, scale });
        let within = upright("settings-within");
        within.append(&found);
        within.append(&nothing);
        within.append(&pages);
        inner.append(&within);
        let sheet = gtk::ScrolledWindow::builder()
            .child(&inner)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let below = arranged(
            "settings-below",
            AtMost {
                width: PAGE,
                scale: place,
            },
        );
        below.set_valign(gtk::Align::End);
        below.set_visible(false);
        let feet = upright("settings-feet");
        below.append(&feet);
        let over = gtk::Overlay::builder().child(&sheet).vexpand(true).build();
        over.add_overlay(&below);
        root.append(&over);
        Self {
            root,
            bar,
            all,
            found,
            nothing,
            nothing_like,
            sheet,
            pages,
            feet,
        }
    }
}

impl Main {
    fn add_foot(&self, foot: &gtk::Box) {
        self.feet.append(foot);
        // It is in the one and beside the other.
        let (feet, pages) = (self.feet.downgrade(), self.pages.downgrade());
        foot.connect_visible_notify(move |_| {
            if let Some((feet, pages)) = feet.upgrade().zip(pages.upgrade()) {
                make_room(&feet, &pages);
            }
        });
    }

    fn make_room(&self) {
        make_room(&self.feet, &self.pages);
    }
}

/// The end of the pages can be scrolled past what lies over them.
fn make_room(feet: &gtk::Box, pages: &gtk::Box) {
    let mut feet_there = std::iter::successors(feet.first_child(), WidgetExt::next_sibling);
    let has_any = feet_there.any(|foot| foot.get_visible());
    pages.mark("room", has_any);
    if let Some(below) = feet.parent() {
        below.set_visible(has_any);
    }
}

struct Open {
    context: Context,
    root: gtk::Box,
    shows: Rc<Cell<Shows>>,
    list: gtk::Box,
    items: Roving,
    /// The groups are in here.
    groups: gtk::Box,
    buttons: RefCell<Vec<Item>>,
    scroller: gtk::ScrolledWindow,
    text: gtk::Text,
    main: Main,
    index: RefCell<Index>,
    page: Cell<Page>,
    /// The list is on its own screen, and that is what shows.
    at_list: Cell<bool>,
    shown: RefCell<Vec<Rc<PageView>>>,
    held: RefCell<Vec<Subscription>>,
}

fn upright(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

fn with_icon(shape: Shape, size: u8, text: &str, class: &str) -> (gtk::Button, gtk::Box) {
    let line = gtk::Box::builder().css_classes(["line"]).build();
    line.append(&Icon::new(shape, size));
    let says = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .build();
    line.append(&says);
    let button = gtk::Button::builder()
        .child(&line)
        .css_classes([class])
        .build();
    name(&button, text);
    (button, line)
}

impl Open {
    fn new(context: &Context, page: Option<&str>) -> Rc<Self> {
        let asked = page.and_then(Page::from_name);
        let shows = Rc::new(Cell::new(Shows::Both));
        let with = context.clone();
        let scale: Scale = Rc::new(move || with.scale());
        let panes = Panes {
            shows: Rc::clone(&shows),
            scale: Rc::clone(&scale),
        };
        let root = arranged("settings", panes);
        root.hook("settings");
        root.set_accessible_role(gtk::AccessibleRole::Dialog);
        root.set_hexpand(true);
        root.set_vexpand(true);
        root.set_focusable(true);
        root.update_property(&[Property::Label("Settings"), Property::Modal(true)]);

        let (field, text) = search_field("Search settings", "Search settings");
        let groups = upright("settings-groups");
        let items = Roving::new(&groups);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&items)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let list = upright("settings-list");
        let (back, line) = with_icon(Shape::ArrowLeft, 16, "Back to chats", "settings-back");
        let key = gtk::Label::builder()
            .css_classes(["settings-esc"])
            .label("Esc")
            .valign(gtk::Align::Center)
            .build();
        line.append(&key);
        let with = context.clone();
        back.connect_clicked(move |_| dismiss(&with));
        let title = gtk::Label::builder()
            .css_classes(["settings-title"])
            .label("Settings")
            .xalign(0.0)
            .build();
        list.append(&back);
        list.append(&title);
        list.append(&field);
        list.append(&scroller);
        let beside = gtk::Box::builder().css_classes(["settings-side"]).build();
        list.set_halign(gtk::Align::End);
        list.set_hexpand(true);
        beside.append(&boxed::title("settings"));
        beside.append(&list);

        let main = Main::new(context, scale);
        root.append(&beside);
        root.append(&main.root);

        let this = Rc::new(Self {
            context: context.clone(),
            root,
            shows,
            list,
            items,
            groups,
            buttons: RefCell::default(),
            scroller,
            text,
            main,
            index: RefCell::new(Index::new(&context.app)),
            page: Cell::new(asked.unwrap_or_default()),
            at_list: Cell::new(page.is_none()),
            shown: RefCell::default(),
            held: RefCell::default(),
        });
        this.list_pages();
        this.draw();
        this.listen();
        keep_focus::keep(this.main.pages.upcast_ref());
        this
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        self.main.all.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.at_list.set(true);
                this.text.set_text("");
                this.draw();
                this.items.focus_tab_stop();
            }
        });
        let with = Rc::downgrade(self);
        self.text.connect_changed(move |_| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        });
        let keys = gtk::EventControllerKey::new();
        let with = self.context.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                dismiss(&with);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.root.add_controller(keys);

        let with = Rc::downgrade(self);
        let layout = self.context.layout.subscribe(move || {
            if let Some(this) = with.upgrade() {
                this.go_narrow_or_wide();
            }
        });
        // A plugin has commands, and maybe a page.
        let with = Rc::downgrade(self);
        let commands = self.context.app.commands.subscribe(move || {
            if let Some(this) = with.upgrade() {
                glib::idle_add_local_once(move || this.follow_plugins());
            }
        });
        self.held.borrow_mut().extend([layout, commands]);
    }

    fn follow_plugins(self: &Rc<Self>) {
        if self.root.parent().is_none() {
            return;
        }
        self.index.replace(Index::new(&self.context.app));
        let there = pages(&self.context.app);
        if !there.contains(&self.page.get()) {
            self.page.set(Page::default());
        }
        let now: Vec<_> = self.buttons.borrow().iter().map(|item| item.page).collect();
        if now != there {
            self.list_pages();
        }
        self.draw();
    }

    /// The keyboard starts in the field, or on the page that was asked for where that is all there
    /// is to see.
    fn begin(&self) {
        if self.shows.get() == Shows::Page {
            self.focus_page();
        } else {
            self.text.grab_focus();
        }
    }

    fn focus_page(&self) {
        if let Some(page) = self.shown.borrow().first() {
            page.focus();
        }
    }

    fn list_pages(self: &Rc<Self>) {
        while let Some(child) = self.groups.first_child() {
            self.groups.remove(&child);
        }
        let there = pages(&self.context.app);
        let mut buttons = Vec::new();
        for group in Group::ALL {
            let pages = there.iter().filter(|page| page.info().group == group);
            let shown = upright("settings-group");
            shown.set_accessible_role(gtk::AccessibleRole::Group);
            name(&shown, group.title());
            let title = gtk::Label::builder()
                .css_classes(["settings-group-title"])
                .label(group.title())
                .xalign(0.0)
                .build();
            shown.append(&title);
            for &page in pages {
                let title = page.info().title;
                let (button, _) = with_icon(shape(page), 18, title, "settings-item");
                make_item(&button);
                let with = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(this) = with.upgrade() {
                        this.go(page);
                    }
                });
                shown.append(&button);
                buttons.push(Item { page, root: button });
            }
            if shown
                .last_child()
                .is_some_and(|last| last.is::<gtk::Button>())
            {
                self.groups.append(&shown);
            }
        }
        self.buttons.replace(buttons);
    }

    fn go(self: &Rc<Self>, page: Page) {
        self.page.set(page);
        self.at_list.set(false);
        self.text.set_text("");
        self.draw();
        self.main.sheet.vadjustment().set_value(0.0);
        // The page is another screen: land on its title.
        if self.shows.get() == Shows::Page {
            self.focus_page();
        }
    }

    fn go_narrow_or_wide(self: &Rc<Self>) {
        let was_in_list = crate::parts::holds_focus(&self.list);
        self.draw();
        if was_in_list && self.shows.get() == Shows::Page {
            self.focus_page();
        }
    }

    fn draw(self: &Rc<Self>) {
        let query = self.text.text();
        let found = self.index.borrow().search(&query);
        let is_narrow = self.context.layout.get().drawer;
        let shows = match (is_narrow, query.is_empty(), self.at_list.get()) {
            (false, ..) => Shows::Both,
            (_, false, _) => Shows::Found,
            (_, _, true) => Shows::List,
            _ => Shows::Page,
        };
        self.draw_panes(shows);
        self.draw_list(found.as_deref());
        self.draw_pages(found.as_deref());
        let says = format!("Results for “{query}”");
        self.main.found.set_text(&says);
        let is_empty = found.as_ref().is_some_and(Vec::is_empty);
        self.main.found.set_visible(found.is_some() && !is_empty);
        self.main.nothing.set_visible(is_empty);
        self.main
            .nothing_like
            .set_text(&format!("No settings match “{query}”"));
    }

    fn draw_panes(&self, shows: Shows) {
        self.shows.set(shows);
        for (mark, on) in [
            ("alone", shows != Shows::Both),
            ("found", shows == Shows::Found),
        ] {
            self.root.mark(mark, on);
        }
        let side = self.list.parent();
        if let Some(side) = side {
            side.set_visible(shows != Shows::Page);
        }
        let fills = shows != Shows::Both;
        self.list.set_halign(if fills {
            gtk::Align::Fill
        } else {
            gtk::Align::End
        });
        self.scroller.set_visible(shows != Shows::Found);
        self.main.root.set_visible(shows != Shows::List);
        self.main.bar.set_visible(fills);
        let layout = self.root.layout_manager();
        if let Some(layout) = layout.and_downcast::<Arrange>() {
            layout.layout_changed();
        }
    }

    fn draw_list(&self, found: Option<&[Found]>) {
        for item in &*self.buttons.borrow() {
            let is_open = item.page == self.page.get();
            let is_found =
                found.is_none_or(|found| found.iter().any(|found| found.page == item.page));
            let is_current = found.is_none() && is_open;
            item.root.mark("current", is_current);
            item.root.mark("dim", !is_found);
            item.root.update_state(&[State::Selected(Some(is_current))]);
            if is_open {
                self.items.set_tab_stop(Some(item.root.upcast_ref()));
            }
        }
    }

    fn draw_pages(self: &Rc<Self>, found: Option<&[Found]>) {
        let wanted: Vec<Page> = found.map_or_else(
            || vec![self.page.get()],
            |found| found.iter().map(|found| found.page).collect(),
        );
        let mut before = self.shown.take();
        let mut after: Option<gtk::Widget> = None;
        let mut shown = Vec::with_capacity(wanted.len());
        for page in wanted {
            let at = before.iter().position(|view| view.page == page);
            let view = at.map_or_else(
                || {
                    let to: Weak<Self> = Rc::downgrade(self);
                    let go = move |page| {
                        if let Some(this) = to.upgrade() {
                            this.go(page);
                        }
                    };
                    let view = PageView::new(&self.context, page, Rc::new(go));
                    self.main.pages.append(&view.root);
                    if let Some(foot) = view.foot() {
                        self.main.add_foot(foot);
                    }
                    Rc::new(view)
                },
                |at| before.swap_remove(at),
            );
            self.main
                .pages
                .reorder_child_after(&view.root, after.as_ref());
            after = Some(view.root.clone().upcast());
            let entries = found.and_then(|all| all.iter().find(|one| one.page == page));
            view.find(entries.map(|found| &found.entries));
            view.root.mark("found", found.is_some());
            shown.push(view);
        }
        for gone in before {
            self.main.pages.remove(&gone.root);
            if let Some(foot) = gone.foot() {
                self.main.feet.remove(foot);
            }
        }
        self.main.make_room();
        self.shown.replace(shown);
    }
}
