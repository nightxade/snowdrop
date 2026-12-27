//! A video that plays, with what it is steered by.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::backend::Media;
use snowdrop_player::{NoPlayer, Output, Phase, Player};

use crate::picture::Size;
use crate::steering::Steering;
use crate::style::Mark;

/// What it says of itself: its size once that is known, or that it can't be played.
type Says = Box<dyn Fn(Option<Size>)>;

pub struct Theatre(Rc<Inner>);

struct Inner {
    root: gtk::Overlay,
    picture: gdk::Paintable,
    steering: Steering,
    size: Cell<Option<Size>>,
    says: Says,
}

impl Theatre {
    /// Plays at once.
    pub fn new(
        media: &Media,
        output: Output,
        says: impl Fn(Option<Size>) + 'static,
    ) -> Result<Self, NoPlayer> {
        // The player is there before what hears of it.
        let this = Rc::new(RefCell::new(Weak::<Inner>::new()));
        let hears = Rc::clone(&this);
        let changed = move || {
            let this = hears.borrow().upgrade();
            if let Some(this) = this {
                this.follow();
            }
        };
        let (player, picture) = Player::video(media.bytes.clone(), output, changed)?;

        let screen = gtk::Picture::builder()
            .paintable(&picture)
            .can_shrink(true)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let root = gtk::Overlay::builder()
            .child(&screen)
            .css_classes(["theatre"])
            .overflow(gtk::Overflow::Hidden)
            .focusable(true)
            .build();
        player.play();
        let steering = Steering::new(player);
        steering.root().set_valign(gtk::Align::End);
        root.add_overlay(steering.root());
        let stage = root.downgrade();
        steering.on_draw(move |playing| {
            if let Some(stage) = stage.upgrade() {
                stage.mark("paused", !playing);
            }
        });

        let inner = Rc::new(Inner {
            root,
            picture,
            steering,
            size: Cell::default(),
            says: Box::new(says),
        });
        this.replace(Rc::downgrade(&inner));
        inner.listen(&screen);
        Ok(Self(inner))
    }

    pub fn root(&self) -> &gtk::Overlay {
        &self.0.root
    }
}

impl Inner {
    fn follow(&self) {
        self.steering.draw();
        if self.steering.player().status().phase == Phase::Failed {
            (self.says)(None);
        }
    }

    /// It has a picture now, or one of another size.
    fn measure(&self) {
        let sides = (
            self.picture.intrinsic_width(),
            self.picture.intrinsic_height(),
        );
        let (Ok(width @ 1..), Ok(height @ 1..)) = (u32::try_from(sides.0), u32::try_from(sides.1))
        else {
            return;
        };
        let size = Some((width, height));
        if self.size.replace(size) != size {
            (self.says)(size);
        }
    }

    fn listen(self: &Rc<Self>, screen: &gtk::Picture) {
        let this = Rc::downgrade(self);
        self.picture.connect_invalidate_size(move |_| {
            // Not while it draws.
            let this = this.clone();
            glib::idle_add_local_once(move || {
                if let Some(this) = this.upgrade() {
                    this.measure();
                }
            });
        });

        let click = gtk::GestureClick::new();
        let this = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            if let Some(this) = this.upgrade() {
                this.root.grab_focus();
                this.steering.toggle();
            }
        });
        screen.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(this) = this.upgrade().filter(|this| this.root.is_focus()) else {
                return glib::Propagation::Proceed;
            };
            match key {
                gdk::Key::space => this.steering.toggle(),
                gdk::Key::Left | gdk::Key::KP_Left => this.steering.step(false),
                gdk::Key::Right | gdk::Key::KP_Right => this.steering.step(true),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.root.add_controller(keys);
    }
}
