//! The page about what the desktop announces.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::stores::settings::NotificationMode;
use snowdrop_view::settings::pages::Page;

use super::page::Go;
use super::rows::{Content, Row, Tone, Way};
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::{Icon, Shape};
use crate::parts::name;

/// A button with a picture before its word.
fn send_button() -> gtk::Button {
    let send = button("", Variant::Secondary);
    let line = gtk::Box::builder().css_classes(["with-icon"]).build();
    line.append(&Icon::new(Shape::Send, 16));
    line.append(&gtk::Label::new(Some("Send a test")));
    send.set_child(Some(&line));
    name(&send, "Send a test");
    send
}

pub fn page(context: &Context, go: Go) -> Content {
    let mut page = Content::new();
    let section = page.section(None);
    let send = send_button();
    let row = Row::new(context, "notifications.permission", Way::Beside)
        .about("Allowed. Snowdrop can show desktop notifications.")
        .with(&send);
    let (app, says) = (Rc::clone(&context.app), row.clone());
    let latest = Rc::new(Cell::new(0_u32));
    send.connect_clicked(move |_| {
        says.note(Tone::Success, None);
        let test = app.notifications.test();
        let (says, latest) = (says.clone(), Rc::clone(&latest));
        let this = latest.get().wrapping_add(1);
        latest.set(this);
        let work = async move {
            let shown = test.await;
            if latest.get() != this {
                return;
            }
            if shown {
                says.note_with(
                    Shape::CircleCheck,
                    Tone::Success,
                    Some("Sent. If nothing appeared, check your system’s do-not-disturb setting."),
                );
            } else {
                says.note(
                    Tone::Warning,
                    Some(
                        "No notification service answered. Check that one is running, then try \
                         again.",
                    ),
                );
            }
        };
        app.app().runtime.spawn(work).detach();
    });
    section.add(&row);
    when(context, &mut page, go);
    page.remark("Notifications are shown by your system while Snowdrop is running.");
    page
}

fn when(context: &Context, page: &mut Content, go: Go) {
    let section = page.section(Some("When to notify"));
    section.add(&page.switch(
        context,
        "notifications.enabled",
        "Never for the conversation you’re looking at. The bell in your user panel toggles this \
         too.",
        |s| s.notifications.enabled,
        |s, on| s.notifications.enabled = on,
    ));
    let mode = page.segments(
        context,
        Row::new(context, "notifications.mode", Way::Top),
        &[
            (NotificationMode::All, "All messages"),
            (NotificationMode::Mentions, "Mentions"),
            (NotificationMode::None, "Nothing"),
        ],
        |s| s.notifications.mode,
        |s, mode| s.notifications.mode = mode,
    );
    section.add(&mode);
    let preview = page.switch(
        context,
        "notifications.preview",
        "Off shows only who wrote, for when others can see your screen. Spoilers are never shown.",
        |s| s.notifications.show_preview,
        |s, on| s.notifications.show_preview = on,
    );
    section.add(&preview);
    page.watch(
        context,
        |s| (s.notifications.enabled, s.notifications.mode),
        move |&(on, now)| {
            mode.say(match now {
                NotificationMode::Mentions => {
                    "Groups notify only when someone @mentions you or a keyword alert matches. \
                     Direct messages always notify."
                }
                NotificationMode::None => {
                    "Nothing notifies, mentions included. Unread badges still update."
                }
                NotificationMode::All => {
                    "Every new message, except in muted conversations and spaces."
                }
            });
            mode.dim(!on);
            preview.dim(!on);
        },
    );
    let alerts = button("Set up keyword alerts", Variant::Secondary);
    alerts.add_css_class("small");
    alerts.connect_clicked(move |_| go(Page::Plugins));
    section.add(
        &Row::new(context, "notifications.mute", Way::Beside)
            .about(
                "Right-click a space or conversation and choose Mute to silence it (for a while \
                 or until you turn it back on). Mentions of you and keyword alerts still come \
                 through.",
            )
            .with(&alerts),
    );
    let sounds = Row::new(context, "notifications.sound", Way::Beside).about(
        "No sound is played by Snowdrop. Desktop notifications are sent silently; your system \
         decides whether to make a sound for them.",
    );
    sounds.dim(true);
    section.add(&sounds);
}
