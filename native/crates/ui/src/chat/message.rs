//! One message.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_app::actions::Action;
use snowdrop_core::stores::ui::Modal;
use snowdrop_domain::ContactId;
use snowdrop_domain::message::MessageStatus;
use snowdrop_view::{
    Beside, BesideKind, Face, MessageRow, Problems, Quoted, Said, Snippet, Unsent,
};

use super::Here;
use super::at_hand::AtHand;
use super::editor::Editor;
use super::files::FileList;
use super::lines::gutter;
use super::poll::PollCard;
use super::preview::PreviewCard;
use super::reactions::Reactions;
use super::sticker::StickerCard;
use super::text::{After, Text, edited_tag, pending_mark};
use crate::avatar::Avatar;
use crate::icon::{Icon, Shape};
use crate::parts::{color_class, flowing, name};
use crate::popover::At;
use crate::profile;
use crate::style::Mark;
use crate::wrap::wrapping;

pub struct Message {
    pub root: gtk::Box,
    pub text: Text,
    here: Here,
    /// It has the focus when the message has it, and the bar is over it.
    row: gtk::Overlay,
    pub at_hand: AtHand,
    parts: gtk::Box,
    quote_shown: RefCell<Option<gtk::Box>>,
    gutter: gtk::Box,
    /// In the boxed layout: who wrote it, and how far it came.
    who: gtk::Box,
    came: gtk::Label,
    /// The part of it that is made again when anything changes.
    body: gtk::Box,
    /// The editor is in it while the message is edited: it stays while the rest is made again.
    writing: gtk::Box,
    editor: RefCell<Option<Editor>>,
    preview: PreviewCard,
    files: FileList,
    sticker: StickerCard,
    poll: PollCard,
    reactions: Reactions,
    /// The face and the name of who wrote it, which open their card. They stay as long as those do.
    author: RefCell<Option<Author>>,
    shown: RefCell<Option<MessageRow>>,
}

struct Author {
    called: String,
    looks: Option<Face>,
    face: Option<gtk::Button>,
    name: gtk::Button,
}

impl Message {
    pub fn new(here: &Here) -> Self {
        let gutter = gutter("gutter");
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        content.hook("message-content");
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let reactions = Reactions::new(here);
        content.append(&body);
        let writing = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&writing);
        let parts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["message-parts"])
            .build();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let who = author_column();
        who.set_visible(false);
        let came = gtk::Label::builder()
            .css_classes(["status-glyph"])
            .accessible_role(gtk::AccessibleRole::Img)
            .xalign(1.0)
            .valign(gtk::Align::Start)
            .visible(false)
            .build();
        line.append(&gutter);
        line.append(&who);
        line.append(&content);
        line.append(&came);
        parts.append(&line);
        let row = gtk::Overlay::builder()
            .child(&parts)
            .accessible_role(gtk::AccessibleRole::Article)
            .css_classes(["message-row"])
            .build();
        row.hook("message");
        let at_hand = AtHand::new(here, &row);
        let files = FileList::new(here, at_hand.settled());
        let poll = PollCard::new(here, at_hand.settled());
        let preview = PreviewCard::new(here, at_hand.settled());
        let sticker = StickerCard::new(here, at_hand.settled());
        content.append(&preview.root);
        content.append(&files.root);
        content.append(&sticker.root);
        content.append(&poll.root);
        content.append(&reactions.root);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["message-item"])
            .build();
        root.append(&row);
        Self {
            root,
            text: Text::new(here, at_hand.settled()),
            here: here.clone(),
            at_hand,
            row,
            parts,
            quote_shown: RefCell::default(),
            gutter,
            who,
            came,
            body,
            writing,
            editor: RefCell::default(),
            preview,
            files,
            sticker,
            poll,
            reactions,
            author: RefCell::default(),
            shown: RefCell::default(),
        }
    }

    pub fn draw(&self, now: MessageRow) {
        if self.shown.borrow().as_ref() == Some(&now) {
            self.at_hand.refresh();
            return;
        }
        name(&self.row, &now.label());
        self.root.mark("group-start", now.opens);
        self.row.mark("mention", now.mentions_me);
        self.row.mark("pending", now.pending);
        self.row.mark("failed", now.failed);
        self.row.mark("continuation", !now.opens && !now.is_line);
        self.row.mark("oneline", now.is_line);

        let focus = self.focus_in_made();
        for part in [&self.gutter, &self.who, &self.body] {
            empty(part);
        }
        self.draw_quote(&now);
        self.who.set_visible(now.is_line);
        self.came.set_visible(now.is_line && now.status.is_some());
        if now.is_line {
            self.draw_line(&now);
        } else if now.opens {
            let (face, name) = self.author_of(&now);
            if let Some(face) = &face {
                self.gutter.append(face);
            }
            self.body.append(&header(&now, &name));
        } else {
            let time = time(&now.clock, &now.sent, "gutter");
            time.set_halign(gtk::Align::End);
            time.set_valign(gtk::Align::Start);
            time.set_hexpand(true);
            self.gutter.append(&time);
            if let Some(mark) = status(&now) {
                mark.set_valign(gtk::Align::Start);
                self.gutter.append(&mark);
            }
        }
        self.said(&now);
        self.edit(&now);
        if let Some(notes) = self.notes(&now) {
            self.body.append(&notes);
        }
        self.preview.draw(&now);
        self.files.draw(&now);
        self.sticker.draw(&now);
        self.poll.draw(&now);
        self.reactions
            .draw(&now.id, &now.reactions, || self.at_hand.leave());
        self.at_hand.is_about(&now.id);
        // What had the focus may be there again, or else the message has it.
        if let Some(focus) = focus {
            focus.set_can_focus(true);
            focus.set_focusable(true);
            if !focus.is_ancestor(&self.row) || !focus.grab_focus() {
                self.at_hand.leave();
            }
        }
        self.shown.replace(Some(now));
    }

    /// The same one stays, and the line itself always: the focus may be on something in it, or the
    /// pointer is just pressing it.
    fn draw_quote(&self, now: &MessageRow) {
        let is_same = self
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|before| before.quote == now.quote && before.is_line == now.is_line);
        if is_same {
            return;
        }
        if let Some(quote) = self.quote_shown.take() {
            self.parts.remove(&quote);
        }
        if let Some(quote) = &now.quote {
            let quote = self.quote(quote, now.is_line);
            self.parts.prepend(&quote);
            self.quote_shown.replace(Some(quote));
        }
    }

    /// When it was, who wrote it and how far it came, each in its column.
    fn draw_line(&self, now: &MessageRow) {
        let time = time(&now.clock, &now.sent, "compact");
        time.set_halign(gtk::Align::Start);
        time.set_valign(gtk::Align::Start);
        time.set_hexpand(true);
        self.gutter.append(&time);
        let (_, name) = self.author_of(now);
        self.who.append(&name);
        for badge in &now.badges {
            let badge = beside(badge);
            badge.set_halign(gtk::Align::Start);
            self.who.append(&badge);
        }
        if let Some(status) = now.status {
            let (glyph, state, label) = match status {
                MessageStatus::Pending => ("○", "pending", "Sending"),
                MessageStatus::Sent => ("✓", "sent", "Sent"),
                MessageStatus::Delivered => ("✓✓", "delivered", "Delivered"),
                MessageStatus::Read => ("✓✓", "read", "Read"),
                MessageStatus::Failed => return self.came.set_visible(false),
            };
            self.came.set_text(glyph);
            self.came.set_tooltip_text(Some(label));
            crate::parts::name(&self.came, label);
            self.came.hook("message-status");
            self.came.mark_as("status", state);
        }
    }

    pub fn set_current(&self, current: bool) {
        self.row.mark("current", current);
        if current || !self.row.is_focus() {
            self.row.set_focusable(current);
        }
    }

    /// Unless the user is writing in it.
    pub fn grab_focus(&self) {
        let is_edited = self.editor.borrow().is_some();
        if !is_edited || !self.at_hand.has_focus_inside() {
            self.row.grab_focus();
        }
    }

    fn said(&self, now: &MessageRow) {
        match &now.said {
            Said::Text(written) => {
                let after = After {
                    edited: now.edited.clone(),
                    pending: now.pending,
                };
                self.text.show(written, after);
                self.body.append(&self.text.root);
            }
            Said::Deleted(says) => {
                let deleted = flowing()
                    .css_classes(["deleted"])
                    .label(says)
                    .xalign(0.0)
                    .build();
                self.body.append(&deleted);
            }
            Said::Editing(_) => {}
            Said::Nothing => {
                if now.pending {
                    let mark = pending_mark();
                    mark.set_halign(gtk::Align::Start);
                    self.body.append(&mark);
                }
            }
        }
    }

    /// Opens its editor, or closes it.
    fn edit(&self, now: &MessageRow) {
        let Said::Editing(session) = now.said else {
            if self.editor.borrow().is_some() {
                // It may still have the focus, if there was nothing left to edit.
                if self.at_hand.has_focus_inside() {
                    self.at_hand.leave();
                }
                let editor = self.editor.take();
                if let Some(editor) = editor {
                    self.writing.remove(&editor.root);
                }
            }
            return;
        };
        let is_there = self
            .editor
            .borrow()
            .as_ref()
            .is_some_and(|e| e.id == now.id);
        if !is_there {
            let app = &self.here.context.app;
            let Some(message) = app.message(&self.here.chat, &now.id) else {
                return;
            };
            let editor = Editor::new(&self.here, &message);
            self.writing.append(&editor.root);
            if let Some(before) = self.editor.replace(Some(editor)) {
                self.writing.remove(&before.root);
            }
        }
        if let Some(editor) = &*self.editor.borrow() {
            editor.begin(session);
        }
    }

    // The message it answers

    fn quote(&self, quote: &Quoted, is_line: bool) -> gtk::Box {
        let who = gtk::Label::builder()
            .css_classes(["quote-name", &color_class(&quote.color)])
            .label(if is_line {
                format!("{}:", quote.name)
            } else {
                quote.name.clone()
            })
            .build();
        let words = gtk::Label::builder()
            .css_classes(["quote-text"])
            .label(quote.snippet.words())
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        words.mark("italic", !matches!(quote.snippet, Snippet::Text(_)));
        let line = gtk::Box::builder().css_classes(["line"]).build();
        if is_line {
            let corner = gtk::Label::builder()
                .css_classes(["quote-corner"])
                .label("└")
                .build();
            line.append(&corner);
        }
        if let Some(face) = &quote.face {
            let avatar = Avatar::new(&self.here.context.portraits, 16);
            avatar.draw(face);
            line.append(&avatar.root);
        }
        line.append(&who);
        match &quote.snippet {
            Snippet::Sticker(Some(emoji)) => line.append(&gtk::Label::new(Some(emoji))),
            Snippet::Sticker(None) => line.append(&Icon::new(Shape::Sticker, 14)),
            Snippet::File(_) => line.append(&Icon::new(Shape::Image, 14)),
            Snippet::Text(_) | Snippet::Deleted(_) | Snippet::Other => {}
        }
        line.append(&words);
        let button = gtk::Button::builder()
            .css_classes(["quote-button"])
            .child(&line)
            .focusable(false)
            .build();
        name(&button, &quote.label());
        let (rows, target) = (Rc::clone(&self.here.rows), quote.target.clone());
        button.connect_clicked(move |_| rows.reveal(&target));

        let before = gutter("gutter");
        // It leads from the picture beside the answer: without one it would point at nothing.
        if quote.face.is_some() {
            let connector = gtk::Box::builder()
                .css_classes(["quote-connector"])
                .halign(gtk::Align::End)
                .valign(gtk::Align::End)
                .hexpand(true)
                .build();
            before.append(&connector);
        }
        let root = gtk::Box::builder().css_classes(["quote"]).build();
        root.hook("message-quote");
        root.append(&before);
        if is_line {
            // It is over the text, not over who wrote it.
            root.append(&author_column());
        }
        root.append(&button);
        root
    }

    /// What has the focus in the part that is made again.
    fn focus_in_made(&self) -> Option<gtk::Widget> {
        let window = self.row.root().and_downcast::<gtk::Window>()?;
        let focus = gtk::prelude::GtkWindowExt::focus(&window)?;
        let made = [&self.gutter, &self.who, &self.body];
        let is_there = made.iter().any(|part| focus.is_ancestor(*part));
        is_there.then_some(focus)
    }

    fn author_of(&self, now: &MessageRow) -> (Option<gtk::Button>, gtk::Button) {
        let author = self.author_as_before(now);
        if let Some(says) = author.1.child().and_downcast::<gtk::Label>() {
            // In a column it is as wide as that and no wider.
            says.set_max_width_chars(if now.is_line { 1 } else { -1 });
            says.set_hexpand(now.is_line);
        }
        author
    }

    fn author_as_before(&self, now: &MessageRow) -> (Option<gtk::Button>, gtk::Button) {
        let mut author = self.author.borrow_mut();
        let is_same = |author: &&mut Author| author.called == now.name && author.looks == now.face;
        if let Some(author) = author.as_mut().filter(is_same) {
            // It is in the header from before.
            if let Some(before) = author.name.parent().and_downcast::<gtk::Box>() {
                before.remove(&author.name);
            }
            return (author.face.clone(), author.name.clone());
        }
        let face = now.face.as_ref().map(|looks| {
            let avatar = Avatar::new(&self.here.context.portraits, 32);
            avatar.draw(looks);
            let face = gtk::Button::builder()
                .css_classes(["avatar-button"])
                .child(&avatar.root)
                .focusable(false)
                .valign(gtk::Align::Start)
                .halign(gtk::Align::End)
                .hexpand(true)
                .build();
            name(&face, &format!("{}'s profile", now.name));
            face
        });
        let says = gtk::Label::builder()
            .css_classes(["message-name-text"])
            .label(&now.name)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let called = gtk::Button::builder()
            .css_classes(["message-name", &color_class(&now.color)])
            .child(&says)
            .tooltip_text(&now.name)
            .focusable(false)
            .valign(gtk::Align::Baseline)
            .build();
        name(&called, &now.name);
        called.hook("message-author");
        for button in face.iter().chain([&called]) {
            let (here, who) = (self.here.clone(), now.author.clone());
            button.connect_clicked(move |button| {
                show_author(&here, &who, button, At::Beside);
            });
        }
        author.replace(Author {
            called: now.name.clone(),
            looks: now.face.clone(),
            face: face.clone(),
            name: called.clone(),
        });
        (face, called)
    }

    // What went wrong

    fn notes(&self, now: &MessageRow) -> Option<gtk::Box> {
        let edited = now.edited.as_ref().filter(|_| now.said == Said::Nothing);
        let Problems {
            unsent,
            undelivered,
        } = &now.problems;
        if edited.is_none() && unsent.is_none() && undelivered.is_none() {
            return None;
        }
        let notes = wrapping("notes");
        if let Some(when) = edited {
            notes.append(&edited_tag(when));
        }
        if let Some(unsent) = unsent {
            self.unsent(&notes, unsent);
        }
        if let Some((says, who)) = undelivered {
            let note = noted("partial", says);
            note.set_tooltip_text(Some(who));
            notes.append(&note);
        }
        Some(notes)
    }

    fn unsent(&self, notes: &gtk::Box, unsent: &Unsent) {
        let failed = noted("failed", unsent.copy.status);
        failed.set_tooltip_text(unsent.copy.warning);
        notes.append(&failed);
        let action = |label: &str, act: Action| {
            let button = gtk::Button::builder()
                .css_classes(["note-action"])
                .label(label)
                .focusable(false)
                .build();
            let app = Rc::clone(&self.here.context.app);
            button.connect_clicked(move |_| app.act(act.clone()));
            let dot = gtk::Label::builder()
                .css_classes(["note-dot"])
                .label("·")
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            notes.append(&dot);
            notes.append(&button);
        };
        let chat = self.here.chat.clone();
        let Some(nonce) = unsent.nonce.clone() else {
            return;
        };
        if let Some(contacts) = &unsent.review {
            let review = Modal::SafetyNumberChange {
                chat: chat.clone(),
                nonce: nonce.clone(),
                contacts: contacts.clone(),
            };
            action("Review safety number", Action::Open(review));
        }
        if unsent.can_retry {
            action(unsent.copy.button, Action::Retry(nonce.clone()));
        }
        action("Delete", Action::Discard(chat, nonce));
    }
}

/// Shows the card of someone in the chat, if they are known.
pub fn show_author(here: &Here, who: &ContactId, from: &gtk::Button, at: At) {
    let context = &here.context;
    if context.app.stores.contacts.get().get(who).is_some() {
        profile::open(context, who, Some(&here.chat), from.upcast_ref(), at, || {});
    }
}

fn empty(parent: &gtk::Box) {
    while let Some(child) = parent.first_child() {
        parent.remove(&child);
    }
}

/// Who wrote it, and when.
fn header(now: &MessageRow, who: &gtk::Button) -> gtk::Box {
    let header = gtk::Box::builder().css_classes(["message-header"]).build();
    header.append(who);
    for badge in &now.badges {
        header.append(&beside(badge));
    }
    if !now.hides_time {
        let when = time(&now.time, &now.sent, "header");
        when.set_valign(gtk::Align::Baseline);
        header.append(&when);
    }
    if let Some(mark) = status(now) {
        header.append(&mark);
    }
    if let Some(when) = &now.disappears {
        header.append(&mark(Shape::Timer, "Disappearing message", when));
    }
    if now.pinned {
        let pin = mark(Shape::Pin, "Pinned", "Pinned");
        pin.mark("pinned", true);
        header.append(&pin);
    }
    header
}

/// What a plugin puts beside the name. It is no stop for the keyboard: there is one in each row.
fn beside(badge: &Beside) -> gtk::Box {
    let class = match badge.kind {
        BesideKind::Ago => "ago",
        BesideKind::NotePill | BesideKind::NoteText => "note-badge",
        BesideKind::Keyword => "keyword",
    };
    let root = gtk::Box::builder()
        .css_classes(["beside", class])
        .accessible_role(gtk::AccessibleRole::Img)
        .tooltip_text(&badge.tooltip)
        .valign(gtk::Align::Center)
        .build();
    if badge.kind == BesideKind::Keyword {
        root.append(&Icon::new(Shape::BellRing, 11));
    }
    if badge.kind == BesideKind::NotePill {
        root.add_css_class("pill");
    }
    let text = gtk::Label::builder()
        .label(&badge.text)
        .css_classes(["beside-text"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(22)
        .build();
    root.append(&text);
    name(&root, &badge.label());
    root
}

fn time(says: &str, full: &str, variant: &str) -> gtk::Label {
    let time = gtk::Label::builder()
        .css_classes(["time"])
        .label(says)
        .tooltip_text(full)
        .build();
    time.hook("message-time");
    time.mark_as("variant", variant);
    time
}

fn mark(shape: Shape, label: &str, tooltip: &str) -> Icon {
    let mark = Icon::new(shape, 12);
    mark.set_accessible_role(gtk::AccessibleRole::Img);
    mark.add_css_class("message-mark");
    mark.set_tooltip_text(Some(tooltip));
    name(&mark, label);
    mark
}

/// How far an own message came.
fn status(now: &MessageRow) -> Option<Icon> {
    let (shape, state, label) = match now.status? {
        MessageStatus::Pending => (Shape::Clock, "pending", "Sending"),
        MessageStatus::Sent => (Shape::Check, "sent", "Sent"),
        MessageStatus::Delivered => (Shape::CheckCheck, "delivered", "Delivered"),
        MessageStatus::Read => (Shape::CheckCheck, "read", "Read"),
        MessageStatus::Failed => return None,
    };
    let mark = mark(shape, label, label);
    mark.hook("message-status");
    mark.mark_as("status", state);
    Some(mark)
}

fn noted(class: &str, says: &str) -> gtk::Box {
    let note = gtk::Box::builder().css_classes(["note", class]).build();
    note.append(&Icon::new(Shape::CircleAlert, 14));
    note.append(&gtk::Label::new(Some(says)));
    note
}

/// In the boxed layout: where it says who wrote the message.
fn author_column() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["author-column"])
        .hexpand(false)
        .build()
}
