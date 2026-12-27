//! What is being forwarded: who wrote it, its text, and each file with how far its download is.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_domain::MessageId;
use snowdrop_view::forward::{Fetched, FileKey, FileKind, Forwarded, ForwardedFile};

use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::parts::{icon_button, line, name, set_label};
use crate::style::Mark;

type OnFile = Rc<dyn Fn(&FileKey)>;
type OnMessage = Rc<dyn Fn(&MessageId)>;

pub struct Messages {
    pub root: gtk::Box,
    leave_out: OnFile,
    retry: OnFile,
    leave_card_out: OnMessage,
    shown: RefCell<Keyed<MessageId, MessageView>>,
}

/// One of them, and how it is shown.
struct Shown<'a> {
    message: &'a Forwarded,
    /// Its text too, which the editor shows by itself.
    with_text: bool,
    busy: bool,
}

struct ShownFile<'a> {
    file: &'a ForwardedFile,
    editable: bool,
    busy: bool,
}

struct MessageView {
    root: gtk::Box,
    from: gtk::Label,
    sticker: gtk::Box,
    sticker_says: gtk::Label,
    text: gtk::Label,
    files: gtk::Box,
    shown: RefCell<Keyed<FileKey, FileView>>,
    card: gtk::Box,
    card_title: gtk::Label,
    card_remove: gtk::Button,
    leave_out: OnFile,
    retry: OnFile,
}

struct FileView {
    root: gtk::Box,
    icon: Icon,
    name: gtk::Label,
    spinner: Icon,
    says: gtk::Label,
    says_line: gtk::Box,
    retry: gtk::Button,
    remove: gtk::Button,
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

impl Messages {
    pub fn new(leave_out: OnFile, retry: OnFile, leave_card_out: OnMessage) -> Self {
        let root = column("forwarded");
        root.hook("forward-preview");
        root.set_accessible_role(gtk::AccessibleRole::Region);
        Self {
            shown: RefCell::new(Keyed::new(root.clone())),
            root,
            leave_out,
            retry,
            leave_card_out,
        }
    }

    pub fn draw(&self, messages: &[Forwarded], with_text: bool, busy: bool) {
        let label = match messages {
            [_] => "Message to forward",
            _ => "Messages to forward",
        };
        name(&self.root, label);
        let shown: Vec<_> = messages
            .iter()
            .map(|message| Shown {
                message,
                with_text,
                busy,
            })
            .collect();
        let models = shown.iter().map(|shown| (shown.message.id.clone(), shown));
        self.shown
            .borrow_mut()
            .show(models, |shown| MessageView::new(self, &shown.message.id));
    }
}

impl MessageView {
    fn new(all: &Messages, id: &MessageId) -> Self {
        let root = column("forwarded-message");
        let from = line("forwarded-from");
        let sticker_says = gtk::Label::new(None);
        let sticker = crate::parts::row(&[
            Icon::new(Shape::Sticker, 16).upcast_ref(),
            sticker_says.upcast_ref(),
        ]);
        let text = gtk::Label::builder()
            .css_classes(["forwarded-text"])
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .natural_wrap_mode(gtk::NaturalWrapMode::None)
            .max_width_chars(1)
            .hexpand(true)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let files = column("forwarded-files");
        files.set_accessible_role(gtk::AccessibleRole::List);
        name(&files, "Attachments");
        let card_title = line("forwarded-link");
        let card_remove = icon_button(Shape::X, "Remove link preview", "small");
        let card = crate::parts::row(&[card_title.upcast_ref(), card_remove.upcast_ref()]);
        let (leave_card_out, id) = (Rc::clone(&all.leave_card_out), id.clone());
        card_remove.connect_clicked(move |_| leave_card_out(&id));
        let parts: [&gtk::Widget; 5] = [
            from.upcast_ref(),
            sticker.upcast_ref(),
            text.upcast_ref(),
            files.upcast_ref(),
            card.upcast_ref(),
        ];
        for part in parts {
            root.append(part);
        }
        Self {
            root,
            from,
            sticker,
            sticker_says,
            text,
            shown: RefCell::new(Keyed::new(files.clone())),
            files,
            card,
            card_title,
            card_remove,
            leave_out: Rc::clone(&all.leave_out),
            retry: Rc::clone(&all.retry),
        }
    }
}

impl Drawn<Shown<'_>> for MessageView {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, shown: &Shown<'_>) {
        let message = shown.message;
        self.from.set_text(&message.from);
        self.sticker.set_visible(message.sticker.is_some());
        self.sticker_says
            .set_text(message.sticker.as_deref().unwrap_or_default());
        self.text
            .set_visible(shown.with_text && !message.plain.is_empty());
        self.text.set_text(&message.plain);
        self.files.set_visible(!message.files.is_empty());
        let files: Vec<_> = message
            .files
            .iter()
            .map(|file| ShownFile {
                file,
                editable: message.editable,
                busy: shown.busy,
            })
            .collect();
        let models = files.iter().map(|shown| (shown.file.key.clone(), shown));
        self.shown.borrow_mut().show(models, |shown| {
            FileView::new(&shown.file.key, &self.leave_out, &self.retry)
        });
        self.card.set_visible(message.card.is_some());
        self.card_title
            .set_text(message.card.as_deref().unwrap_or_default());
        self.card_remove.set_visible(message.editable);
        self.card_remove.set_sensitive(!shown.busy);
    }
}

impl FileView {
    fn new(key: &FileKey, leave_out: &OnFile, retry: &OnFile) -> Self {
        let icon = Icon::new(Shape::FileText, 16);
        let picture = gtk::Box::builder()
            .css_classes(["forwarded-icon"])
            .hexpand(false)
            .valign(gtk::Align::Center)
            .build();
        icon.set_hexpand(true);
        picture.append(&icon);
        let file_name = line("forwarded-name");
        let spinner = Icon::new(Shape::Loader, 12);
        spinner.mark("spinning", true);
        let says = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(1)
            .hexpand(true)
            .build();
        let says_line = crate::parts::row(&[spinner.upcast_ref(), says.upcast_ref()]);
        says_line.add_css_class("forwarded-says");
        let words = column("forwarded-words");
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        words.append(&file_name);
        words.append(&says_line);
        let again = button("Try again", Variant::Ghost);
        again.add_css_class("small");
        again.set_valign(gtk::Align::Center);
        let remove = icon_button(Shape::X, "", "small");
        let root = gtk::Box::builder()
            .css_classes(["forwarded-file"])
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        let parts: [&gtk::Widget; 4] = [
            picture.upcast_ref(),
            words.upcast_ref(),
            again.upcast_ref(),
            remove.upcast_ref(),
        ];
        for part in parts {
            root.append(part);
        }
        let (retry, of) = (Rc::clone(retry), key.clone());
        again.connect_clicked(move |_| retry(&of));
        let (leave_out, of) = (Rc::clone(leave_out), key.clone());
        remove.connect_clicked(move |_| leave_out(&of));
        Self {
            root,
            icon,
            name: file_name,
            spinner,
            says,
            says_line,
            retry: again,
            remove,
        }
    }
}

impl Drawn<ShownFile<'_>> for FileView {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, shown: &ShownFile<'_>) {
        let file = shown.file;
        self.icon.set_shape(match file.kind {
            FileKind::Voice => Shape::Mic,
            FileKind::Picture => Shape::Image,
            FileKind::Video => Shape::Film,
            FileKind::Other => Shape::FileText,
        });
        self.name.set_text(&file.name);
        self.spinner.set_visible(file.state == Fetched::Coming);
        let failed = file.state == Fetched::Failed;
        self.says.set_text(&file.says);
        self.says_line.set_visible(!file.says.is_empty());
        self.says_line.mark("error", failed);
        self.retry.set_visible(file.can_retry);
        self.retry.set_sensitive(!shown.busy);
        name(&self.retry, &format!("Try {} again", file.name));
        let does = if failed { "Leave out" } else { "Remove" };
        set_label(&self.remove, &format!("{does} {}", file.name));
        self.remove.set_visible(shown.editable);
        self.remove.set_sensitive(!shown.busy);
    }
}
