//! People to search and tick, for a group.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_domain::ContactId;
use snowdrop_view::Portraits;
use snowdrop_view::dialog::group::{People, Pick};

use crate::avatar::Avatar;
use crate::context::Context;
use crate::controls::{Tick, heading, search_field, set_busy};
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::parts::{holds_focus, line, name, row};
use crate::wrap::wrapping;

/// The most the list takes, in px and as a part of the window, and the most the picked ones do.
const TALLEST: f64 = 320.0;
const PART: f64 = 0.4;
const TALLEST_PICKED: f64 = 64.0;

type Rows = Rc<RefCell<HashMap<gtk::ListItem, Rc<Person>>>>;

pub struct Picker {
    pub root: gtk::Box,
    pub text: gtk::Text,
    context: Context,
    people: RefCell<People>,
    changed: Box<dyn Fn()>,
    field: gtk::Box,
    count: gtk::Label,
    picked: gtk::ScrolledWindow,
    chips: RefCell<Keyed<ContactId, Chip>>,
    /// Who is listed. A row only stands for them while it is in sight.
    model: gio::ListStore,
    rows: Rows,
    list: gtk::ScrolledWindow,
    all: RefCell<Vec<Pick>>,
    nothing: gtk::Label,
    busy: Cell<bool>,
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

fn scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .build()
}

impl Picker {
    /// `changed` is called when the user picked someone, or took them back.
    pub fn new(context: &Context, people: People, changed: impl Fn() + 'static) -> Rc<Self> {
        let root = column("labelled");
        let title = heading(people.title());
        title.set_hexpand(true);
        let count = gtk::Label::builder()
            .css_classes(["count"])
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        root.append(&row(&[title.upcast_ref(), count.upcast_ref()]));
        let (field, text) = search_field(people.search_label(), "Search by name or number");
        root.append(&field);
        let chips = wrapping("chips");
        name(&chips, "Picked people");
        let picked = scroller(&chips);
        root.append(&picked);
        let nothing = gtk::Label::builder()
            .css_classes(["people-none"])
            .xalign(0.0)
            .wrap(true)
            .build();
        let model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let rows = Rows::default();
        let this = Rc::new_cyclic(|this: &Weak<Self>| {
            let view = gtk::ListView::builder()
                .model(&gtk::NoSelection::new(Some(model.clone())))
                .factory(&factory(&context.portraits, &rows, this))
                .css_classes(["people"])
                .build();
            name(&view, people.title());
            let list = scroller(&view);
            root.append(&list);
            root.append(&nothing);
            Self {
                root,
                text,
                context: context.clone(),
                people: RefCell::new(people),
                changed: Box::new(changed),
                field,
                count,
                picked,
                chips: RefCell::new(Keyed::new(chips)),
                model,
                rows,
                list,
                all: RefCell::default(),
                nothing,
                busy: Cell::default(),
            }
        });
        let with = Rc::downgrade(&this);
        this.text.connect_text_notify(move |_| {
            if let Some(this) = with.upgrade() {
                this.draw();
                // The best is on top.
                this.list.vadjustment().set_value(0.0);
            }
        });
        let with = Rc::downgrade(&this);
        // Only now is it known how high the window is.
        this.root.connect_map(move |_| {
            if let Some(this) = with.upgrade() {
                this.fit();
            }
        });
        this.draw();
        this
    }

    pub fn count(&self) -> usize {
        self.people.borrow().count()
    }

    pub fn picked(&self) -> Vec<ContactId> {
        self.people.borrow().picked()
    }

    /// Something in the stores changed.
    pub fn refresh(self: &Rc<Self>) {
        self.people.borrow_mut().catch_up(&self.context.app);
        self.draw();
    }

    /// Nothing can be picked while what was picked is being sent.
    pub fn set_busy(self: &Rc<Self>, busy: bool) {
        if self.busy.replace(busy) != busy {
            self.text.set_editable(!busy);
            set_busy(&self.field, busy);
            self.draw();
        }
    }

    fn pick(self: &Rc<Self>, who: &ContactId, on: bool) {
        if !self.busy.get() {
            self.people.borrow_mut().pick(who, on);
            (self.changed)();
        }
        self.draw();
    }

    fn draw(self: &Rc<Self>) {
        let query = self.text.text();
        let list = {
            let people = self.people.borrow();
            people.list(&self.context.app, &self.context.order, &query)
        };
        self.count.set_text(&format!("{} selected", list.count));
        self.picked.set_visible(!list.picked.is_empty());
        let chips = list.picked.iter().map(|chip| (chip.0.clone(), chip));
        self.chips
            .borrow_mut()
            .show(chips, |(who, _)| Chip::new(self, who));
        self.nothing.set_text(&list.nothing);
        self.nothing.set_visible(list.all.is_empty());
        self.list.set_visible(!list.all.is_empty());
        let before = self.all.replace(list.all);
        let all = self.all.borrow();
        let same =
            before.len() == all.len() && before.iter().zip(&*all).all(|(a, b)| a.who == b.who);
        if same {
            // Each keeps its row, and with it the focus.
            let had_focus = holds_focus(&self.list);
            for (slot, person) in &*self.rows.borrow() {
                self.draw_row(slot, person, &all);
            }
            // The row that had it can not be ticked any more.
            if had_focus && !holds_focus(&self.list) {
                self.text.grab_focus();
            }
        } else {
            let who = all.iter().map(|pick| pick.who.clone());
            let items: Vec<_> = who.map(glib::BoxedAnyObject::new).collect();
            // The rows ask for who they are.
            drop(all);
            self.model.splice(0, self.model.n_items(), &items);
        }
    }

    fn draw_row(&self, slot: &gtk::ListItem, person: &Person, all: &[Pick]) {
        if let Some(pick) = all.get(slot.position() as usize) {
            person.draw(pick, self.busy.get());
        }
    }

    fn fit(&self) {
        let scale = self.context.scale();
        let window = self.root.root().map(|window| window.height());
        let part = window.map_or(f64::INFINITY, |height| f64::from(height) * PART);
        #[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
        let px = |height: f64| height.round() as i32;
        self.list
            .set_max_content_height(px((TALLEST * scale).min(part)));
        self.picked
            .set_max_content_height(px(TALLEST_PICKED * scale));
    }
}

fn factory(
    portraits: &Portraits,
    rows: &Rows,
    picker: &Weak<Picker>,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let (all, with, portraits) = (Rc::clone(rows), picker.clone(), portraits.clone());
    factory.connect_setup(move |_, slot| {
        if let Some(slot) = slot.downcast_ref::<gtk::ListItem>() {
            let person = Rc::new(Person::new(&portraits, &with));
            slot.set_child(Some(&person.tick.root));
            // The box in it takes the keyboard and the click.
            slot.set_focusable(false);
            slot.set_activatable(false);
            slot.set_selectable(false);
            all.borrow_mut().insert(slot.clone(), person);
        }
    });
    let all = Rc::clone(rows);
    factory.connect_teardown(move |_, slot| {
        if let Some(slot) = slot.downcast_ref::<gtk::ListItem>() {
            all.borrow_mut().remove(slot);
        }
    });
    let (all, with) = (Rc::clone(rows), picker.clone());
    factory.connect_bind(move |_, slot| {
        if let Some((slot, picker)) = slot.downcast_ref::<gtk::ListItem>().zip(with.upgrade()) {
            let person = all.borrow().get(slot).cloned();
            if let Some(person) = person {
                picker.draw_row(slot, &person, &picker.all.borrow());
            }
        }
    });
    factory
}

/// Someone to tick.
struct Person {
    tick: Tick,
    who: Rc<RefCell<Option<ContactId>>>,
    avatar: Avatar,
    name: gtk::Label,
    about: gtk::Label,
}

impl Person {
    fn new(portraits: &Portraits, picker: &Weak<Picker>) -> Self {
        let avatar = Avatar::new(portraits, 24);
        let (name, about) = (line("title"), line("meta"));
        let text = column("text");
        text.set_valign(gtk::Align::Center);
        text.append(&name);
        text.append(&about);
        let who: Rc<RefCell<Option<ContactId>>> = Rc::default();
        let (picker, of) = (picker.clone(), Rc::clone(&who));
        let children = [avatar.root.upcast_ref(), text.upcast_ref()];
        let tick = Tick::new("check-row", &children, move |on| {
            let who = of.borrow().clone();
            if let Some((picker, who)) = picker.upgrade().zip(who) {
                picker.pick(&who, on);
            }
        });
        tick.root.add_css_class("people-row");
        Self {
            tick,
            who,
            avatar,
            name,
            about,
        }
    }

    fn draw(&self, pick: &Pick, busy: bool) {
        self.who.replace(Some(pick.who.clone()));
        self.tick.set(pick.picked);
        self.tick.root.set_sensitive(!pick.is_fixed && !busy);
        self.avatar.draw(&pick.face);
        self.name.set_text(&pick.name);
        let about = pick.about.as_deref().unwrap_or_default();
        self.about.set_text(about);
        self.about.set_visible(!about.is_empty());
        name(&self.tick.root, format!("{} {about}", pick.name).trim_end());
    }
}

/// Someone who was picked, to take back.
struct Chip {
    root: gtk::Box,
    name: gtk::Label,
    remove: gtk::Button,
}

impl Chip {
    fn new(picker: &Rc<Picker>, who: &ContactId) -> Self {
        let name = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .build();
        let remove = gtk::Button::builder()
            .child(&Icon::new(Shape::X, 12))
            .css_classes(["chip-remove"])
            .valign(gtk::Align::Center)
            .build();
        let (with, who) = (Rc::downgrade(picker), who.clone());
        remove.connect_clicked(move |_| {
            if let Some(picker) = with.upgrade() {
                // The button goes, and must not take the focus out of the dialog with it.
                picker.text.grab_focus();
                picker.pick(&who, false);
            }
        });
        let root = gtk::Box::builder().css_classes(["chip"]).build();
        root.append(&name);
        root.append(&remove);
        Self { root, name, remove }
    }
}

impl Drawn<(ContactId, String)> for Chip {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, (_, who): &(ContactId, String)) {
        self.name.set_text(who);
        name(&self.remove, &format!("Remove {who}"));
    }
}
