//! A picture or a video in the gallery. It is fetched when it comes near what is in view, and let
//! go of when it is far from it again.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_domain::attachments::{AttachmentKind, attachment_kind};
use snowdrop_pictures::Room;
use snowdrop_view::menu::shared_menu;
use snowdrop_view::{File, FileState, Offer, Shared, SharedWhat};

use super::super::still::Still;
use super::Here;
use crate::icon::{Icon, Shape};
use crate::menu::{self, Menu};
use crate::parts::{hover_button, name};
use crate::picture::SPARE;
use crate::roving::{Roving, make_item};
use crate::style::Mark;

/// More than a square is ever wide, in px.
const WIDE: u32 = 200;

pub struct Square(Rc<Inner>);

struct Inner {
    here: Here,
    root: gtk::Overlay,
    button: gtk::Button,
    still: Still,
    is_video: bool,
    status: gtk::Box,
    icon: Icon,
    says: gtk::Label,
    play: gtk::Box,
    shared: RefCell<Shared>,
    /// While it is near.
    file: RefCell<Option<File>>,
}

/// What a press on it does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Open,
    Download,
    Retry,
}

impl Square {
    pub fn new(here: &Here, roving: &Roving, shared: &Shared) -> Self {
        let is_video = match &shared.what {
            SharedWhat::File { file, .. } => attachment_kind(file) == AttachmentKind::Video,
            SharedWhat::Link(_) => false,
        };
        let still = Still::new(gtk::ContentFit::Cover, is_video);
        let icon = Icon::new(Shape::ImageOff, 18);
        let says = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let status = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["gallery-status"])
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        status.append(&icon);
        status.append(&says);
        let play = gtk::Box::builder()
            .css_classes(["gallery-play"])
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .build();
        let shape = Icon::new(Shape::Play, 16).filled();
        shape.set_hexpand(true);
        play.append(&shape);
        let layers = gtk::Overlay::builder().child(still.root()).build();
        layers.add_overlay(&status);
        layers.add_overlay(&play);
        let button = gtk::Button::builder()
            .css_classes(["gallery-open"])
            .child(&layers)
            .build();
        button.set_cursor_from_name(Some("pointer"));
        make_item(&button);
        let jump = hover_button(Shape::MessageSquare, "Go to message");
        jump.add_css_class("gallery-jump");
        jump.set_halign(gtk::Align::End);
        jump.set_valign(gtk::Align::Start);
        let root = gtk::Overlay::builder()
            .css_classes(["gallery-square"])
            .child(&button)
            .overflow(gtk::Overflow::Hidden)
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        root.add_overlay(&jump);
        let this = Rc::new(Inner {
            here: here.clone(),
            root,
            button,
            still,
            is_video,
            status,
            icon,
            says,
            play,
            shared: RefCell::new(shared.clone()),
            file: RefCell::default(),
        });
        this.listen(&jump, roving);
        Self(this)
    }

    pub fn root(&self) -> &gtk::Overlay {
        &self.0.root
    }

    pub fn draw(&self, now: &Shared) {
        self.0.shared.replace(now.clone());
        if let (Some(file), SharedWhat::File { all, .. }) = (&*self.0.file.borrow(), &now.what) {
            file.set_held(all.held);
        }
        self.0.draw();
    }

    pub fn set_near(&self, is_near: bool) {
        let this = &self.0;
        if this.file.borrow().is_some() == is_near {
            return;
        }
        let file = is_near.then(|| this.fetch()).flatten();
        this.file.replace(file);
        this.draw();
    }
}

impl Inner {
    fn listen(self: &Rc<Self>, jump: &gtk::Button, roving: &Roving) {
        let with = |act: fn(&Self)| {
            let of = Rc::downgrade(self);
            move |_: &gtk::Button| {
                if let Some(this) = of.upgrade() {
                    act(&this);
                }
            }
        };
        self.button.connect_clicked(with(Self::press));
        jump.connect_clicked(with(Self::go_to_message));
        let of = Rc::downgrade(self);
        menu::on_right_click(&self.button, &self.here.context, move |_| {
            let Some(this) = of.upgrade() else {
                return Menu::new("", Vec::new());
            };
            // The keyboard comes back to it.
            this.button.grab_focus();
            let of = Rc::downgrade(&this);
            Menu::new("Media options", shared_menu(this.label())).doing(move |at| {
                match (at, of.upgrade()) {
                    (0, Some(this)) => this.press(),
                    (_, Some(this)) => this.go_to_message(),
                    _ => {}
                }
            })
        });
        let focus = gtk::EventControllerFocus::new();
        let (roving, button) = (roving.downgrade(), self.button.downgrade());
        focus.connect_enter(move |_| {
            if let Some((roving, button)) = roving.upgrade().zip(button.upgrade()) {
                roving.set_tab_stop(Some(button.upcast_ref()));
            }
        });
        self.button.add_controller(focus);
    }

    fn fetch(self: &Rc<Self>) -> Option<File> {
        let shared = self.shared.borrow();
        let SharedWhat::File { all, file } = &shared.what else {
            return None;
        };
        let of = Rc::downgrade(self);
        let files = &self.here.context.files;
        Some(files.show(all, file, move || {
            if let Some(this) = of.upgrade() {
                this.draw();
            }
        }))
    }

    fn does(&self) -> Press {
        match self.file.borrow().as_ref().and_then(File::offer) {
            Some(Offer::Download) => Press::Download,
            Some(Offer::Retry) => Press::Retry,
            // The phone is only asked from the viewer.
            Some(Offer::FromPhone) | None => Press::Open,
        }
    }

    /// "Open photo"
    fn label(&self) -> String {
        let does = match self.does() {
            Press::Open => "Open",
            Press::Download => "Download",
            Press::Retry => "Retry",
        };
        format!("{does} {}", self.shared.borrow().title())
    }

    fn press(&self) {
        if self.does() == Press::Open {
            let key = self.shared.borrow().key.clone();
            (self.here.opens)(&key);
        } else if let Some(file) = &*self.file.borrow() {
            file.accept();
        }
    }

    fn go_to_message(&self) {
        let message = self.shared.borrow().message.clone();
        self.here.go_to(&message);
    }

    fn draw(self: &Rc<Self>) {
        {
            let shared = self.shared.borrow();
            let (label, author, when) = (self.label(), &shared.author, &shared.when);
            name(&self.button, &format!("{label}, from {author}, {when}"));
        }
        let state = self.file.borrow().as_ref().map(File::state);
        let (look, icon, says) = match &state {
            None => ("far", self.is_video.then_some(Shape::Video), ""),
            Some(FileState::Ready(_)) => ("ready", None, ""),
            Some(FileState::Loading) => ("loading", None, ""),
            Some(FileState::FromPhone) => ("loading", Some(Shape::Loader), "From your phone…"),
            Some(FileState::Held) => ("held", Some(Shape::Download), "Download"),
            Some(FileState::Unavailable) => ("error", Some(Shape::ImageOff), "Not available"),
            Some(FileState::Failed(why)) => {
                let offer = self.file.borrow().as_ref().and_then(File::offer);
                let (icon, says) = match offer {
                    Some(Offer::FromPhone) => (Shape::Smartphone, "Not on this device"),
                    Some(_) => (Shape::RotateCw, "Retry"),
                    None => (Shape::ImageOff, why.label()),
                };
                ("error", Some(icon), says)
            }
        };
        self.root.mark_as("state", look);
        self.status.set_visible(icon.is_some());
        if let Some(icon) = icon {
            self.icon.set_shape(icon);
            self.icon.mark("spinning", icon == Shape::Loader);
        }
        self.says.set_text(says);
        self.says.set_visible(!says.is_empty());
        let detail = self
            .file
            .borrow()
            .as_ref()
            .and_then(|f| f.tile(false).detail);
        self.status.set_tooltip_text(detail);
        let Some(FileState::Ready(media)) = state else {
            self.play.set_visible(false);
            self.still.clear();
            return;
        };
        self.play.set_visible(self.is_video);
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        let room = Room::Over(WIDE * screen, WIDE * screen);
        let of = Rc::downgrade(self);
        self.still.show(media, room, move |is_seen| {
            if let (false, Some(this)) = (is_seen, of.upgrade())
                && let Some(file) = &*this.file.borrow()
            {
                file.is_unreadable();
            }
        });
    }
}
