//! A voice note: its waveform, to go to any place of it, and how long there is still to hear.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gtk::accessible::{Property, State};
use gtk::gdk;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_core::{Subscription, Task};
use snowdrop_view::{Active, Going, Rate, VoiceNote, bars, player_time, spoken_time};

use super::Settled;
use super::bars::Bars;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{name, set_label};
use crate::style::Mark;

/// Where a voice note is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// In a message, which is entered before the keys reach it.
    Sent,
    /// In the composer.
    Unsent,
}

impl Kind {
    const fn bars(self) -> usize {
        match self {
            Self::Sent => 47,
            Self::Unsent => 64,
        }
    }
}

/// A press on the first of them goes to the very start.
const REWIND: f64 = 2.0 / 47.0;
const STEP: f64 = 1.0;
const BIG_STEP: f64 = 5.0;

pub struct Voice(Rc<Inner>);

struct Inner {
    context: Context,
    root: gtk::Box,
    toggle: gtk::Button,
    shape: Icon,
    scrubber: gtk::Overlay,
    all: Bars,
    played: Bars,
    time: gtk::Label,
    problem: gtk::Label,
    dot: gtk::Box,
    rate: gtk::Button,
    note: RefCell<Rc<VoiceNote>>,
    media: Media,
    /// What stands for its length until that is known.
    size: String,
    /// Where the keys put it before it was played.
    begin_at: Cell<Option<f64>>,
    shown: RefCell<Option<Shown>>,
    settled: Settled,
    kind: Kind,
    listening: RefCell<Option<Task>>,
    playback: RefCell<Option<Subscription>>,
}

/// What it was drawn from.
#[derive(Clone, PartialEq)]
struct Shown {
    active: Option<Active>,
    failed: bool,
    unplayed: bool,
    rate: Rate,
    begin_at: Option<f64>,
    is_wave_known: bool,
    scale: f64,
}

/// `2×`
pub fn set_rate(button: &gtk::Button, rate: Rate) {
    let speed = rate.speed();
    button.set_label(&format!("{speed}×"));
    if let Some(label) = button.child() {
        label.add_css_class("text");
    }
    name(button, &format!("Playback speed {speed}x. Change speed"));
}

/// Shows whether a press on it plays or pauses.
pub fn set_toggle(button: &gtk::Button, shape: &Icon, going: Option<Going>) {
    let playing = matches!(going, Some(Going::Soon | Going::Playing));
    shape.set_shape(if playing { Shape::Pause } else { Shape::Play });
    set_label(
        button,
        if playing {
            "Pause voice message"
        } else {
            "Play voice message"
        },
    );
    button.update_state(&[State::Busy(going == Some(Going::Soon))]);
}

impl Voice {
    pub fn new(
        context: &Context,
        note: VoiceNote,
        media: Media,
        size: String,
        settled: Settled,
        kind: Kind,
    ) -> Self {
        let reachable = kind == Kind::Unsent;
        let shape = Icon::new(Shape::Play, 18).filled();
        let toggle = gtk::Button::builder()
            .css_classes(["voice-toggle"])
            .child(&shape)
            .valign(gtk::Align::Center)
            .focusable(reachable)
            .build();
        let (all, played) = (Bars::new("voice-bars"), Bars::new("voice-bars"));
        played.mark("played", true);
        let scrubber = gtk::Overlay::builder()
            .css_classes(["voice-scrubber"])
            .child(&all)
            .hexpand(true)
            .accessible_role(gtk::AccessibleRole::Slider)
            .build();
        scrubber.set_cursor_from_name(Some("pointer"));
        scrubber.add_overlay(&played);
        name(&scrubber, "Voice message position");
        let label = |class: &str| gtk::Label::builder().css_classes([class]).build();
        let (time, problem) = (label("voice-time"), label("voice-problem"));
        problem.set_text("Can't play this");
        let dot = gtk::Box::builder()
            .css_classes(["voice-dot"])
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Img)
            .tooltip_text("Not played yet")
            .build();
        name(&dot, "Not played yet");
        let rate = gtk::Button::builder()
            .css_classes(["voice-rate"])
            .valign(gtk::Align::Center)
            .focusable(reachable)
            .build();
        let meta = gtk::Box::builder()
            .css_classes(["voice-meta"])
            .halign(gtk::Align::End)
            .build();
        for part in [
            time.upcast_ref::<gtk::Widget>(),
            problem.upcast_ref(),
            dot.upcast_ref(),
            rate.upcast_ref(),
        ] {
            meta.append(part);
        }
        let root = gtk::Box::builder()
            .css_classes(["voice-player"])
            .hexpand(true)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.mark("unsent", reachable);
        name(&root, "Voice message");
        root.append(&toggle);
        root.append(&scrubber);
        root.append(&meta);
        let inner = Rc::new(Inner {
            context: context.clone(),
            root,
            toggle,
            shape,
            scrubber,
            all,
            played,
            time,
            problem,
            dot,
            rate,
            note: RefCell::new(Rc::new(note)),
            media,
            size,
            begin_at: Cell::default(),
            shown: RefCell::default(),
            settled,
            kind,
            listening: RefCell::default(),
            playback: RefCell::default(),
        });
        inner.listen();
        inner.find_wave();
        inner.draw();
        Self(inner)
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }

    pub fn focus(&self) -> bool {
        self.0.toggle.grab_focus()
    }

    pub fn draw(&self) {
        self.0.draw();
    }

    /// Its message went out, and is known by another name.
    pub fn is_now(&self, note: VoiceNote) {
        let before = Rc::clone(&self.0.note.borrow());
        if *before != note {
            let now = Rc::new(note);
            self.0.note.replace(Rc::clone(&now));
            self.0.context.voices.is_sent_as(&before, &now);
        }
    }
}

impl Inner {
    fn note(&self) -> Rc<VoiceNote> {
        Rc::clone(&self.note.borrow())
    }

    fn active(&self) -> Option<Active> {
        let playback = self.context.voices.playback.get();
        playback.of(&self.note()).cloned()
    }

    fn length(&self, active: Option<&Active>) -> Option<Duration> {
        let wave = self.context.voices.known_wave(&self.note());
        let known = wave.and_then(|wave| wave.length);
        let length = known.or_else(|| active.and_then(|active| active.length));
        length.filter(|length| !length.is_zero())
    }

    /// Where it is, as a part of its length.
    fn part(&self, active: Option<&Active>, length: Option<Duration>) -> f64 {
        match (active, length) {
            (Some(active), Some(length)) => active.position.div_duration_f64(length).min(1.0),
            (Some(_), None) => 0.0,
            (None, _) => self.begin_at.get().unwrap_or_default(),
        }
    }

    fn draw(&self) {
        let note = self.note();
        let voices = &self.context.voices;
        let next = {
            let playback = voices.playback.get();
            Shown {
                active: playback.of(&note).cloned(),
                failed: playback.has_failed(&note),
                unplayed: voices.is_unplayed(&note),
                rate: playback.rate,
                begin_at: self.begin_at.get(),
                is_wave_known: voices.known_wave(&note).is_some(),
                scale: self.context.scale(),
            }
        };
        let before = self.shown.replace(Some(next.clone()));
        if before.as_ref() == Some(&next) {
            return;
        }
        let had_rate = before.is_some_and(|before| before.active.is_some());
        if had_rate == next.active.is_some() {
            self.show(&next);
        } else {
            self.settled.around(&self.root, || self.show(&next));
        }
    }

    fn show(&self, now: &Shown) {
        let active = now.active.as_ref();
        set_toggle(&self.toggle, &self.shape, active.map(|active| active.going));
        let length = self.length(active);
        let part = self.part(active, length);

        let wave = self.context.voices.known_wave(&self.note());
        let count = self.kind.bars();
        let bars = bars(wave.as_ref().map_or(&[], |wave| &wave.levels), count);
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "from none to all of a few bars"
        )]
        let played = (part * count as f64).round() as usize;
        self.played.draw(&bars, 0..played, now.scale);
        self.all.draw(&bars, played..count, now.scale);
        self.scrubber.mark("pending", !now.is_wave_known);

        let position = length.map(|length| length.mul_f64(part));
        let has_begun = active.is_some() || now.begin_at.is_some();
        let left = length
            .zip(position.filter(|_| has_begun))
            .map(|(length, position)| length.saturating_sub(position));
        let time = left.or(length).map(player_time);
        self.time.set_text(time.as_ref().unwrap_or(&self.size));
        self.time.mark("unplayed", now.unplayed);
        self.time.set_visible(!now.failed);
        self.problem.set_visible(now.failed);
        self.dot.set_visible(now.unplayed);
        self.rate.set_visible(active.is_some());
        set_rate(&self.rate, now.rate);

        let here = position.unwrap_or_default();
        let end = length.map_or(1.0, |length| length.as_secs_f64().round().max(1.0));
        let said = match length {
            Some(length) => format!("{} of {}", spoken_time(here), spoken_time(length)),
            None => spoken_time(here),
        };
        self.scrubber.update_property(&[
            Property::ValueMin(0.0),
            Property::ValueMax(end),
            Property::ValueNow(here.as_secs_f64().round().min(end)),
            Property::ValueText(&said),
        ]);
    }

    fn find_wave(self: &Rc<Self>) {
        let voices = self.context.voices.clone();
        if voices.known_wave(&self.note()).is_some() {
            return;
        }
        let (this, note, media) = (Rc::downgrade(self), self.note(), self.media.clone());
        let work = async move {
            let wave = voices.wave(&note, &media).await;
            if let Some(this) = this.upgrade() {
                // Its message may have gone out meanwhile, and it has another name.
                if let Some(wave) = wave {
                    voices.know_wave(&this.note(), wave);
                }
                this.draw();
            }
        };
        let runtime = &self.context.app.app().runtime;
        self.listening.replace(Some(runtime.spawn(work)));
    }

    fn play(&self, at: Option<f64>) {
        self.begin_at.set(None);
        let voices = &self.context.voices;
        voices.play(&self.note(), Some(self.media.clone()), at);
    }

    fn toggle(&self) {
        let going = self.active().map(|active| active.going);
        match going {
            Some(Going::Soon | Going::Playing) => self.context.voices.pause(),
            Some(Going::Paused) => self.play(None),
            None => self.play(self.begin_at.get()),
        }
    }

    /// Goes to a place and nothing else, as a slider does.
    fn go_to(&self, part: f64) {
        if self.active().is_some() {
            self.context.voices.seek(part);
        } else {
            self.begin_at.set(Some(part.clamp(0.0, 1.0)));
            self.draw();
        }
    }

    fn step(&self, seconds: f64) {
        let active = self.active();
        let length = self.length(active.as_ref());
        if let Some(length) = length {
            let part = self.part(active.as_ref(), Some(length));
            self.go_to(part + seconds / length.as_secs_f64());
        }
    }

    fn key(&self, key: gdk::Key) -> bool {
        use gdk::Key;
        match key {
            Key::Right | Key::Up | Key::KP_Right | Key::KP_Up => self.step(STEP),
            Key::Left | Key::Down | Key::KP_Left | Key::KP_Down => self.step(-STEP),
            Key::Page_Up | Key::KP_Page_Up => self.step(BIG_STEP),
            Key::Page_Down | Key::KP_Page_Down => self.step(-BIG_STEP),
            Key::Home | Key::KP_Home => self.go_to(0.0),
            Key::End | Key::KP_End => self.go_to(1.0),
            _ => return false,
        }
        true
    }

    fn part_at(&self, x: f64) -> f64 {
        let part = x / f64::from(self.scrubber.width().max(1));
        if part <= REWIND { 0.0 } else { part.min(1.0) }
    }

    fn listen(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let playback = self.context.voices.playback.subscribe(move || {
            if let Some(this) = this.upgrade() {
                this.draw();
            }
        });
        self.playback.replace(Some(playback));
        let this = Rc::downgrade(self);
        self.toggle.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.toggle();
            }
        });
        let voices = self.context.voices.clone();
        self.rate.connect_clicked(move |_| voices.next_rate());

        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, held| {
            let held = held & gtk::accelerator_get_default_mod_mask();
            let taken = held.is_empty() && this.upgrade().is_some_and(|this| this.key(key));
            taken.into()
        });
        self.scrubber.add_controller(keys);

        let drag = gtk::GestureDrag::new();
        let this = Rc::downgrade(self);
        drag.connect_drag_begin(move |drag, x, _| {
            let Some(this) = this.upgrade() else { return };
            drag.set_state(gtk::EventSequenceState::Claimed);
            // The keys go on from there.
            this.scrubber.set_focusable(true);
            this.scrubber.grab_focus();
            this.play(Some(this.part_at(x)));
        });
        let this = Rc::downgrade(self);
        drag.connect_drag_update(move |drag, by, _| {
            let begun = this.upgrade().zip(drag.start_point());
            if let Some((this, (x, _))) = begun
                && this.active().is_some()
            {
                this.context.voices.seek(this.part_at(x + by));
            }
        });
        self.scrubber.add_controller(drag);
        // It is reached once the message is entered, like the buttons.
        self.scrubber.set_focusable(self.kind == Kind::Unsent);
    }
}
