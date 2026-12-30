//! A video that plays, with what it is steered by.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::backend::Media;
use snowdrop_core::{Runtime, Timer};
use snowdrop_player::{NoPlayer, Output, Phase, Player};

use crate::icon::{Icon, Shape};
use crate::parts::set_label;
use crate::picture::Size;
use crate::steering::Steering;
use crate::style::Mark;

/// Over the whole screen, what it is steered by goes when nothing has moved for this long
/// while it plays.
const STILL: Duration = Duration::from_secs(2);

/// What it says of itself: its size once that is known, or that it can't be played.
type Says = Box<dyn Fn(Option<Size>)>;

pub struct Theatre(Rc<Inner>);

struct Inner {
    root: gtk::Overlay,
    picture: gdk::Paintable,
    steering: Steering,
    size: Cell<Option<Size>>,
    says: Says,
    /// Makes it as large as the screen, or as before.
    whole: gtk::Button,
    whole_shape: Icon,
    is_whole: Cell<bool>,
    is_playing: Cell<bool>,
    /// Ends the time in which something moved.
    rests: RefCell<Option<Timer>>,
    runtime: Runtime,
    pointer: Cell<(f64, f64)>,
}

impl Theatre {
    /// Plays at once.
    pub fn new(
        runtime: &Runtime,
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
        let whole_shape = Icon::new(Shape::Maximize, 18);
        let whole = steering.add(&whole_shape);
        set_label(&whole, "Full screen");

        let inner = Rc::new(Inner {
            root,
            picture,
            steering,
            size: Cell::default(),
            says: Box::new(says),
            whole,
            whole_shape,
            is_whole: Cell::default(),
            is_playing: Cell::default(),
            rests: RefCell::default(),
            runtime: runtime.clone(),
            pointer: Cell::default(),
        });
        this.replace(Rc::downgrade(&inner));
        inner.listen(&screen);
        let stage = Rc::downgrade(&inner);
        inner.steering.on_draw(move |playing| {
            if let Some(stage) = stage.upgrade() {
                stage.root.mark("paused", !playing);
                if stage.is_playing.replace(playing) != playing {
                    stage.moved();
                }
            }
        });
        Ok(Self(inner))
    }

    pub fn root(&self) -> &gtk::Overlay {
        &self.0.root
    }

    /// `wanted` hears that it should be as large as the screen, or no longer.
    pub fn on_whole(&self, wanted: impl Fn(bool) + 'static) {
        let this = Rc::downgrade(&self.0);
        self.0.whole.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                wanted(!this.is_whole.get());
            }
        });
    }

    /// It is as large as the screen now, or not.
    pub fn set_whole(&self, is_whole: bool) {
        let this = &self.0;
        if this.is_whole.replace(is_whole) == is_whole {
            return;
        }
        let (shape, label) = if is_whole {
            (Shape::Minimize, "Exit full screen")
        } else {
            (Shape::Maximize, "Full screen")
        };
        this.whole_shape.set_shape(shape);
        set_label(&this.whole, label);
        if is_whole {
            // The arrows are for the video now.
            this.root.grab_focus();
        }
        this.moved();
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stay_awake();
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

    fn stay_awake(&self) {
        self.rests.take();
    }

    /// Shows what it is steered by, until nothing moves again.
    fn moved(self: &Rc<Self>) {
        self.stay_awake();
        self.set_still(false);
        if !self.is_whole.get() {
            return;
        }
        let this = Rc::downgrade(self);
        let rests = self.runtime.after(STILL, move || {
            if let Some(this) = this.upgrade() {
                this.set_still(this.is_playing.get());
            }
        });
        self.rests.replace(Some(rests));
    }

    fn set_still(&self, is_still: bool) {
        self.root.mark("still", is_still);
        self.root.set_cursor_from_name(is_still.then_some("none"));
    }

    fn listen_for_moves(self: &Rc<Self>) {
        let pointer = gtk::EventControllerMotion::new();
        let this = Rc::downgrade(self);
        pointer.connect_motion(move |_, x, y| {
            // GTK also tells of a pointer that lies still, when something under it changes.
            if let Some(this) = this.upgrade()
                && this.pointer.replace((x, y)) != (x, y)
            {
                this.moved();
            }
        });
        self.root.add_controller(pointer);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, _, _, _| {
            if let Some(this) = this.upgrade() {
                this.moved();
            }
            glib::Propagation::Proceed
        });
        self.root.add_controller(keys);
    }

    fn listen(self: &Rc<Self>, screen: &gtk::Picture) {
        self.listen_for_moves();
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
