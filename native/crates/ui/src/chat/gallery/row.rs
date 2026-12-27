//! A sound, a file or a link in the gallery. Sounds and files are only fetched when asked for.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_domain::attachments::is_voice_note;
use snowdrop_player::{Phase, Player};
use snowdrop_view::{Attached, File, FileState, GalleryKind, Offer, Shared, SharedWhat};

use super::super::files::{has_focus as has_seen_focus, offer_icon};
use super::super::found::column;
use super::super::preview::Banner;
use super::Here;
use crate::downloads;
use crate::icon::{Icon, Shape};
use crate::parts::{holds_focus, icon_button, line, name, set_label};
use crate::steering::Steering;
use crate::style::Mark;

/// How wide and high the picture of a link is, in px of the design.
const THUMB: (u32, u32) = (40, 40);

pub struct Row(Rc<Inner>);

struct Inner {
    here: Here,
    kind: GalleryKind,
    root: gtk::Box,
    leading: gtk::Overlay,
    title: gtk::Label,
    url: gtk::Button,
    url_text: gtk::Label,
    meta: gtk::Label,
    /// Plays or keeps it.
    button: gtk::Button,
    /// Goes to its message.
    jump: gtk::Button,
    /// How it is coming along, and what can be done about it.
    pending: gtk::Box,
    spinner: Icon,
    says: gtk::Label,
    offer: gtk::Button,
    offer_icon: Icon,
    offer_says: gtk::Label,
    below: gtk::Box,
    shared: RefCell<Shared>,
    /// Once it was asked for.
    file: RefCell<Option<File>>,
    is_kept: Cell<bool>,
    sound: RefCell<Sound>,
    thumb: RefCell<Option<Banner>>,
}

#[derive(Default)]
enum Sound {
    #[default]
    None,
    Soon(#[allow(dead_code, reason = "held")] Opening),
    Here(Steering),
}

/// A player that is on its way, until it is dropped.
struct Opening(glib::JoinHandle<()>);

impl Drop for Opening {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Row {
    pub fn new(here: &Here, kind: GalleryKind, shared: &Shared) -> Self {
        let (shape, size) = match &shared.what {
            SharedWhat::Link(_) => (Shape::Link, 18),
            SharedWhat::File { .. } if kind == GalleryKind::Files => (Shape::FileText, 22),
            SharedWhat::File { file, .. } if is_voice_note(file) => (Shape::Mic, 20),
            SharedWhat::File { .. } => (Shape::Music, 20),
        };
        let icon = Icon::new(shape, size);
        icon.set_hexpand(true);
        let leading = gtk::Overlay::builder()
            .css_classes(["gallery-leading"])
            .child(&icon)
            .overflow(gtk::Overflow::Hidden)
            .hexpand(false)
            .valign(gtk::Align::Center)
            .build();
        let title = line("gallery-name");
        let url_text = line("gallery-url");
        let url = gtk::Button::builder()
            .child(&url_text)
            .accessible_role(gtk::AccessibleRole::Link)
            .build();
        let meta = line("gallery-meta");
        let text = column("gallery-text");
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        for part in [title.upcast_ref::<gtk::Widget>(), url.upcast_ref()] {
            text.append(part);
        }
        text.append(&meta);
        let play = if kind == GalleryKind::Audio {
            Shape::Play
        } else {
            Shape::Download
        };
        let button = icon_button(play, "", "small");
        let jump = icon_button(Shape::MessageSquare, "Go to message", "small");
        jump.hook("gallery-jump");
        let spinner = Icon::new(Shape::Loader, 14);
        spinner.mark("spinning", true);
        let says = gtk::Label::builder().wrap(true).xalign(0.0).build();
        let offer_icon = Icon::new(Shape::Download, 14);
        let offer_says = gtk::Label::new(None);
        let offer = gtk::Button::builder()
            .css_classes(["gallery-offer"])
            .child(&crate::parts::row(&[
                offer_icon.upcast_ref(),
                offer_says.upcast_ref(),
            ]))
            .build();
        let pending = gtk::Box::builder()
            .css_classes(["gallery-pending"])
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        for part in [spinner.upcast_ref::<gtk::Widget>(), says.upcast_ref()] {
            pending.append(part);
        }
        pending.append(&offer);
        let top = gtk::Box::builder().css_classes(["gallery-line"]).build();
        for part in [leading.upcast_ref::<gtk::Widget>(), text.upcast_ref()] {
            top.append(part);
        }
        top.append(&button);
        top.append(&jump);
        let below = column("gallery-below");
        below.append(&pending);
        let root = column("gallery-row");
        root.set_accessible_role(gtk::AccessibleRole::ListItem);
        root.append(&top);
        root.append(&below);
        let this = Rc::new(Inner {
            here: here.clone(),
            kind,
            root,
            leading,
            title,
            url,
            url_text,
            meta,
            button,
            jump,
            pending,
            spinner,
            says,
            offer,
            offer_icon,
            offer_says,
            below,
            shared: RefCell::new(shared.clone()),
            file: RefCell::default(),
            is_kept: Cell::default(),
            sound: RefCell::default(),
            thumb: RefCell::default(),
        });
        this.listen();
        Self(this)
    }

    pub fn root(&self) -> &gtk::Box {
        &self.0.root
    }

    pub fn draw(&self, now: &Shared) {
        self.0.shared.replace(now.clone());
        if let (Some(file), SharedWhat::File { all, .. }) = (&*self.0.file.borrow(), &now.what) {
            file.set_held(all.held);
        }
        self.0.draw();
    }

    /// Only the picture of a link comes by itself.
    pub fn set_near(&self, is_near: bool) {
        let picture = self.0.picture().filter(|_| is_near);
        if self.0.thumb.borrow().is_some() == picture.is_some() {
            return;
        }
        let context = &self.0.here.context;
        let thumb = picture.map(|of| Banner::new(context, "gallery-thumb", &of, THUMB));
        if let Some(thumb) = &thumb {
            self.0.leading.add_overlay(thumb.root());
        }
        if let Some(before) = self.0.thumb.replace(thumb) {
            self.0.leading.remove_overlay(before.root());
        }
    }
}

impl Inner {
    fn listen(self: &Rc<Self>) {
        let with = |act: fn(&Rc<Self>)| {
            let of = Rc::downgrade(self);
            move |_: &gtk::Button| {
                if let Some(this) = of.upgrade() {
                    act(&this);
                }
            }
        };
        self.button.connect_clicked(with(Self::press));
        self.offer.connect_clicked(with(|this| {
            if let Some(file) = &*this.file.borrow() {
                file.accept();
            }
        }));
        self.url.connect_clicked(with(|this| {
            if let SharedWhat::Link(link) = &this.shared.borrow().what {
                (this.here.context.open_link)(&link.url);
            }
        }));
        self.jump.connect_clicked(with(|this| {
            let message = this.shared.borrow().message.clone();
            this.here.go_to(&message);
        }));
    }

    /// The picture of a link that was let in.
    fn picture(&self) -> Option<Attached> {
        match &self.shared.borrow().what {
            SharedWhat::Link(link) if !link.held => link.picture.clone(),
            _ => None,
        }
    }

    /// The first press fetches it.
    fn press(self: &Rc<Self>) {
        let media = self.file.borrow().as_ref().and_then(File::media);
        if let Some(media) = media {
            self.keep(media);
            return;
        }
        let shared = self.shared.borrow().clone();
        let SharedWhat::File { all, file } = &shared.what else {
            return;
        };
        let of = Rc::downgrade(self);
        let file = self.here.context.files.show(all, file, move || {
            if let Some(this) = of.upgrade() {
                this.draw();
            }
        });
        self.file.replace(Some(file));
        self.draw();
    }

    fn keep(&self, media: Media) {
        let name = match &self.shared.borrow().what {
            SharedWhat::File { file, .. } => file.file_name.clone(),
            SharedWhat::Link(_) => None,
        };
        downloads::keep(&self.here.context, name, media);
    }

    fn draw(self: &Rc<Self>) {
        let had_focus = holds_focus(&self.root);
        self.draw_words();
        self.draw_file();
        // The button that was pressed gave way to something else.
        if had_focus && !has_seen_focus(&self.root) {
            let is_below = self.below.child_focus(gtk::DirectionType::TabForward);
            if !is_below {
                self.jump.grab_focus();
            }
        }
    }

    fn draw_words(&self) {
        let shared = self.shared.borrow();
        self.title.set_text(shared.title());
        self.title.set_tooltip_text(Some(shared.title()));
        self.meta.set_text(&shared.about());
        let link = match &shared.what {
            SharedWhat::Link(link) => Some(link),
            SharedWhat::File { .. } => None,
        };
        self.url.set_visible(link.is_some());
        self.button.set_visible(link.is_none());
        if let Some(link) = link {
            self.url_text.set_text(&link.url);
            name(&self.url, &link.url);
            // A stranger's is read, and not followed.
            self.url.set_sensitive(!link.held);
            let cursor = (!link.held).then_some("pointer");
            self.url.set_cursor_from_name(cursor);
        }
    }

    fn draw_file(self: &Rc<Self>) {
        let title = self.shared.borrow().title().to_owned();
        let file = self.file.borrow();
        let state = file.as_ref().map(File::state);
        let is_sound = self.kind == GalleryKind::Audio;
        if let (Some(FileState::Ready(media)), true) = (&state, is_sound) {
            self.play(media);
        } else {
            self.put(Sound::None);
        }
        if let (Some(FileState::Ready(media)), false) = (&state, is_sound)
            && !self.is_kept.replace(true)
        {
            self.keep(media.clone());
        }
        let is_link = self.kind == GalleryKind::Links;
        let is_ready = matches!(state, Some(FileState::Ready(_)));
        self.button
            .set_visible(!is_link && (state.is_none() || (is_ready && !is_sound)));
        let label = match (is_sound, is_ready) {
            (true, _) => format!("Play {title}"),
            (false, true) => format!("Save {title}"),
            (false, false) => format!("Download {title}"),
        };
        set_label(&self.button, &label);

        let is_opening = matches!(&*self.sound.borrow(), Sound::Soon(_));
        let is_pending = state.is_some() && (!is_ready || is_opening);
        self.pending.set_visible(is_pending);
        self.below.set_visible(is_pending || (is_sound && is_ready));
        let (Some(file), Some(state)) = (&*file, state) else {
            return;
        };
        if !is_pending {
            return;
        }
        let is_held = state == FileState::Held;
        let is_coming = matches!(
            state,
            FileState::Loading | FileState::FromPhone | FileState::Ready(_)
        );
        self.spinner.set_visible(is_coming);
        let words = file.card(false);
        let says = if is_ready {
            "Preparing…"
        } else {
            &words.says
        };
        self.says.set_text(says);
        self.says.set_visible(!is_held);
        self.pending.set_tooltip_text(words.detail);
        let offer = file.offer();
        self.offer.set_visible(offer.is_some());
        if let Some(offer) = offer {
            self.offer_icon.set_shape(offer_icon(offer));
            let says = match offer {
                Offer::Download => format!("Download {title}"),
                other => other.label().to_owned(),
            };
            self.offer_says.set_text(&says);
            name(&self.offer, &says);
        }
    }

    // What can be heard

    fn put(&self, sound: Sound) {
        if let Sound::Here(steering) = &sound {
            self.below.append(steering.root());
        }
        if let Sound::Here(before) = self.sound.replace(sound) {
            self.below.remove(before.root());
        }
    }

    /// It was asked for, so it begins by itself.
    fn play(self: &Rc<Self>, media: &Media) {
        if !matches!(&*self.sound.borrow(), Sound::None) {
            return;
        }
        let (of, media, output) = (Rc::downgrade(self), media.clone(), self.here.context.sound);
        let work = async move {
            let is_ready = snowdrop_player::ready().await;
            let hears = of.clone();
            let changed = move || {
                if let Some(this) = hears.upgrade() {
                    this.hear();
                }
            };
            let player = is_ready.and_then(|()| Player::sound(media.bytes, output, changed));
            let Some(this) = of.upgrade() else { return };
            match player {
                Ok(player) => {
                    player.play();
                    let steering = Steering::new(player);
                    name(steering.root(), this.shared.borrow().title());
                    // Whoever pressed Play can go on to pause it.
                    let had_focus = holds_focus(&this.root);
                    this.put(Sound::Here(steering));
                    this.draw();
                    if had_focus {
                        this.below.child_focus(gtk::DirectionType::TabForward);
                    }
                }
                Err(error) => {
                    log::error!("{error}");
                    this.is_mute();
                }
            }
        };
        self.put(Sound::Soon(Opening(glib::spawn_future_local(work))));
    }

    fn hear(&self) {
        let failed = {
            let sound = self.sound.borrow();
            let Sound::Here(steering) = &*sound else {
                return;
            };
            steering.draw();
            steering.player().status().phase == Phase::Failed
        };
        if failed {
            self.is_mute();
        }
    }

    /// It is no sound that can be played here.
    fn is_mute(&self) {
        if let Some(file) = &*self.file.borrow() {
            file.is_unreadable();
        }
    }
}
