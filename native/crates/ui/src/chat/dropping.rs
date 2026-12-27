//! Files that are dropped anywhere on the open chat.

use gtk::gdk;
use gtk::prelude::*;

use super::Handle;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::style::Mark;

/// Lets files be dropped on `area` while something can be written in the chat, and says so over
/// it as long as they are held there.
pub fn take_files(area: &gtk::Overlay, context: &Context) {
    let title = gtk::Label::builder()
        .css_classes(["drop-title"])
        .label("Drop to add to your message")
        .wrap(true)
        .build();
    let hint = gtk::Label::builder()
        .css_classes(["drop-hint"])
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .build();
    let icon = gtk::Box::builder()
        .css_classes(["drop-icon"])
        .halign(gtk::Align::Center)
        .build();
    let upload = Icon::new(Shape::Upload, 28);
    upload.set_hexpand(true);
    icon.append(&upload);
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["drop-card"])
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .vexpand(true)
        .build();
    card.append(&icon);
    card.append(&title);
    card.append(&hint);
    let overlay = gtk::Box::builder()
        .css_classes(["drop-overlay"])
        .can_target(false)
        .visible(false)
        .build();
    overlay.hook("drop-overlay");
    overlay.append(&card);
    area.add_overlay(&overlay);

    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    // Before the field, which would write down where they are.
    target.set_propagation_phase(gtk::PropagationPhase::Capture);
    let takes = |chat: &Handle| chat.below().is_some_and(|below| below.takes_files());
    let chat = context.chat.clone();
    target.connect_accept(move |_, drop| {
        let formats = drop.formats().union_deserialize_types();
        formats.contains_type(gdk::FileList::static_type()) && takes(&chat)
    });
    let (shown, with) = (overlay.clone(), context.clone());
    target.connect_enter(move |_, _, _| {
        let chat = with.app.stores.ui.get().selected().cloned();
        let chat = chat.map(|chat| with.title(&chat)).unwrap_or_default();
        hint.set_text(&format!(
            "For {chat}. Nothing is sent until you press Enter."
        ));
        shown.set_visible(true);
        gdk::DragAction::COPY
    });
    let shown = overlay.clone();
    target.connect_leave(move |_| shown.set_visible(false));
    let chat = context.chat.clone();
    target.connect_drop(move |_, dropped, _, _| {
        overlay.set_visible(false);
        let files = dropped.get::<gdk::FileList>().map(|list| list.files());
        let below = chat.below();
        match below.zip(files.ok()) {
            Some((below, files)) if !files.is_empty() => {
                below.attach(files);
                true
            }
            _ => false,
        }
    });
    area.add_controller(target);
}
