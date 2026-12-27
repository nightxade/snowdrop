//! The files that go with the message, above its text.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::backend::Media;
use snowdrop_domain::ConversationId;
use snowdrop_domain::attachments::format_bytes;
use snowdrop_pictures::Room;
use snowdrop_view::compose::{StagedFile, StagedId, Staging};

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::parts::{icon_button, line, name};
use crate::picture::{Picture, SPARE};
use crate::plan::{Plan, Planned};
use crate::style::Mark;

/// The place of a picture, in px of the design.
const PLACE: (u32, u32) = (120, 96);

pub struct Tray {
    pub root: gtk::ScrolledWindow,
    _watching: Subscription,
}

struct Tile {
    root: gtk::Overlay,
    _drawing: Option<Rc<Drawing>>,
}

struct Drawing {
    place: gtk::Box,
    plan: Planned,
    picture: Picture,
    loading: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Drop for Drawing {
    fn drop(&mut self) {
        if let Some(loading) = self.loading.take() {
            loading.abort();
        }
    }
}

impl Tray {
    /// `remove` runs when the user takes one out.
    pub fn new(
        context: &Context,
        staging: &Staging,
        chat: &ConversationId,
        remove: impl Fn(StagedId) + 'static,
    ) -> Self {
        let list = gtk::Box::builder()
            .css_classes(["tray"])
            .accessible_role(gtk::AccessibleRole::List)
            .build();
        name(&list, "Attachments to send");
        let root = gtk::ScrolledWindow::builder()
            .child(&list)
            .css_classes(["tray-scroller"])
            .vscrollbar_policy(gtk::PolicyType::Never)
            .build();
        root.hook("attachment-tray");
        let tiles = RefCell::new(Keyed::new(list));
        let (context, held, of) = (context.clone(), staging.clone(), chat.clone());
        let (shown, remove) = (root.clone(), Rc::new(remove) as Rc<dyn Fn(StagedId)>);
        let watching = staging.watch(chat, move |files| {
            // A voice note has a place of its own.
            let files = files.iter().filter(|file| file.wave.is_none());
            let mut files = files.map(|file| (file.id, file)).peekable();
            shown.set_visible(files.peek().is_some());
            tiles
                .borrow_mut()
                .show(files, |file| Tile::new(&context, &held, &of, file, &remove));
        });
        Self {
            root,
            _watching: watching,
        }
    }
}

impl Drawn<StagedFile> for Tile {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    /// Nothing about a file changes.
    fn draw(&self, _: &StagedFile) {}
}

impl Tile {
    fn new(
        context: &Context,
        staging: &Staging,
        chat: &ConversationId,
        file: &StagedFile,
        remove: &Rc<dyn Fn(StagedId)>,
    ) -> Self {
        // As large as the look says, whatever is in it.
        let (place, plan) = Planned::parent("tray-place");
        place.set_overflow(gtk::Overflow::Hidden);
        let title = line("tray-name");
        title.set_text(&file.file.name);
        title.set_tooltip_text(Some(&file.file.name));
        let size = line("tray-size");
        size.set_text(&format_bytes(file.bytes));
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["tray-tile"])
            .build();
        column.append(&place);
        column.append(&title);
        column.append(&size);
        let button = icon_button(Shape::X, &format!("Remove {}", file.file.name), "small");
        button.add_css_class("tray-remove");
        button.set_halign(gtk::Align::End);
        button.set_valign(gtk::Align::Start);
        let (id, remove) = (file.id, Rc::clone(remove));
        button.connect_clicked(move |_| remove(id));
        let root = gtk::Overlay::builder()
            .child(&column)
            .accessible_role(gtk::AccessibleRole::ListItem)
            .hexpand(false)
            .build();
        root.add_overlay(&button);
        let drawing = if file.is_picture() {
            Some(Drawing::begin(context, staging, chat, file, (place, plan)))
        } else {
            show_icon(&place, &plan);
            None
        };
        Self {
            root,
            _drawing: drawing,
        }
    }
}

fn show_icon(place: &gtk::Box, plan: &Planned) {
    plan.set_plan(Plan::Own, 1.0);
    place.append(&Icon::new(Shape::FileText, 32).with_lines(1.5));
}

impl Drawing {
    fn begin(
        context: &Context,
        staging: &Staging,
        chat: &ConversationId,
        file: &StagedFile,
        (place, plan): (gtk::Box, Planned),
    ) -> Rc<Self> {
        let picture = Picture::new(gtk::ContentFit::Cover);
        place.append(&picture.root);
        let drawing = Rc::new(Self {
            place,
            plan,
            picture,
            loading: RefCell::default(),
        });
        let screen = u32::try_from(drawing.place.scale_factor()).unwrap_or(1) * SPARE;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a size on a screen"
        )]
        let px = |side: u32| (f64::from(side * screen) * context.scale()).ceil() as u32;
        let room = Room::Over(px(PLACE.0), px(PLACE.1));
        let (this, staging, chat) = (Rc::downgrade(&drawing), staging.clone(), chat.clone());
        let (id, file) = (file.id, file.file.clone());
        let load = async move {
            let bytes = file.data.load().await;
            let Some(drawing) = this.upgrade() else {
                return;
            };
            let Ok(bytes) = bytes else {
                drawing.has_none();
                return;
            };
            let media = Media {
                content_type: file.content_type,
                bytes,
            };
            let this = Weak::clone(&this);
            drawing.picture.show(media, room, move |size| match size {
                Some(size) => staging.measured(&chat, id, size),
                None => {
                    if let Some(drawing) = this.upgrade() {
                        drawing.has_none();
                    }
                }
            });
        };
        drawing
            .loading
            .replace(Some(glib::spawn_future_local(load)));
        drawing
    }

    /// It can't be drawn: it is shown as any other file.
    fn has_none(&self) {
        self.place.remove(&self.picture.root);
        show_icon(&self.place, &self.plan);
    }
}
