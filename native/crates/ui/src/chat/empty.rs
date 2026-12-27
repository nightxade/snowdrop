//! The pane while no chat is open.

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::commands::{core_ids as ids, resolve_keybinds};
use snowdrop_core::stores::session::{Phase, Session};

use crate::context::Context;
use crate::icon;
use crate::style::Mark;

pub struct Empty {
    pub root: gtk::Box,
    _watching: [Subscription; 2],
}

impl Empty {
    pub fn new(context: &Context) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["nothing-open"])
            .hexpand(true)
            .vexpand(true)
            .build();
        root.hook("message-pane");
        let draw = || {
            let (with, pane) = (context.clone(), root.clone());
            move || {
                while let Some(before) = pane.first_child() {
                    pane.remove(&before);
                }
                let ready = with.app.stores.session.get().phase() == Phase::Ready;
                pane.append(&if ready { choices(&with) } else { loading() });
            }
        };
        let stores = &context.app.stores;
        let (phase, keys) = (draw(), draw());
        let watching = [
            stores.session.watch(Session::phase, move |_| phase()),
            stores
                .settings
                .watch(|s| s.keybinds.clone(), move |_| keys()),
        ];
        Self {
            root,
            _watching: watching,
        }
    }
}

/// There is nothing to choose from yet, so no words.
fn loading() -> gtk::Box {
    let mark = icon::Mark::new(56);
    mark.add_css_class("loading");
    let pane = centred();
    pane.append(&mark);
    pane
}

fn choices(context: &Context) -> gtk::Box {
    let says = |class: &str, text: &str| {
        gtk::Label::builder()
            .css_classes([class])
            .label(text)
            .build()
    };
    let title = says("nothing-open-title", "Pick a conversation");
    title.set_accessible_role(gtk::AccessibleRole::Heading);
    let pane = centred();
    pane.append(&icon::Mark::new(56));
    pane.append(&title);
    pane.append(&says(
        "nothing-open-text",
        "Choose one from the list, or jump straight to one.",
    ));
    let settings = context.app.stores.settings.get();
    let keybinds = resolve_keybinds(&context.app.commands.all(), &settings.keybinds);
    let shortcuts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["shortcuts"])
        .halign(gtk::Align::Center)
        .build();
    for (what, command) in [
        ("Find a conversation", ids::QUICK_SWITCHER),
        ("Next unread", ids::NEXT_UNREAD),
    ] {
        let Some(keybind) = keybinds.get(command) else {
            continue;
        };
        let name = says("shortcut", what);
        name.set_xalign(0.0);
        name.set_hexpand(true);
        let line = gtk::Box::builder().css_classes(["line"]).build();
        line.append(&name);
        for key in keycaps(&keybind.label()) {
            line.append(&says("key", &key));
        }
        shortcuts.append(&line);
    }
    pane.append(&shortcuts);
    pane
}

fn centred() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["nothing-open-content"])
        .hexpand(true)
        .vexpand(true)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build()
}

/// "Ctrl++" is Ctrl and the plus.
fn keycaps(label: &str) -> Vec<String> {
    let (held, plus) = match label.strip_suffix('+') {
        Some(held) => (held, Some("+")),
        None => (label, None),
    };
    let keys = held.split('+').filter(|key| !key.is_empty());
    keys.chain(plus).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::keycaps;

    #[test]
    fn a_shortcut_is_drawn_key_by_key() {
        assert_eq!(keycaps("Ctrl+Shift+M"), ["Ctrl", "Shift", "M"]);
        assert_eq!(keycaps("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(keycaps("F5"), ["F5"]);
        assert_eq!(keycaps("+"), ["+"]);
    }
}
