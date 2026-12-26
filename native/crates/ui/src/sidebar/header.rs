//! Above the list: finding and starting a chat in Home, the name of the space in a space.

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::commands::{Keybind, core_ids as ids};
use snowdrop_core::stores::spaces::{SpaceId, Spaces};
use snowdrop_core::stores::ui::Place;
use snowdrop_view::menu::space_menu;

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::menu::{self, Menu, Side};
use crate::parts::{icon_button, line, row, set_label};
use crate::style::Mark;

pub fn header(context: &Context) -> (gtk::Box, Subscription) {
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    header.hook("sidebar-header");

    let find_text = line("text");
    find_text.set_text("Find or start a conversation");
    let find = gtk::Button::builder()
        .css_classes(["find"])
        .child(&row(&[
            Icon::new(Shape::Search, 14).upcast_ref(),
            find_text.upcast_ref(),
        ]))
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    find.set_tooltip_text(Some(&with_keys(
        context,
        "Quick switcher",
        ids::QUICK_SWITCHER,
    )));
    runs(&find, context, ids::QUICK_SWITCHER);
    let button = |shape, label, class, command| {
        let button = icon_button(shape, label, class);
        button.set_tooltip_text(Some(&with_keys(context, label, command)));
        runs(&button, context, command);
        button
    };
    let search = button(
        Shape::MessageSquareText,
        "Search all chats",
        "search-all",
        ids::SEARCH_ALL,
    );
    let new = button(
        Shape::SquarePen,
        "New message",
        "new-message",
        ids::NEW_MESSAGE,
    );

    let emoji = gtk::Label::new(None);
    let name = line("space-name");
    let space = gtk::Button::builder()
        .css_classes(["space-button"])
        .child(&row(&[
            emoji.upcast_ref(),
            name.upcast_ref(),
            Icon::new(Shape::ChevronDown, 18).upcast_ref(),
        ]))
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    menu::on_click(&space, context, Side::Bottom, |context| {
        let place = context.app.stores.ui.get().place().clone();
        match place {
            Place::Space(id) => space_options(context, &id),
            Place::Home => Menu {
                label: String::new(),
                entries: Vec::new(),
            },
        }
    });
    for child in [&find, &search, &new, &space] {
        header.append(child);
    }

    let spaces = context.app.spaces.clone();
    // The rail changes with every space, and says where the user is.
    let watching = context.overview.rail.watch(
        move |rail| title(&spaces.get(), &rail.place),
        move |title| {
            for home in [&find, &search, &new] {
                home.set_visible(title.is_none());
            }
            space.set_visible(title.is_some());
            if let Some((own_emoji, own_name)) = title {
                emoji.set_visible(own_emoji.is_some());
                emoji.set_text(own_emoji.as_deref().unwrap_or_default());
                name.set_text(own_name);
                set_label(&space, own_name);
            }
        },
    );
    (header, watching)
}

/// The menu of a space, here and on the rail.
pub fn space_options(context: &Context, id: &SpaceId) -> Menu {
    let name = {
        let spaces = context.app.spaces.get();
        spaces.data().get(id).map(|space| space.name.clone())
    };
    Menu {
        label: format!("{} options", name.unwrap_or_default()),
        entries: space_menu(&context.app, id),
    }
}

/// The emoji and the name of a space; `None` for Home.
fn title(spaces: &Spaces, place: &Place) -> Option<(Option<String>, String)> {
    let Place::Space(id) = place else { return None };
    let space = spaces.data().get(id)?;
    Some((space.emoji.clone(), space.name.clone()))
}

fn runs(button: &gtk::Button, context: &Context, command: &'static str) {
    let context = context.clone();
    button.connect_clicked(move |_| context.execute(command));
}

/// The label of a button with the keys that do the same.
pub fn with_keys(context: &Context, label: &str, command: &str) -> String {
    let settings = context.app.stores.settings.get();
    let own = settings.keybinds.get(command).map(String::as_str);
    let keys = own.or_else(|| snowdrop_core::commands::default_keybind(command));
    match keys.and_then(|keys| keys.parse::<Keybind>().ok()) {
        Some(keys) => format!("{label}  {keys}"),
        None => label.to_owned(),
    }
}
