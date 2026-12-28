//! What a sound or a video is steered by: play, how far it is, and how loud.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::accessible::Property;
use gtk::glib;
use gtk::prelude::*;
use snowdrop_player::Player;
use snowdrop_view::{player_time, spoken_time};

use crate::icon::{Icon, Shape};
use crate::parts::set_label;

/// How far the arrow keys go.
const STEP: Duration = Duration::from_secs(5);
/// How often the time is looked at while it plays.
const TICK: Duration = Duration::from_millis(100);

pub struct Steering(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    player: Player,
    toggle: gtk::Button,
    shape: Icon,
    time: gtk::Label,
    length: gtk::Label,
    place: gtk::Scale,
    mute: gtk::Button,
    mute_shape: Icon,
    volume: gtk::Scale,
    is_muted: Cell<bool>,
    /// Hears when it plays or stands.
    drawn: RefCell<Box<dyn Fn(bool)>>,
}

fn button(icon: &Icon) -> gtk::Button {
    gtk::Button::builder()
        .css_classes(["play-button"])
        .child(icon)
        .valign(gtk::Align::Center)
        .build()
}

fn slider(class: &str, label: &str) -> gtk::Scale {
    let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
    slider.add_css_class(class);
    slider.update_property(&[Property::Label(label)]);
    slider
}

impl Steering {
    pub fn new(player: Player) -> Self {
        let shape = Icon::new(Shape::Play, 18).filled();
        let toggle = button(&shape);
        let mute_shape = Icon::new(Shape::Volume, 18);
        let mute = button(&mute_shape);
        let text = || gtk::Label::builder().css_classes(["play-time"]).build();
        let (time, length) = (text(), text());
        let place = slider("play-place", "Position");
        place.set_hexpand(true);
        let volume = slider("play-volume", "Volume");
        volume.set_value(1.0);
        let root = gtk::Box::builder().css_classes(["steering"]).build();
        for part in [
            toggle.upcast_ref::<gtk::Widget>(),
            time.upcast_ref(),
            place.upcast_ref(),
            length.upcast_ref(),
            mute.upcast_ref(),
            volume.upcast_ref(),
        ] {
            root.append(part);
        }
        let inner = Rc::new(Inner {
            root,
            player,
            toggle,
            shape,
            time,
            length,
            place,
            mute,
            mute_shape,
            volume,
            is_muted: Cell::default(),
            drawn: RefCell::new(Box::new(|_| {})),
        });
        inner.listen();
        inner.draw();
        Self(inner)
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }

    pub fn player(&self) -> &Player {
        &self.0.player
    }

    /// `drawn` hears whether it plays, now and whenever that may have changed.
    pub fn on_draw(&self, drawn: impl Fn(bool) + 'static) {
        *self.0.drawn.borrow_mut() = Box::new(drawn);
        self.draw();
    }

    /// Adds a button at the end.
    pub fn add(&self, icon: &Icon) -> gtk::Button {
        let button = button(icon);
        self.0.root.append(&button);
        button
    }

    pub fn draw(&self) {
        self.0.draw();
    }

    pub fn toggle(&self) {
        self.0.toggle();
    }

    /// A step on, or back.
    pub fn step(&self, on: bool) {
        let this = &self.0;
        let from = this.player.position();
        let to = if on {
            let end = this.player.duration().unwrap_or_default();
            (from + STEP).min(end)
        } else {
            from.saturating_sub(STEP)
        };
        this.player.seek(to);
        this.draw();
    }
}

impl Inner {
    fn draw(&self) {
        let playing = self.player.status().playing;
        (self.drawn.borrow())(playing);
        self.shape
            .set_shape(if playing { Shape::Pause } else { Shape::Play });
        set_label(&self.toggle, if playing { "Pause" } else { "Play" });
        let muted = self.is_muted.get() || self.volume.value() <= 0.0;
        self.mute_shape.set_shape(if muted {
            Shape::VolumeOff
        } else {
            Shape::Volume
        });
        set_label(&self.mute, if muted { "Unmute" } else { "Mute" });
        self.draw_time();
    }

    fn draw_time(&self) {
        let length = self.player.duration().unwrap_or_default();
        // The end can be a little before what the file says.
        let place = if self.player.status().ended {
            length
        } else {
            self.player.position().min(length)
        };
        self.time.set_text(&player_time(place));
        self.length.set_text(&player_time(length));
        let end = length.as_secs_f64().max(f64::EPSILON);
        self.place.set_range(0.0, end);
        self.place.set_value(place.as_secs_f64());
        let said = format!("{} of {}", spoken_time(place), spoken_time(length));
        self.place.update_property(&[Property::ValueText(&said)]);
    }

    fn toggle(&self) {
        if self.player.status().playing {
            self.player.pause();
        } else {
            self.player.play();
        }
        self.draw();
    }

    fn listen(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        glib::timeout_add_local(TICK, move || {
            let Some(this) = this.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if this.player.status().playing {
                this.draw_time();
            }
            glib::ControlFlow::Continue
        });

        let with = |act: fn(&Self)| {
            let this = Rc::downgrade(self);
            move |_: &gtk::Button| {
                if let Some(this) = this.upgrade() {
                    act(&this);
                }
            }
        };
        self.toggle.connect_clicked(with(Self::toggle));
        self.mute.connect_clicked(with(|this| {
            this.is_muted.set(!this.is_muted.get());
            this.player.set_muted(this.is_muted.get());
            this.draw();
        }));
        let this = Rc::downgrade(self);
        self.place.connect_change_value(move |_, _, to| {
            if let Some(this) = this.upgrade() {
                let end = this.player.duration().unwrap_or_default();
                let to = to.clamp(0.0, end.as_secs_f64());
                this.player.seek(Duration::from_secs_f64(to));
                this.draw();
            }
            glib::Propagation::Stop
        });
        let this = Rc::downgrade(self);
        self.volume.connect_value_changed(move |volume| {
            if let Some(this) = this.upgrade() {
                this.is_muted.set(false);
                this.player.set_muted(false);
                this.player.set_volume(volume.value());
                this.draw();
            }
        });
    }
}
