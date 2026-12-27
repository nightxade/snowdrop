//! A photo of the user or a group that can be changed, and how much room is left in a field.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_pictures::Room;
use snowdrop_view::Face;
use snowdrop_view::dialog::group::Left;

use crate::avatar::Avatar;
use crate::context::Context;
use crate::controls::{Variant, button, set_busy};
use crate::icon::{Icon, Shape};
use crate::parts::{holds_focus, name};
use crate::picking::{Wanted, read_photo};
use crate::picture::{Picture, SPARE};
use crate::style::Mark;
use crate::wrap::wrapping;

const SIDE: u8 = 80;

/// Hears of a photo, or why there is none. `None`: another one is being looked at.
type Told = dyn Fn(Option<Result<Media, String>>);

/// A photo with a button to pick another. That of a group can't be taken away: Signal has no way to
/// do that.
pub struct Photo {
    pub root: gtk::Box,
    context: Context,
    avatar: Avatar,
    /// The one that was picked, over the one that is there.
    picked: Picture,
    says: gtk::Label,
    actions: gtk::Box,
    pick: gtk::Button,
    remove: OnceCell<gtk::Button>,
    title: &'static str,
    label: gtk::Label,
    shown: RefCell<Option<Media>>,
    reading: Cell<bool>,
    busy: Cell<bool>,
    told: Box<Told>,
    had: RefCell<Option<Face>>,
}

impl Photo {
    pub fn new(
        context: &Context,
        title: &'static str,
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
        let says = gtk::Label::builder()
            .css_classes(["photo-says"])
            .xalign(0.0)
            .visible(false)
            .build();
        let actions = wrapping("photo-actions");
        actions.append(&pick);
        let beside = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["photo-beside"])
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        beside.append(&says);
        beside.append(&actions);
        pick.set_valign(gtk::Align::Center);
        let root = gtk::Box::builder().css_classes(["group-photo"]).build();
        root.append(&avatar.root);
        root.append(&beside);
        let this = Rc::new(Self {
            root,
            context: context.clone(),
            avatar,
            picked,
            says,
            actions,
            pick,
            remove: OnceCell::new(),
            title,
            label,
            shown: RefCell::default(),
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
        let has_one = self.shown.borrow().is_some() || self.avatar.has_picture();
        let label = if has_one { "Change photo" } else { "Add photo" };
        self.label.set_text(label);
        name(&self.pick, label);
        let busy = self.busy.get() || self.reading.get();
        set_busy(&self.pick, busy);
        if let Some(remove) = self.remove.get() {
            if !has_one && holds_focus(remove) {
                self.pick.grab_focus();
            }
            remove.set_visible(has_one);
            set_busy(remove, busy);
        }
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
        (self.context.choose_files)(&window, Wanted::Photo(self.title), Box::new(chosen));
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
                this.set_picked(Some(photo));
            }
            this.draw_button();
            (this.told)(Some(read));
        });
    }

    /// Shows the one that was picked over the one that is there.
    pub fn set_picked(&self, photo: Option<&Media>) {
        let is_shown = match (&*self.shown.borrow(), photo) {
            (Some(shown), Some(photo)) => Arc::ptr_eq(&shown.bytes, &photo.bytes),
            (None, None) => true,
            _ => false,
        };
        if is_shown {
            return;
        }
        self.shown.replace(photo.cloned());
        self.picked.root.set_visible(photo.is_some());
        if let Some(photo) = photo {
            let side = u32::from(SIDE) * SPARE;
            self.picked
                .show(photo.clone(), Room::Over(side, side), |_| {});
        }
    }

    /// Something above the buttons.
    pub fn say(&self, text: Option<&str>) {
        self.says.set_text(text.unwrap_or_default());
        self.says.set_visible(text.is_some());
    }

    /// Puts a button beside the other that takes the photo away.
    pub fn can_be_removed(&self, remove: impl Fn() + 'static) {
        let button = button("", Variant::Ghost);
        button.add_css_class("small");
        button.set_child(Some(&crate::parts::row(&[
            Icon::new(Shape::Trash, 14).upcast_ref(),
            gtk::Label::new(Some("Remove photo")).upcast_ref(),
        ])));
        name(&button, "Remove photo");
        button.connect_clicked(move |button| {
            if button.is_sensitive() {
                remove();
            }
        });
        self.actions.append(&button);
        let _ = self.remove.set(button);
        self.draw_button();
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
