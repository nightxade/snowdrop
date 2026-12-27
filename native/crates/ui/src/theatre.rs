//! A video that plays, with what it is steered by.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk::accessible::Property;
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::backend::Media;
use snowdrop_player::{NoPlayer, Output, Phase, Player};
use snowdrop_view::{player_time, spoken_time};

use crate::icon::{Icon, Shape};
use crate::parts::set_label;
use crate::picture::Size;
use crate::style::Mark;

/// How far the arrow keys go.
const STEP: Duration = Duration::from_secs(5);
/// How often the time is looked at while it plays.
const TICK: Duration = Duration::from_millis(100);

/// What it says of itself: its size once that is known, or that it can't be played.
type Says = Box<dyn Fn(Option<Size>)>;

pub struct Theatre(Rc<Inner>);

struct Inner {
    root: gtk::Overlay,
    picture: gdk::Paintable,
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
    size: Cell<Option<Size>>,
    says: Says,
}

fn button(icon: &Icon) -> gtk::Button {
    gtk::Button::builder()
        .css_classes(["theatre-button"])
        .child(icon)
        .valign(gtk::Align::Center)
        .build()
}

fn slider(class: &str, label: &str, most: f64) -> gtk::Scale {
    let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, most, most / 100.0);
    slider.add_css_class(class);
    slider.update_property(&[Property::Label(label)]);
    slider
}

fn seconds(time: Duration) -> f64 {
    time.as_secs_f64()
}

impl Theatre {
    /// Plays at once.
    pub fn new(
        media: &Media,
        output: Output,
        says: impl Fn(Option<Size>) + 'static,
    ) -> Result<Self, NoPlayer> {
        // The player is there before what hears of it.
        let this = Rc::new(std::cell::RefCell::new(std::rc::Weak::<Inner>::new()));
        let hears = Rc::clone(&this);
        let changed = move || {
            if let Some(this) = hears.borrow().upgrade() {
                this.follow();
            }
        };
        let (player, picture) = Player::video(media.bytes.clone(), output, changed)?;

        let screen = gtk::Picture::builder()
            .paintable(&picture)
            .can_shrink(true)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let shape = Icon::new(Shape::Pause, 18).filled();
        let toggle = button(&shape);
        let mute_shape = Icon::new(Shape::Volume, 18);
        let mute = button(&mute_shape);
        let text = |class: &str| gtk::Label::builder().css_classes([class]).build();
        let (time, length) = (text("theatre-time"), text("theatre-time"));
        let place = slider("theatre-place", "Position", 1.0);
        place.set_hexpand(true);
        let volume = slider("theatre-volume", "Volume", 1.0);
        volume.set_value(1.0);
        let controls = gtk::Box::builder()
            .css_classes(["theatre-controls"])
            .valign(gtk::Align::End)
            .build();
        for part in [
            toggle.upcast_ref::<gtk::Widget>(),
            time.upcast_ref(),
            place.upcast_ref(),
            length.upcast_ref(),
            mute.upcast_ref(),
            volume.upcast_ref(),
        ] {
            controls.append(part);
        }
        let root = gtk::Overlay::builder()
            .child(&screen)
            .css_classes(["theatre"])
            .overflow(gtk::Overflow::Hidden)
            .focusable(true)
            .build();
        root.add_overlay(&controls);

        let inner = Rc::new(Inner {
            root,
            picture,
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
            size: Cell::default(),
            says: Box::new(says),
        });
        this.replace(Rc::downgrade(&inner));
        inner.listen(&screen);
        inner.player.play();
        inner.draw();
        Ok(Self(inner))
    }

    pub fn root(&self) -> &gtk::Overlay {
        &self.0.root
    }
}

impl Inner {
    fn follow(self: &Rc<Self>) {
        self.draw();
        if self.player.status().phase == Phase::Failed {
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

    fn draw(&self) {
        let status = self.player.status();
        self.root.mark("paused", !status.playing);
        self.shape.set_shape(if status.playing {
            Shape::Pause
        } else {
            Shape::Play
        });
        set_label(&self.toggle, if status.playing { "Pause" } else { "Play" });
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
        self.place.set_range(0.0, seconds(length).max(f64::EPSILON));
        self.place.set_value(seconds(place));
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

    fn step(&self, on: bool) {
        let from = self.player.position();
        let to = if on {
            let end = self.player.duration().unwrap_or_default();
            (from + STEP).min(end)
        } else {
            from.saturating_sub(STEP)
        };
        self.player.seek(to);
        self.draw();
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
                this.player
                    .seek(Duration::from_secs_f64(to.clamp(0.0, seconds(end))));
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

        let click = gtk::GestureClick::new();
        let this = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            if let Some(this) = this.upgrade() {
                this.root.grab_focus();
                this.toggle();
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
                gdk::Key::space => this.toggle(),
                gdk::Key::Left | gdk::Key::KP_Left => this.step(false),
                gdk::Key::Right | gdk::Key::KP_Right => this.step(true),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.root.add_controller(keys);
    }
}
