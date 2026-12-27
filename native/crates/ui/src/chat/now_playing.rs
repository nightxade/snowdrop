//! The voice note that plays, over whichever chat is open: whose it is and how far, with what
//! stops it.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::accessible::Property;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_view::{Active, Going, VoiceNote, player_time, spoken_time};

use super::files::voice::{set_rate, set_toggle};
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::parts::{holds_focus, name, set_label};

pub struct NowPlaying {
    pub root: gtk::Box,
    _watching: Subscription,
}

struct Inner {
    context: Context,
    root: gtk::Box,
    toggle: gtk::Button,
    shape: Icon,
    title: gtk::Label,
    time: gtk::Label,
    rate: gtk::Button,
    /// The one it was about last.
    note: RefCell<Option<Rc<VoiceNote>>>,
}

impl NowPlaying {
    pub fn new(context: &Context) -> Self {
        let shape = Icon::new(Shape::Pause, 16).filled();
        let button = |class: &str| {
            gtk::Button::builder()
                .css_classes([class])
                .valign(gtk::Align::Center)
                .build()
        };
        let (toggle, rate, close) = (
            button("playing-toggle"),
            button("voice-rate"),
            button("playing-close"),
        );
        toggle.set_child(Some(&shape));
        close.set_child(Some(&Icon::new(Shape::X, 16)));
        set_label(&close, "Close voice message player");
        let title = gtk::Label::builder()
            .css_classes(["playing-title"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let time = gtk::Label::builder().css_classes(["playing-time"]).build();
        let says = gtk::Box::builder()
            .css_classes(["playing-state"])
            .hexpand(true)
            .build();
        says.append(&title);
        says.append(
            &gtk::Label::builder()
                .label("·")
                .css_classes(["playing-time"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build(),
        );
        says.append(&time);
        let root = gtk::Box::builder()
            .css_classes(["now-playing"])
            .accessible_role(gtk::AccessibleRole::Group)
            .visible(false)
            .build();
        name(&root, "Voice message playing");
        for part in [
            toggle.upcast_ref::<gtk::Widget>(),
            says.upcast_ref(),
            rate.upcast_ref(),
            close.upcast_ref(),
        ] {
            root.append(part);
        }

        let voices = context.voices.clone();
        close.connect_clicked(move |_| voices.stop());
        let voices = context.voices.clone();
        rate.connect_clicked(move |_| voices.next_rate());
        let voices = context.voices.clone();
        toggle.connect_clicked(move |_| {
            let going = voices.playback.get().active.as_ref().map(|a| a.going);
            if going == Some(Going::Paused) {
                voices.resume();
            } else {
                voices.pause();
            }
        });
        let inner = Inner {
            context: context.clone(),
            root: root.clone(),
            toggle,
            shape,
            title,
            time,
            rate,
            note: RefCell::default(),
        };
        let playback = &context.voices.playback;
        let watching = playback.watch(
            |playback| (playback.active.clone(), playback.rate),
            move |(active, _)| inner.draw(active.as_ref()),
        );
        Self {
            root,
            _watching: watching,
        }
    }
}

impl Inner {
    fn draw(&self, active: Option<&Active>) {
        let Some(active) = active else {
            let had_focus = holds_focus(&self.root);
            self.root.set_visible(false);
            let note = self.note.take();
            if let Some(note) = note.filter(|_| had_focus) {
                self.give_focus(&note);
            }
            return;
        };
        self.note.replace(Some(Rc::clone(&active.note)));
        let voices = &self.context.voices;
        self.title.set_text(&voices.speaker(&active.note));
        self.time.set_text(&player_time(active.position));
        self.time
            .update_property(&[Property::Label(&spoken_time(active.position))]);
        set_toggle(&self.toggle, &self.shape, Some(active.going));
        // It goes with the note it is about, not from under the keyboard.
        let is_heard = active.going == Going::Playing;
        if !is_heard && self.rate.is_focus() {
            self.toggle.grab_focus();
        }
        self.rate.set_visible(is_heard);
        set_rate(&self.rate, voices.playback.get().rate);
        self.root.set_visible(true);
    }

    /// To its message, if that is there, or else to the messages.
    fn give_focus(&self, note: &VoiceNote) {
        if let Some(rows) = self.context.chat.rows() {
            rows.focus_list();
            let is_open = self.context.app.stores.ui.get().selected() == Some(&note.chat);
            if is_open {
                rows.focus(&note.id);
            }
        }
    }
}
