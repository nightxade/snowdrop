//! The user, at the bottom of the sidebar.

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::commands::core_ids as ids;
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_view::Account;
use snowdrop_view::menu::account_menu;

use super::header::with_keys;
use crate::avatar::Avatar;
use crate::boxed;
use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::menu::{self, Menu, Side};
use crate::parts::{icon_button, line, name, set_label};
use crate::style::Mark;

/// The user's name. In the boxed layout the connection is a dot beside it.
fn beside_dot(own_name: &gtk::Label) -> (gtk::Box, gtk::Label) {
    let dot = gtk::Label::builder()
        .css_classes(["link-dot"])
        .label("●")
        .accessible_role(gtk::AccessibleRole::Img)
        .halign(gtk::Align::Start)
        .hexpand(true)
        .build();
    boxed::only(&dot);
    boxed::follow(own_name, |own_name, is_boxed| {
        // There it is no wider than it has to be.
        if let Some(own_name) = own_name.downcast_ref::<gtk::Label>() {
            own_name.set_max_width_chars(if is_boxed { -1 } else { 1 });
            own_name.set_hexpand(!is_boxed);
        }
    });
    let who = gtk::Box::builder().css_classes(["who"]).build();
    who.append(own_name);
    who.append(&dot);
    (who, dot)
}

pub fn panel(context: &Context) -> (gtk::Box, Vec<Subscription>) {
    let avatar = Avatar::new(&context.portraits, 32);
    let own_name = line("name");
    let subtitle = line("subtitle");
    let progress = gtk::ProgressBar::builder()
        .css_classes(["import-progress"])
        .build();
    name(&progress, "Importing message history");
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    let (who, link) = beside_dot(&own_name);
    boxed::never(&avatar.root);
    boxed::never(&subtitle);
    text.append(&who);
    text.append(&subtitle);
    text.append(&progress);
    let identity = gtk::Box::builder()
        .css_classes(["identity"])
        .hexpand(true)
        .build();
    identity.append(&avatar.root);
    identity.append(&text);

    let notify = icon_button(Shape::Bell, "", "notifications");
    let with = context.clone();
    notify.connect_clicked(move |_| {
        let settings = &with.app.stores.settings;
        settings.update(|s| s.notifications.enabled = !s.notifications.enabled);
    });
    let settings = icon_button(Shape::Settings, "Settings", "open-settings");
    settings.set_tooltip_text(Some(&with_keys(context, "Settings", ids::OPEN_SETTINGS)));
    let with = context.clone();
    settings.connect_clicked(move |_| with.execute(ids::OPEN_SETTINGS));

    let more = icon_button(Shape::EllipsisVertical, "Account menu", "account-menu");
    menu::on_click(&more, context, Side::Bottom, |context| {
        Menu::new("Account menu", account_menu(&context.app))
    });

    let panel = gtk::Box::builder()
        .accessible_role(gtk::AccessibleRole::Region)
        .build();
    panel.hook("user-panel");
    name(&panel, "Your account");
    panel.append(&boxed::title("you"));
    panel.append(&identity);
    panel.append(&notify);
    panel.append(&settings);
    panel.append(&more);

    let about = context.overview.account.watch(Account::clone, move |me| {
        avatar.draw(&me.face);
        own_name.set_text(&me.name);
        subtitle.set_text(&me.line);
        link.set_tooltip_text(Some(&me.line));
        name(&link, &me.line);
        let status = match me.status {
            ConnectionStatus::Online => "online",
            ConnectionStatus::Connecting => "connecting",
            ConnectionStatus::Offline => "offline",
            ConnectionStatus::Error => "error",
        };
        for part in [&subtitle, &link] {
            part.mark_as("status", status);
        }
        progress.set_visible(me.importing.is_some());
        progress.set_fraction(f64::from(me.importing.unwrap_or(0)) / 100.0);
    });
    let notifying = context.app.stores.settings.watch(
        |settings| settings.notifications.enabled,
        move |&on| {
            let (shape, label) = if on {
                (Shape::Bell, "Turn off notifications")
            } else {
                (Shape::BellOff, "Turn on notifications")
            };
            notify.set_child(Some(&Icon::new(shape, 20)));
            notify.mark("active", !on);
            if on {
                notify.remove_css_class("notifications-off");
            } else {
                notify.add_css_class("notifications-off");
            }
            set_label(&notify, label);
        },
    );
    (panel, vec![about, notifying])
}
