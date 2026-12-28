//! The picker of stickers: the packs in a row at the bottom, the stickers of one above.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_domain::ConversationId;
use snowdrop_domain::message::StickerContent;
use snowdrop_view::compose::{Packs, STICKER_COLUMNS, Step, StickerPicker, StickerTab};
use snowdrop_view::sticker_label;

use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::parts::{empty_state, line, name};
use crate::popover::{self, At};
use crate::style::Mark;
use crate::thumbs::{Thumb, wake_near};

/// Of all of it at 100%, in px, where the window has the room.
const SIZE: (f64, f64) = (336.0, 392.0);
/// Of a sticker, and of the one that stands for its pack.
const STICKER: u32 = 69;
const COVER: u32 = 26;

/// Opens the picker at `from`. It closes with the first pick; `closed` is called whenever it does,
/// before `picked`.
pub fn open(
    context: &Context,
    chat: &ConversationId,
    from: &gtk::Widget,
    at: At,
    picked: impl Fn(StickerContent) + 'static,
    closed: impl FnOnce() + 'static,
) -> Option<gtk::Popover> {
    let popover = popover::picker(context, from, "Sticker picker", "sticker-picker", SIZE)?;
    let closing = popover.downgrade();
    let panel = Panel::new(context, chat, move |sticker| {
        if let Some(popover) = closing.upgrade() {
            popover.popdown();
        }
        picked(sticker);
    });
    popover.set_child(Some(&panel.root));
    let first = Rc::clone(&panel);
    let is_open = popover::open(&popover, context, from, at, move || {
        closed();
        drop(panel);
    });
    is_open.then(|| {
        first.root.grab_focus();
        first.focus_sticker();
        popover
    })
}

struct Panel {
    context: Context,
    chat: ConversationId,
    root: gtk::Box,
    picker: StickerPicker,
    shown: RefCell<Option<Shown>>,
    picked: Box<dyn Fn(StickerContent)>,
    watching: RefCell<Option<Subscription>>,
}

/// While there are packs.
struct Shown {
    title: gtk::Label,
    author: gtk::Label,
    preview: gtk::Label,
    place: gtk::ScrolledWindow,
    tabs: Vec<(StickerTab, gtk::Button)>,
    _covers: Vec<Thumb>,
    cells: Vec<gtk::Button>,
    thumbs: Rc<[Thumb]>,
}

impl Panel {
    fn new(
        context: &Context,
        chat: &ConversationId,
        picked: impl Fn(StickerContent) + 'static,
    ) -> Rc<Self> {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["sticker-panel"])
            .focusable(true)
            .build();
        root.hook("sticker-picker");
        let this = Rc::new(Self {
            context: context.clone(),
            chat: chat.clone(),
            root,
            picker: StickerPicker::new(&context.app, &context.shelf),
            shown: RefCell::default(),
            picked: Box::new(picked),
            watching: RefCell::default(),
        });
        let with = Rc::downgrade(&this);
        let watching = this.picker.packs.watch(Packs::clone, move |packs| {
            if let Some(this) = with.upgrade() {
                this.fill(packs);
            }
        });
        this.watching.replace(Some(watching));
        // Before a button makes something else of a key.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let with = Rc::downgrade(&this);
        keys.connect_key_pressed(move |_, key, _, held| {
            let taken = with.upgrade().is_some_and(|this| this.key(key, held));
            taken.into()
        });
        this.root.add_controller(keys);
        this
    }

    // What there is

    fn fill(self: &Rc<Self>, packs: &Packs) {
        let has_focus = self.root.focus_child().is_some();
        if has_focus {
            // What has it goes.
            self.root.grab_focus();
        }
        while let Some(part) = self.root.first_child() {
            self.root.remove(&part);
        }
        self.shown.take();
        match packs {
            Packs::Loading => {
                let status = says("Loading stickers…");
                status.set_accessible_role(gtk::AccessibleRole::Status);
                status.set_vexpand(true);
                self.root.append(&status);
            }
            Packs::Failed => {
                let body = "Check that Snowdrop is connected.";
                let state = self.nothing("Couldn’t load your stickers", body);
                let again = button("Try again", Variant::Secondary);
                again.add_css_class("small");
                again.set_halign(gtk::Align::Center);
                let this = Rc::downgrade(self);
                again.connect_clicked(move |_| {
                    if let Some(this) = this.upgrade() {
                        this.picker.retry();
                    }
                });
                state.append(&again);
            }
            Packs::Here(packs) if packs.is_empty() => {
                let body = "Install sticker packs on your phone and they will show up here.";
                self.nothing("No sticker packs", body);
            }
            Packs::Here(_) => {
                self.show_packs();
                self.draw();
                let is_free = self.root.is_focus() || has_focus;
                if is_free {
                    self.focus_sticker();
                }
            }
        }
    }

    fn nothing(&self, title: &str, body: &str) -> gtk::Box {
        let state = empty_state(Shape::Sticker, title, body);
        state.set_vexpand(true);
        state.set_valign(gtk::Align::Center);
        self.root.append(&state);
        state
    }

    fn show_packs(self: &Rc<Self>) {
        let title = gtk::Label::builder()
            .css_classes(["sticker-title"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let author = line("sticker-author");
        let preview = gtk::Label::builder()
            .css_classes(["sticker-preview"])
            // The sticker says it itself.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .xalign(1.0)
            .build();
        let header = gtk::Box::builder().css_classes(["sticker-header"]).build();
        for part in [&title, &author, &preview] {
            header.append(part);
        }
        let place = gtk::ScrolledWindow::builder()
            .css_classes(["sticker-view"])
            .hscrollbar_policy(gtk::PolicyType::Never)
            .accessible_role(gtk::AccessibleRole::TabPanel)
            .vexpand(true)
            .focusable(false)
            .build();
        let row = gtk::Box::builder()
            .css_classes(["sticker-tabs"])
            .accessible_role(gtk::AccessibleRole::TabList)
            .build();
        name(&row, "Sticker packs");
        let mut covers = Vec::new();
        let tabs = self.picker.tabs().into_iter().map(|tab| {
            let child: gtk::Widget = match self.picker.cover(&tab) {
                Some(cover) => {
                    let cover = Thumb::new(&self.context, &self.chat, cover, COVER);
                    cover.root().set_halign(gtk::Align::Center);
                    cover.root().set_valign(gtk::Align::Center);
                    cover.wake();
                    let root = cover.root().clone();
                    covers.push(cover);
                    root.upcast()
                }
                None => Icon::new(Shape::Clock, 20).upcast(),
            };
            let label = self.picker.title(&tab);
            let button = gtk::Button::builder()
                .css_classes(["sticker-tab"])
                .child(&child)
                .tooltip_text(&label)
                .accessible_role(gtk::AccessibleRole::Tab)
                .build();
            name(&button, &label);
            let (this, of) = (Rc::downgrade(self), tab.clone());
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    this.picker.show(of.clone());
                    this.draw();
                }
            });
            row.append(&button);
            (tab, button)
        });
        let tabs = tabs.collect();
        let strip = gtk::ScrolledWindow::builder()
            .child(&row)
            .css_classes(["sticker-strip"])
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hscrollbar_policy(gtk::PolicyType::External)
            .build();
        self.root.append(&header);
        self.root.append(&place);
        self.root.append(&strip);
        self.shown.replace(Some(Shown {
            title,
            author,
            preview,
            place,
            tabs,
            _covers: covers,
            cells: Vec::new(),
            thumbs: Rc::default(),
        }));
    }

    /// Shows the stickers of the pack that is chosen.
    fn draw(self: &Rc<Self>) {
        let (cells, thumbs, child) = self.make_stickers();
        let gone = {
            let mut shown = self.shown.borrow_mut();
            let Some(shown) = &mut *shown else { return };
            let now = self.picker.tab();
            let title = self.picker.title(&now);
            shown.title.set_text(&title);
            name(&shown.place, &title);
            let author = self.picker.author();
            shown.author.set_text(author.as_deref().unwrap_or_default());
            for (tab, button) in &shown.tabs {
                let is_on = *tab == now;
                button.mark("selected", is_on);
                button.set_focusable(is_on);
                button.update_state(&[gtk::accessible::State::Selected(Some(is_on))]);
            }
            shown.cells = cells;
            std::mem::replace(&mut shown.thumbs, thumbs)
        };
        let place = self.shown.borrow().as_ref().map(|s| s.place.clone());
        if let Some(place) = place {
            place.vadjustment().set_value(0.0);
            // Taking the old ones away can move the focus, which draws as well.
            place.set_child(Some(&child));
        }
        drop(gone);
        self.draw_stop();
    }

    fn make_stickers(self: &Rc<Self>) -> (Vec<gtk::Button>, Rc<[Thumb]>, gtk::Widget) {
        let stickers = self.picker.cells();
        if stickers.is_empty() {
            let nothing = says("Stickers you send appear here.");
            nothing.set_valign(gtk::Align::Start);
            return (Vec::new(), Rc::default(), nothing.upcast());
        }
        let grid = gtk::Grid::builder()
            .css_classes(["sticker-grid"])
            .column_homogeneous(true)
            .valign(gtk::Align::Start)
            .build();
        let mut cells = Vec::new();
        let mut thumbs = Vec::new();
        for (at, sticker) in stickers.into_iter().enumerate() {
            let (label, emoji) = (sticker_label(sticker.emoji()), sticker.emoji().to_owned());
            let picked = sticker.clone();
            let thumb = Thumb::new(&self.context, &self.chat, sticker, STICKER);
            thumb.root().set_halign(gtk::Align::Fill);
            let cell = gtk::Button::builder().child(thumb.root()).build();
            cell.add_css_class("sticker-cell");
            cell.hook("sticker-cell");
            name(&cell, &label);
            let this = Rc::downgrade(self);
            cell.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    (this.picked)(picked.picked());
                }
            });
            self.preview_at(&cell, at, emoji);
            let place = |at: usize| i32::try_from(at).unwrap_or(i32::MAX);
            let (column, row) = (at % STICKER_COLUMNS, at / STICKER_COLUMNS);
            grid.attach(&cell, place(column), place(row), 1, 1);
            cells.push(cell);
            thumbs.push(thumb);
        }
        let thumbs = thumbs.into();
        if let Some(shown) = &*self.shown.borrow() {
            wake_near(&shown.place, &grid, &thumbs, self.context.scale());
        }
        (cells, thumbs, grid.upcast())
    }

    /// Says which emoji a sticker is for while the pointer or the keys are on it.
    fn preview_at(self: &Rc<Self>, cell: &gtk::Button, at: usize, emoji: String) {
        let says = |emoji: String| {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade()
                    && let Some(shown) = &*this.shown.borrow()
                {
                    shown.preview.set_text(&emoji);
                }
            }
        };
        let motion = gtk::EventControllerMotion::new();
        let (enter, leave) = (says(emoji.clone()), says(String::new()));
        motion.connect_enter(move |_, _, _| enter());
        motion.connect_leave(move |_| leave());
        cell.add_controller(motion);
        let focus = gtk::EventControllerFocus::new();
        let (enter, leave) = (says(emoji), says(String::new()));
        let this = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            if let Some(this) = this.upgrade() {
                this.picker.take(at);
                this.draw_stop();
            }
            enter();
        });
        focus.connect_leave(move |_| leave());
        cell.add_controller(focus);
    }

    // The keys

    /// Tab goes to one sticker only, and then on to the packs.
    fn draw_stop(&self) {
        let at = self.picker.at();
        if let Ok(shown) = self.shown.try_borrow()
            && let Some(shown) = &*shown
        {
            for (index, cell) in shown.cells.iter().enumerate() {
                cell.set_focusable(index == at);
            }
        }
    }

    /// Gives the focus to the sticker the keys are on, or else to its pack.
    fn focus_sticker(&self) {
        self.draw_stop();
        let cell = self.shown.borrow().as_ref().and_then(|shown| {
            let cell = shown.cells.get(self.picker.at());
            cell.cloned()
        });
        match cell {
            Some(cell) => drop(cell.grab_focus()),
            None => self.focus_tab(),
        }
    }

    fn focus_tab(&self) {
        let now = self.picker.tab();
        let tab = self.shown.borrow().as_ref().and_then(|shown| {
            let tab = shown.tabs.iter().find(|(tab, _)| *tab == now);
            tab.map(|(_, button)| button.clone())
        });
        if let Some(tab) = tab {
            tab.grab_focus();
        }
    }

    fn key(self: &Rc<Self>, key: gdk::Key, held: gdk::ModifierType) -> bool {
        use gdk::Key;
        let held = held & gtk::accelerator_get_default_mod_mask();
        if !held.difference(gdk::ModifierType::SHIFT_MASK).is_empty() {
            return false;
        }
        let (on_sticker, on_tab) = match &*self.shown.borrow() {
            None => return false,
            Some(shown) => (
                shown.cells.iter().any(WidgetExt::has_focus),
                shown.tabs.iter().any(|(_, tab)| tab.has_focus()),
            ),
        };
        let step = match key {
            Key::Left | Key::KP_Left => Step::Left,
            Key::Right | Key::KP_Right => Step::Right,
            Key::Up | Key::KP_Up => Step::Up,
            Key::Down | Key::KP_Down => Step::Down,
            Key::Home | Key::KP_Home => Step::First,
            Key::End | Key::KP_End => Step::Last,
            Key::Page_Up | Key::KP_Page_Up | Key::Page_Down | Key::KP_Page_Down if on_sticker => {
                let forward = matches!(key, Key::Page_Down | Key::KP_Page_Down);
                if self.picker.turn(forward) {
                    self.redraw();
                    self.focus_sticker();
                }
                return true;
            }
            _ => return false,
        };
        if on_sticker {
            self.picker.go(step);
            self.focus_sticker();
        } else if on_tab && self.picker.go_to_tab(step) {
            self.redraw();
            self.focus_tab();
        }
        on_sticker || on_tab
    }

    /// The sticker with the focus goes, which is not to give it to whatever is next.
    fn redraw(self: &Rc<Self>) {
        self.root.grab_focus();
        self.draw();
    }
}

fn says(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["sticker-status"])
        .label(text)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build()
}
