//! The fields of a group: its photo, its name, and how much room there is left.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_pictures::Room;
use snowdrop_view::Face;
use snowdrop_view::dialog::group::Left;

use crate::avatar::Avatar;
use crate::context::Context;
use crate::controls::{Line, Variant, button, heading, set_busy};
use crate::icon::{Icon, Shape};
use crate::parts::name;
use crate::picking::{Wanted, read_photo};
use crate::picture::{Picture, SPARE};
use crate::style::Mark;

const SIDE: u8 = 80;

/// Hears of a photo, or why there is none. `None`: another one is being looked at.
type Told = dyn Fn(Option<Result<Media, String>>);

/// The photo of a group, with a button to pick another. There is none to take it away: Signal has
/// no way to do that.
pub struct Photo {
    pub root: gtk::Box,
    context: Context,
    avatar: Avatar,
    /// The one that was picked, over the one that is there.
    picked: Picture,
    pick: gtk::Button,
    label: gtk::Label,
    has_picked: Cell<bool>,
    reading: Cell<bool>,
    busy: Cell<bool>,
    told: Box<Told>,
    had: RefCell<Option<Face>>,
}

impl Photo {
    pub fn new(
        context: &Context,
        told: impl Fn(Option<Result<Media, String>>) + 'static,
    ) -> Rc<Self> {
        let avatar = Avatar::new(&context.portraits, SIDE);
        let picked = Picture::new(gtk::ContentFit::Cover);
        picked.root.set_visible(false);
        avatar.root.add_overlay(&picked.root);
        let label = gtk::Label::new(Some("Add photo"));
        let pick = button("", Variant::Secondary);
        pick.add_css_class("small");
        pick.set_child(Some(&crate::parts::row(&[
            Icon::new(Shape::ImagePlus, 14).upcast_ref(),
            label.upcast_ref(),
        ])));
        pick.set_valign(gtk::Align::Center);
        let root = gtk::Box::builder().css_classes(["group-photo"]).build();
        root.append(&avatar.root);
        root.append(&pick);
        let this = Rc::new(Self {
            root,
            context: context.clone(),
            avatar,
            picked,
            pick,
            label,
            has_picked: Cell::default(),
            reading: Cell::default(),
            busy: Cell::default(),
            told: Box::new(told),
            had: RefCell::default(),
        });
        let with = Rc::downgrade(&this);
        this.avatar.on_picture(move || {
            if let Some(this) = with.upgrade() {
                this.draw_button();
            }
        });
        let with = Rc::downgrade(&this);
        this.pick.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.choose();
            }
        });
        this.draw_button();
        this
    }

    pub fn draw(&self, face: Face, busy: bool) {
        if self.had.borrow().as_ref() != Some(&face) {
            self.avatar.draw(&face);
            self.had.replace(Some(face));
        }
        self.busy.set(busy);
        self.draw_button();
    }

    fn draw_button(&self) {
        let has_one = self.has_picked.get() || self.avatar.has_picture();
        let label = if has_one { "Change photo" } else { "Add photo" };
        self.label.set_text(label);
        name(&self.pick, label);
        set_busy(&self.pick, self.busy.get() || self.reading.get());
    }

    fn choose(self: &Rc<Self>) {
        let window = self.root.root().and_downcast::<gtk::Window>();
        let Some(window) = window.filter(|_| !self.busy.get() && !self.reading.get()) else {
            return;
        };
        let with = Rc::downgrade(self);
        let chosen = move |files: Vec<gtk::gio::File>| {
            if let Some((this, file)) = with.upgrade().zip(files.into_iter().next()) {
                this.read(file);
            }
        };
        (self.context.choose_files)(&window, Wanted::Photo, Box::new(chosen));
    }

    fn read(self: &Rc<Self>, file: gtk::gio::File) {
        self.reading.set(true);
        self.draw_button();
        (self.told)(None);
        let this: Weak<Self> = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let read = read_photo(file).await;
            let Some(this) = this.upgrade() else { return };
            this.reading.set(false);
            if let Ok(photo) = &read {
                this.show(photo.clone());
            }
            this.draw_button();
            (this.told)(Some(read));
        });
    }

    fn show(self: &Rc<Self>, photo: Media) {
        self.has_picked.set(true);
        self.picked.root.set_visible(true);
        let side = u32::from(SIDE) * SPARE;
        self.picked.show(photo, Room::Over(side, side), |_| {});
    }
}

/// How many characters are left, once that is worth knowing.
pub struct Counter(pub gtk::Label);

impl Counter {
    pub fn new() -> Self {
        let label = gtk::Label::builder()
            .css_classes(["counter"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .visible(false)
            .build();
        Self(label)
    }

    pub fn draw(&self, left: Option<Left>) {
        self.0.set_visible(left.is_some());
        if let Some(left) = left {
            self.0.set_text(&left.count.to_string());
            self.0.mark("warn", left.is_little);
        }
    }
}

/// The line the name of a group is typed in.
pub struct NameLine {
    pub line: Line,
    left: Counter,
}

impl NameLine {
    pub fn new(label: &str) -> Self {
        let line = Line::new(label, "");
        line.root.prepend(&heading(label));
        line.text
            .update_property(&[gtk::accessible::Property::Required(true)]);
        let left = Counter::new();
        line.field.append(&left.0);
        Self { line, left }
    }

    pub fn draw(&self, name: &str, left: Option<Left>, busy: bool) {
        self.line.set_text(name);
        self.left.draw(left);
        // It keeps the focus.
        self.line.text.set_editable(!busy);
        set_busy(&self.line.field, busy);
    }
}
