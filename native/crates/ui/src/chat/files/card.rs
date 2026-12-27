//! Any other file: its name, how large it is, and a button to keep it. A sound can be played there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_domain::MessageId;
use snowdrop_domain::attachments::{AttachmentKind, attachment_kind, is_voice_note};
use snowdrop_domain::message::Attachment;
use snowdrop_player::{Phase, Player};
use snowdrop_view::{Attached, File, FileState, Offer, VoiceNote};

use super::voice::{Kind, Voice};
use super::{Settled, offer_icon};
use crate::context::Context;
use crate::downloads;
use crate::icon::{Icon, Shape};
use crate::keyed::Drawn;
use crate::parts::set_label;
use crate::plan::{Plan, Planned};
use crate::steering::Steering;

#[derive(Clone)]
pub struct Entry {
    pub all: Rc<Attached>,
    pub message: MessageId,
    pub file: Attachment,
}

impl Entry {
    fn note(&self) -> VoiceNote {
        VoiceNote {
            chat: self.all.chat.clone(),
            id: self.message.clone(),
            message: Some(self.all.message.clone()),
            file: self.file.clone(),
        }
    }
}

/// How wide it is, if there is room, in px of the design.
const WIDTH: u32 = 400;

pub struct Card(Rc<Inner>);

struct Inner {
    context: Context,
    root: gtk::Box,
    plan: Planned,
    /// It, or a voice note in its place.
    card: gtk::Box,
    text: gtk::Box,
    title: gtk::Label,
    meta: gtk::Label,
    button: gtk::Button,
    icon: Icon,
    entry: RefCell<Entry>,
    file: RefCell<Option<File>>,
    settled: Settled,
    sound: RefCell<Heard>,
    /// It was tried, and is no sound that can be played.
    is_mute: Cell<bool>,
}

#[derive(Default)]
enum Heard {
    #[default]
    Not,
    Soon(#[allow(dead_code, reason = "held")] Opening),
    Sound(Steering),
    Voice(gtk::Box, Voice),
}

/// A player that is on its way, until it is dropped.
struct Opening(glib::JoinHandle<()>);

impl Drop for Opening {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn keep_button(icon: &Icon) -> gtk::Button {
    gtk::Button::builder()
        .css_classes(["file-button"])
        .child(icon)
        .valign(gtk::Align::Center)
        .focusable(false)
        .build()
}

impl Card {
    pub fn new(context: &Context, entry: &Entry, settled: Settled) -> Self {
        let line = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build()
        };
        let (title, meta) = (line("file-name"), line("file-meta"));
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["file-text"])
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(&title);
        text.append(&meta);
        let icon = Icon::new(Shape::Download, 18);
        let button = keep_button(&icon);
        let card = gtk::Box::builder().css_classes(["file-card"]).build();
        let picture = Icon::new(Shape::FileText, 28).with_lines(1.5);
        picture.add_css_class("file-icon");
        card.append(&picture);
        card.append(&text);
        card.append(&button);
        let (root, plan) = Planned::parent("file");
        root.append(&card);

        let this = Rc::new(Inner {
            context: context.clone(),
            root,
            plan,
            card,
            text,
            title,
            meta,
            button,
            icon,
            entry: RefCell::new(entry.clone()),
            file: RefCell::default(),
            settled,
            sound: RefCell::default(),
            is_mute: Cell::default(),
        });
        let changed = Rc::downgrade(&this);
        let file = context.files.show(&entry.all, &entry.file, move || {
            if let Some(this) = changed.upgrade() {
                this.settled.around(&this.root, || this.draw());
            }
        });
        this.file.replace(Some(file));
        this.button.connect_clicked(this.presses());
        Self(this)
    }

    pub fn is_sent_as(&self, file: &Attachment) {
        if let Some(shown) = &*self.0.file.borrow() {
            shown.is_sent_as(file);
        }
    }
}

impl Inner {
    fn draw(self: &Rc<Self>) {
        let file = self.file.borrow();
        let Some(file) = &*file else { return };
        self.plan.set_plan(Plan::Card(WIDTH), self.context.scale());
        self.follow(file);
        let title = file.title();
        self.title.set_text(&title);
        self.title.set_tooltip_text(Some(&title));
        let says = file.card(self.entry.borrow().all.pending);
        let is_heard = matches!(&*self.sound.borrow(), Heard::Sound(_));
        self.meta.set_text(&says.says);
        self.meta.set_visible(!is_heard && !says.says.is_empty());
        self.meta.set_tooltip_text(says.detail);
        let ready = matches!(file.state(), FileState::Ready(_));
        let offer = file.offer();
        self.button.set_visible(ready || offer.is_some());
        let shape = offer.map_or(Shape::Download, offer_icon);
        self.icon.set_shape(shape);
        set_label(
            &self.button,
            &match offer {
                None => "Download".to_owned(),
                Some(Offer::Download) => format!("Download {title}"),
                Some(other) => other.label().to_owned(),
            },
        );
    }

    // What can be heard

    /// Has a player for a sound that is here, and none for anything else.
    fn follow(self: &Rc<Self>, file: &File) {
        let entry = self.entry.borrow().clone();
        let is_sound = attachment_kind(&entry.file) == AttachmentKind::Audio;
        let is_voice = is_voice_note(&entry.file);
        let media = file.media();
        let media = media.filter(|_| is_voice || (is_sound && !self.is_mute.get()));
        let Some(media) = media else {
            self.put(Heard::Not);
            return;
        };
        match &*self.sound.borrow() {
            Heard::Voice(_, voice) => {
                voice.is_now(entry.note());
                voice.draw();
                return;
            }
            Heard::Soon(_) | Heard::Sound(_) => return,
            Heard::Not => {}
        }
        if is_voice {
            let size = file.card(false).says;
            let voice = Voice::new(
                &self.context,
                entry.note(),
                media,
                size,
                self.settled.clone(),
                Kind::Sent,
            );
            let row = gtk::Box::builder().css_classes(["voice"]).build();
            let button = keep_button(&Icon::new(Shape::Download, 18));
            set_label(&button, "Download");
            button.connect_clicked(self.presses());
            row.append(voice.root());
            row.append(&button);
            self.put(Heard::Voice(row, voice));
        } else {
            self.open(media);
        }
    }

    /// Shows what plays it, in the place of what did before.
    fn put(&self, sound: Heard) {
        match &sound {
            Heard::Voice(row, _) => self.root.append(row),
            Heard::Sound(steering) => self.text.append(steering.root()),
            Heard::Soon(_) | Heard::Not => {}
        }
        self.card.set_visible(!matches!(sound, Heard::Voice(..)));
        match self.sound.replace(sound) {
            Heard::Voice(row, _) => self.root.remove(&row),
            Heard::Sound(steering) => self.text.remove(steering.root()),
            Heard::Soon(_) | Heard::Not => {}
        }
    }

    fn open(self: &Rc<Self>, media: Media) {
        let this = Rc::downgrade(self);
        let output = self.context.sound;
        let work = async move {
            let is_ready = snowdrop_player::ready().await;
            let hears = this.clone();
            let changed = move || {
                if let Some(this) = hears.upgrade() {
                    this.hear();
                }
            };
            let player = is_ready.and_then(|()| Player::sound(media.bytes, output, changed));
            let Some(this) = this.upgrade() else { return };
            this.settled.around(&this.root, || {
                match player {
                    Ok(player) => this.put(Heard::Sound(Steering::new(player))),
                    Err(error) => {
                        log::error!("{error}");
                        this.is_mute.set(true);
                    }
                }
                this.draw();
            });
        };
        let opening = glib::spawn_future_local(work);
        self.put(Heard::Soon(Opening(opening)));
    }

    fn hear(self: &Rc<Self>) {
        let failed = {
            let sound = self.sound.borrow();
            let Heard::Sound(steering) = &*sound else {
                return;
            };
            steering.draw();
            steering.player().status().phase == Phase::Failed
        };
        if failed {
            self.is_mute.set(true);
            self.settled.around(&self.root, || self.draw());
        }
    }

    fn presses(self: &Rc<Self>) -> impl Fn(&gtk::Button) + 'static {
        let this = Rc::downgrade(self);
        move |_| {
            if let Some(this) = this.upgrade() {
                this.press();
            }
        }
    }

    fn press(&self) {
        let file = self.file.borrow();
        let Some(file) = &*file else { return };
        let Some(media) = file.media() else {
            file.accept();
            return;
        };
        let name = self.entry.borrow().file.file_name.clone();
        downloads::keep(&self.context, name, media);
    }
}

impl Drawn<Entry> for Card {
    fn root(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }

    fn draw(&self, now: &Entry) {
        self.0.entry.replace(now.clone());
        if let Some(file) = &*self.0.file.borrow() {
            file.set_held(now.all.held);
        }
        self.0.draw();
    }
}
