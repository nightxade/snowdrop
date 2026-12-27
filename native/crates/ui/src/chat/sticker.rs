//! A sticker in a message: its picture alone, which opens the pack it is from.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_core::stores::ui::{MessageDialog, Modal};
use snowdrop_domain::MessageId;
use snowdrop_pictures::Room;
use snowdrop_view::{MessageRow, Sticker, StickerPicture, StickerState};

use super::Here;
use super::files::Settled;
use crate::icon::{Icon, Shape};
use crate::parts::name;
use crate::picture::{Picture, SPARE, Size};
use crate::plan::{Plan, Planned};
use crate::style::Mark;

/// The most it is high and wide, in px of the design.
const SIDE: u32 = 120;

pub struct StickerCard {
    pub root: gtk::Box,
    here: Here,
    settled: Settled,
    /// Nothing is made for the many messages without one.
    shown: RefCell<Option<Rc<Shown>>>,
}

struct Shown {
    here: Here,
    root: gtk::Box,
    plan: Planned,
    settled: Settled,
    sticker: Sticker,
    /// The message it is in.
    id: RefCell<MessageId>,
    opens: Cell<bool>,
    picture: Picture,
    source: RefCell<Option<StickerPicture>>,
}

impl StickerCard {
    pub fn new(here: &Here, settled: Settled) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_visible(false);
        Self {
            root,
            here: here.clone(),
            settled,
            shown: RefCell::default(),
        }
    }

    pub fn draw(&self, of: &MessageRow) {
        self.root.set_visible(of.sticker.is_some());
        let before = self.shown.take();
        let same = |shown: &Rc<Shown>| {
            let now = of.sticker.as_ref();
            now.is_some_and(|now| now.content == shown.sticker.content)
        };
        if let (Some(shown), Some(now)) = (before.as_ref().filter(|b| same(b)), &of.sticker) {
            shown.id.replace(of.id.clone());
            if let Some(source) = &*shown.source.borrow() {
                source.set_held(now.held);
            }
            if shown.opens.replace(of.opens_pack) != of.opens_pack {
                shown.draw();
            }
            self.shown.replace(before);
            return;
        }
        self.settled.around(&self.root, || {
            if let Some(before) = before {
                self.root.remove(&before.root);
            }
            if let Some(sticker) = &of.sticker {
                let shown = Shown::new(&self.here, self.settled.clone(), of, sticker);
                self.root.append(&shown.root);
                self.shown.replace(Some(shown));
            }
        });
    }
}

/// In the proportions it has, and never enlarged.
fn plan_of((wide, high): Size) -> Plan {
    let largest = wide.max(high).max(SIDE);
    Plan::Alone(
        (wide * SIDE / largest).max(1),
        (high * SIDE / largest).max(1),
    )
}

impl Shown {
    fn new(here: &Here, settled: Settled, of: &MessageRow, sticker: &Sticker) -> Rc<Self> {
        let (root, plan) = Planned::parent("sticker");
        root.hook("sticker");
        let this = Rc::new(Self {
            here: here.clone(),
            root,
            plan,
            settled,
            sticker: sticker.clone(),
            id: RefCell::new(of.id.clone()),
            opens: Cell::new(of.opens_pack),
            picture: Picture::new(gtk::ContentFit::Contain),
            source: RefCell::default(),
        });
        let changed: Weak<Self> = Rc::downgrade(&this);
        let source = here.context.files.sticker(sticker, move || {
            if let Some(this) = changed.upgrade() {
                this.settled.around(&this.root, || this.draw());
            }
        });
        this.source.replace(Some(source));
        this.draw();
        this
    }

    fn put(&self, plan: Plan, part: &impl IsA<gtk::Widget>) {
        while let Some(before) = self.root.first_child() {
            self.root.remove(&before);
        }
        self.plan.set_plan(plan, self.here.context.scale());
        self.root.append(part);
    }

    fn draw(self: &Rc<Self>) {
        let source = self.source.borrow();
        let Some(source) = &*source else { return };
        match source.state() {
            StickerState::Held => self.put(Plan::Own, &self.held()),
            StickerState::Loading => self.wait(),
            StickerState::Missing => self.put(Plan::Own, &self.missing()),
            StickerState::Ready(media) => {
                self.wait();
                let this = Rc::downgrade(self);
                let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
                let room = Room::Within(SIDE * screen, SIDE * screen);
                self.picture.show(media, room, move |size| {
                    let Some(this) = this.upgrade() else { return };
                    this.settled.around(&this.root, || this.decoded(size));
                });
            }
        }
    }

    fn decoded(self: &Rc<Self>, size: Option<Size>) {
        match size {
            Some(size) => self.put(plan_of(size), &self.on_show()),
            None => {
                if let Some(source) = &*self.source.borrow() {
                    source.is_unreadable();
                }
            }
        }
    }

    /// It has a place before it is there, so that nothing moves.
    fn wait(&self) {
        let icon = Icon::new(Shape::Sticker, 28).with_lines(1.25);
        icon.set_hexpand(true);
        let place = gtk::Box::builder()
            .css_classes(["sticker-soon"])
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        name(&place, &self.sticker.label());
        place.append(&icon);
        self.put(Plan::Alone(SIDE, SIDE), &place);
    }

    fn on_show(self: &Rc<Self>) -> gtk::Widget {
        let picture = &self.picture.root;
        if let Some(before) = picture.parent().and_downcast::<gtk::Button>() {
            before.set_child(gtk::Widget::NONE);
        } else if picture.parent().is_some() {
            picture.unparent();
        }
        if !self.opens.get() {
            let alone = gtk::Box::builder()
                .accessible_role(gtk::AccessibleRole::Img)
                .build();
            name(&alone, &self.sticker.label());
            alone.append(picture);
            return alone.upcast();
        }
        let open = gtk::Button::builder()
            .css_classes(["sticker-open", super::OPENS])
            .child(picture)
            .focusable(false)
            .build();
        name(&open, &self.sticker.button_label());
        let this = Rc::downgrade(self);
        open.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                let id = this.id.borrow().clone();
                let pack = Modal::Message {
                    chat: this.here.chat.clone(),
                    message: id,
                    dialog: MessageDialog::StickerPack,
                };
                this.here.context.app.act(Action::Open(pack));
            }
        });
        open.upcast()
    }

    fn missing(&self) -> gtk::Box {
        let chip = gtk::Box::builder().css_classes(["sticker-chip"]).build();
        match self.sticker.emoji() {
            Some(emoji) => {
                let emoji = gtk::Label::builder()
                    .label(emoji)
                    // Nothing a sender makes up may widen it past this.
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .max_width_chars(6)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                chip.append(&emoji);
            }
            None => chip.append(&Icon::new(Shape::Sticker, 14)),
        }
        chip.append(&gtk::Label::new(Some("Sticker")));
        chip
    }

    fn held(self: &Rc<Self>) -> gtk::Box {
        let chip = gtk::Box::builder().css_classes(["sticker-chip"]).build();
        chip.append(&Icon::new(Shape::Sticker, 14));
        chip.append(&gtk::Label::new(Some("Sticker")));
        let line = crate::parts::row(&[
            Icon::new(Shape::Download, 12).upcast_ref(),
            gtk::Label::new(Some("Download")).upcast_ref(),
        ]);
        let download = gtk::Button::builder()
            .css_classes(["sticker-download"])
            .child(&line)
            .focusable(false)
            .build();
        name(&download, "Download sticker");
        let this = Rc::downgrade(self);
        download.connect_clicked(move |_| {
            if let Some(this) = this.upgrade()
                && let Some(source) = &*this.source.borrow()
            {
                source.let_in();
            }
        });
        chip.append(&download);
        chip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_its_shape_and_is_never_enlarged() {
        assert_eq!(plan_of((512, 512)), Plan::Alone(120, 120));
        assert_eq!(plan_of((512, 256)), Plan::Alone(120, 60));
        assert_eq!(plan_of((40, 80)), Plan::Alone(40, 80));
        assert_eq!(plan_of((4000, 1)), Plan::Alone(120, 1));
    }
}
