//! The composer while a voice note is recorded, and while a recorded one waits to be sent.

use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::backend::{FileData, Media};
use snowdrop_domain::ConversationId;
use snowdrop_view::compose::{Phase, Recording, StagedFile, StagedId};
use snowdrop_view::{VoiceNote, player_time};

use super::levels::LevelBars;
use crate::chat::files::Settled;
use crate::chat::files::voice::{Kind, Voice};
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::layout::hide;
use crate::parts::{name, set_label};
use crate::style::Mark;

const LIMITS: &str =
    "Voice messages are limited to one hour. Recording stops if you switch to another app.";

/// What the user does with a recording.
pub struct Does {
    pub cancel: Rc<dyn Fn()>,
    pub send: Rc<dyn Fn()>,
    /// They went to another app.
    pub leave: Rc<dyn Fn()>,
    pub escape: Rc<dyn Fn()>,
}

fn small(label: &str, variant: Variant, does: &Rc<dyn Fn()>) -> gtk::Button {
    let button = button(label, variant);
    button.add_css_class("small");
    let does = Rc::clone(does);
    button.connect_clicked(move |_| does());
    button
}

/// Cancel, and Send.
fn actions(does: &Does) -> (gtk::Box, gtk::Button) {
    let root = gtk::Box::builder()
        .css_classes(["recorder-actions"])
        .valign(gtk::Align::Center)
        .build();
    root.append(&small("Cancel", Variant::Ghost, &does.cancel));
    let send = small("Send", Variant::Primary, &does.send);
    set_label(&send, "Send voice message");
    send.set_tooltip_text(None);
    root.append(&send);
    (root, send)
}

pub struct RecorderBar {
    pub root: gtk::Box,
    context: Context,
    bar: gtk::Box,
    timer: gtk::Label,
    levels: LevelBars,
    send: gtk::Button,
    window: gtk::Window,
    keys: gtk::EventControllerKey,
    blur: Option<glib::SignalHandlerId>,
}

impl RecorderBar {
    pub fn new(context: &Context, window: &gtk::Window, does: &Does) -> Self {
        let dot = gtk::Box::builder()
            .css_classes(["recorder-dot"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .valign(gtk::Align::Center)
            .build();
        let timer = gtk::Label::builder()
            .css_classes(["recorder-timer"])
            .xalign(0.0)
            .build();
        let levels = LevelBars::default();
        let (actions, send) = actions(does);
        let bar = gtk::Box::builder()
            .css_classes(["recorder"])
            .accessible_role(gtk::AccessibleRole::Group)
            .focusable(true)
            .build();
        name(&bar, "Voice message recorder");
        bar.append(&dot);
        bar.append(&timer);
        bar.append(&levels);
        bar.append(&actions);
        let limits = gtk::Label::builder()
            .label(LIMITS)
            .css_classes(["recorder-limits"])
            .wrap(true)
            .xalign(0.0)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar);
        hide("below-480", &limits);
        root.append(&limits);

        // Wherever the focus is, and before anything else that Escape does.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (escape, of) = (Rc::clone(&does.escape), window.downgrade());
        keys.connect_key_pressed(move |_, key, _, _| {
            let focus = of
                .upgrade()
                .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
            // There it closes what is open.
            let is_in_menu =
                focus.is_some_and(|focus| focus.ancestor(gtk::Popover::static_type()).is_some());
            let is_for_this = key == gdk::Key::Escape && !is_in_menu;
            if is_for_this {
                escape();
            }
            is_for_this.into()
        });
        window.add_controller(keys.clone());
        let leave = Rc::clone(&does.leave);
        let blur = window.connect_is_active_notify(move |window| {
            if !window.is_active() {
                leave();
            }
        });
        Self {
            root,
            context: context.clone(),
            bar,
            timer,
            levels,
            send,
            window: window.clone(),
            keys,
            blur: Some(blur),
        }
    }

    pub fn draw(&self, now: &Recording) {
        let starts = now.phase == Phase::Starting;
        if starts != self.bar.has_css_class("data-starting") || self.timer.text().is_empty() {
            self.bar.announce(
                if starts {
                    "Starting the microphone"
                } else {
                    "Recording voice message. Press Escape to stop."
                },
                gtk::AccessibleAnnouncementPriority::Medium,
            );
        }
        self.bar.mark("starting", starts);
        self.bar
            .update_state(&[gtk::accessible::State::Busy(starts)]);
        let can_send = now.phase == Phase::Recording;
        if !can_send && self.send.is_focus() {
            self.bar.grab_focus();
        }
        self.send.set_sensitive(can_send);
        let since = now.since.unwrap_or_else(|| self.now());
        let millis = u64::try_from(self.now() - since).unwrap_or_default();
        self.timer
            .set_text(&player_time(Duration::from_millis(millis)));
        self.levels.draw(&now.levels, self.context.scale());
    }

    fn now(&self) -> i64 {
        self.context.app.app().runtime.now()
    }

    pub fn focus(&self) -> bool {
        self.bar.grab_focus()
    }
}

impl Drop for RecorderBar {
    fn drop(&mut self) {
        self.window.remove_controller(&self.keys);
        if let Some(blur) = self.blur.take() {
            self.window.disconnect(blur);
        }
    }
}

/// It is silent once it goes.
pub struct DraftBar {
    pub root: gtk::Box,
    pub id: StagedId,
    context: Context,
    note: VoiceNote,
    voice: Rc<Voice>,
}

impl DraftBar {
    /// None for what is no recording.
    pub fn new(
        context: &Context,
        chat: &ConversationId,
        staged: &StagedFile,
        does: &Does,
    ) -> Option<Self> {
        let FileData::Memory(bytes) = &staged.file.data else {
            return None;
        };
        let media = Media {
            content_type: staged.file.content_type.clone(),
            bytes: bytes.clone(),
        };
        let note = VoiceNote::unsent(chat.clone(), staged.id.number());
        context.voices.know_wave(&note, staged.wave.clone()?);
        let voice = Rc::new_cyclic(|voice: &std::rc::Weak<Voice>| {
            let voice = voice.clone();
            // The button that had the focus is gone.
            let settled = Settled(Rc::new(move |lost| {
                if let Some(voice) = voice.upgrade().filter(|_| lost) {
                    voice.focus();
                }
            }));
            Voice::new(
                context,
                note.clone(),
                media,
                String::new(),
                settled,
                Kind::Unsent,
            )
        });
        let root = gtk::Box::builder()
            .css_classes(["recorder"])
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.hook("voice-draft");
        name(&root, "Voice message to send");
        root.append(voice.root());
        root.append(&actions(does).0);
        let keys = gtk::EventControllerKey::new();
        let escape = Rc::clone(&does.escape);
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_escape = key == gdk::Key::Escape;
            if is_escape {
                escape();
            }
            is_escape.into()
        });
        root.add_controller(keys);
        Some(Self {
            root,
            id: staged.id,
            context: context.clone(),
            note,
            voice,
        })
    }

    pub fn focus(&self) -> bool {
        self.voice.focus()
    }
}

impl Drop for DraftBar {
    fn drop(&mut self) {
        self.context.voices.silence(&self.note);
    }
}
