//! Any other file: its name, how large it is, and a button to keep it.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_domain::message::Attachment;
use snowdrop_view::{Attached, File, FileState, Offer};

use super::plan::{Plan, Planned};
use super::{Settled, offer_icon};
use crate::context::Context;
use crate::downloads;
use crate::icon::{Icon, Shape};
use crate::keyed::Drawn;
use crate::parts::set_label;

#[derive(Clone)]
pub struct Entry {
    pub all: Rc<Attached>,
    pub file: Attachment,
}

pub struct Card(Rc<Inner>);

struct Inner {
    context: Context,
    root: gtk::Box,
    plan: Planned,
    title: gtk::Label,
    meta: gtk::Label,
    button: gtk::Button,
    icon: Icon,
    entry: RefCell<Entry>,
    file: RefCell<Option<File>>,
    settled: Settled,
}

impl Card {
    pub fn new(context: &Context, entry: &Entry, settled: Settled) -> Self {
        let title = gtk::Label::builder()
            .css_classes(["file-name"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let meta = gtk::Label::builder()
            .css_classes(["file-meta"])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["file-text"])
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(&title);
        text.append(&meta);
        let icon = Icon::new(Shape::Download, 18);
        let button = gtk::Button::builder()
            .css_classes(["file-button"])
            .child(&icon)
            .valign(gtk::Align::Center)
            .focusable(false)
            .build();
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
            title,
            meta,
            button,
            icon,
            entry: RefCell::new(entry.clone()),
            file: RefCell::default(),
            settled,
        });
        let changed = Rc::downgrade(&this);
        let file = context.files.show(&entry.all, &entry.file, move || {
            if let Some(this) = changed.upgrade() {
                this.settled.around(&this.root, || this.draw());
            }
        });
        this.file.replace(Some(file));
        let pressed = Rc::downgrade(&this);
        this.button.connect_clicked(move |_| {
            if let Some(this) = pressed.upgrade() {
                this.press();
            }
        });
        Self(this)
    }

    pub fn is_sent_as(&self, file: &Attachment) {
        if let Some(shown) = &*self.0.file.borrow() {
            shown.is_sent_as(file);
        }
    }
}

impl Inner {
    fn draw(&self) {
        let file = self.file.borrow();
        let Some(file) = &*file else { return };
        self.plan.set_plan(Plan::Card, self.context.scale());
        let title = file.title();
        self.title.set_text(&title);
        self.title.set_tooltip_text(Some(&title));
        let says = file.card(self.entry.borrow().all.pending);
        self.meta.set_text(&says.says);
        self.meta.set_visible(!says.says.is_empty());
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

    fn press(&self) {
        let file = self.file.borrow();
        let Some(file) = &*file else { return };
        let Some(media) = file.media() else {
            file.accept();
            return;
        };
        let name = self.entry.borrow().file.file_name.clone();
        let (app, folder) = (
            Rc::clone(&self.context.app),
            self.context.downloads.to_path_buf(),
        );
        glib::spawn_future_local(async move {
            let save = move || downloads::save(&folder, name.as_deref(), &media.bytes);
            let failed = match gio::spawn_blocking(save).await {
                Ok(Ok(_)) => return,
                Ok(Err(error)) => error.kind().to_string(),
                Err(_) => "it stopped".to_owned(),
            };
            log::warn!("a file was not saved: {failed}");
            app.tell(ToastKind::Error, "Couldn’t save the file".to_owned());
        });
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
