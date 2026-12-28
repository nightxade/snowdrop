//! The page of the plugins, each a card.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_plugins::{ALL, Plugin, is_on};
use snowdrop_view::settings::plugins::{Filter, Only, count, has_settings, tags};

use super::plugin_settings::PluginSettings;
use super::rows::Content;
use crate::arrange::{Tiles, arranged};
use crate::context::Context;
use crate::controls::{Segments, Switch, search_field};
use crate::icon::{Icon, Shape};
use crate::parts::{empty_state, icon_button, name, set_pressed};
use crate::select::Select;
use crate::style::Mark;
use crate::wrap::wrapping;

struct Cards {
    context: Context,
    filter: RefCell<Filter>,
    /// What the search of all settings found, while there is one.
    found: RefCell<Option<HashSet<String>>>,
    all: Vec<Card>,
    count: gtk::Label,
    nothing: gtk::Box,
    tools: gtk::Box,
    tag: Select<Option<&'static str>>,
}

/// What the plugins are looked for with.
struct Tools {
    root: gtk::Box,
    query: gtk::Text,
    only: Segments<Only>,
    tag: Select<Option<&'static str>>,
}

impl Tools {
    fn new() -> Self {
        let tools = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["plugins"])
            .build();
        let toolbar = wrapping("plugin-tools");
        let (field, query) = search_field("Search plugins", "Search plugins");
        let only = [(Only::All, "All"), (Only::On, "On"), (Only::Off, "Off")];
        let only = Segments::new("Show", &only, Only::All);
        let all = [(None, "All tags")];
        let all = all
            .into_iter()
            .chain(tags().into_iter().map(|tag| (Some(tag), tag)));
        let tag = Select::new("Filter by tag", "", &all.collect::<Vec<_>>());
        field.remove_css_class("small");
        field.set_hexpand(true);
        toolbar.append(&field);
        toolbar.append(&only.root);
        toolbar.append(&tag.root);
        tools.append(&toolbar);
        let hint = wrapped("plugin-count", "");
        hint.set_markup(&safe_mode_hint("a plugin"));
        tools.append(&hint);
        Self {
            root: tools,
            query,
            only,
            tag,
        }
    }
}

struct Card {
    plugin: &'static Plugin,
    root: gtk::Box,
    switch: Switch,
    /// It would run, were this not safe mode.
    held_back: gtk::Label,
    tags: Vec<(&'static str, gtk::Button)>,
}

fn text(class: &str, says: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .label(says)
        .xalign(0.0)
        .build()
}

pub fn wrapped(class: &str, says: &str) -> gtk::Label {
    let label = text(class, says);
    label.set_wrap(true);
    label.set_max_width_chars(1);
    label.set_hexpand(true);
    label
}

/// Said while the app leaves out what could break it.
pub fn safe_mode(what: &str) -> gtk::Box {
    let safe = gtk::Box::builder()
        .css_classes(["safe-mode", "with-icon"])
        .build();
    safe.append(&Icon::new(Shape::ShieldAlert, 16));
    safe.append(&wrapped("", &format!("Safe mode is on: {what}")));
    safe
}

/// How the app is started without all that `cause` is one of.
pub fn safe_mode_hint(cause: &str) -> String {
    format!(
        "If {cause} ever makes Snowdrop unusable, start it with <tt>snowdrop --safe</tt> to open \
         it without imported themes, Custom CSS and plugins."
    )
}

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["plugins"])
        .build();
    if context.is_safe {
        root.append(&safe_mode(
            "plugins don’t run until you open Snowdrop normally again.",
        ));
    }
    let Tools {
        root: tools,
        query,
        only,
        tag,
    } = Tools::new();
    root.append(&tools);
    let count = text("plugin-count", "");
    count.set_accessible_role(gtk::AccessibleRole::Status);
    root.append(&count);
    let nothing = empty_state(
        Shape::Puzzle,
        "No plugins match",
        "Try another word, or clear the filters.",
    );
    root.append(&nothing);

    let with = context.clone();
    let tiles = Tiles {
        narrowest: 280.0,
        gap: 12.0,
        scale: Rc::new(move || with.scale()),
    };
    let grid = arranged("plugin-cards", tiles);
    root.append(&grid);
    let this = Rc::new_cyclic(|this: &std::rc::Weak<Cards>| {
        let cards = ALL.iter().map(|plugin| {
            let to = this.clone();
            let choose = move |tag| {
                if let Some(this) = to.upgrade() {
                    let now = this.filter.borrow().tag;
                    this.look_for_tag((now != Some(tag)).then_some(tag));
                }
            };
            let card = Card::new(context, plugin, choose);
            grid.append(&card.root);
            card
        });
        Cards {
            context: context.clone(),
            filter: RefCell::default(),
            found: RefCell::default(),
            all: cards.collect(),
            count,
            nothing,
            tools,
            tag,
        }
    });
    this.listen(&query, &only);
    page.root.append(&root);
    let with = Rc::downgrade(&this);
    page.watch(
        context,
        |settings| {
            ALL.iter()
                .map(|plugin| is_on(plugin, settings))
                .collect::<Vec<_>>()
        },
        move |_| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        },
    );
    this.draw();
    let with = Rc::downgrade(&this);
    page.on_find(move |found| {
        if let Some(this) = with.upgrade() {
            this.tools.set_visible(found.is_none());
            this.found.replace(found.cloned());
            this.draw();
        }
    });
    page.hold(this);
    page
}

impl Cards {
    fn listen(self: &Rc<Self>, query: &gtk::Text, only: &Segments<Only>) {
        let with = Rc::downgrade(self);
        query.connect_changed(move |query| {
            if let Some(this) = with.upgrade() {
                this.filter.borrow_mut().query = query.text().into();
                this.draw();
            }
        });
        let with = Rc::downgrade(self);
        only.on_change(move |only| {
            if let Some(this) = with.upgrade() {
                this.filter.borrow_mut().only = only;
                this.draw();
            }
        });
        let with = Rc::downgrade(self);
        self.tag.on_change(move |tag| {
            if let Some(this) = with.upgrade() {
                this.look_for_tag(tag);
            }
        });
    }

    fn look_for_tag(&self, tag: Option<&'static str>) {
        self.filter.borrow_mut().tag = tag;
        self.tag.set(tag);
        self.draw();
    }

    fn draw(&self) {
        let settings = self.context.app.stores.settings.get();
        let (filter, found) = (self.filter.borrow(), self.found.borrow());
        let mut shown = 0;
        for card in &self.all {
            let plugin = card.plugin;
            let on = is_on(plugin, &settings);
            let id = format!("plugin.{}", plugin.id);
            let is_found = found.as_ref().is_none_or(|found| found.contains(&id));
            let is_seen = is_found && filter.lets_through(plugin, on);
            card.root.set_visible(is_seen);
            shown += usize::from(is_seen);
            card.root.mark("on", on);
            card.switch.set(on);
            let verb = if on { "Disable" } else { "Enable" };
            name(&card.switch.root, &format!("{verb} {}", plugin.name));
            card.held_back.set_visible(self.context.is_safe && on);
            for (tag, button) in &card.tags {
                let is_wanted = filter.tag == Some(*tag);
                button.mark("wanted", is_wanted);
                set_pressed(button, is_wanted);
            }
        }
        self.count.set_text(&count(&settings, shown));
        self.nothing.set_visible(shown == 0);
    }
}

impl Card {
    fn new(
        context: &Context,
        plugin: &'static Plugin,
        choose: impl Fn(&'static str) + Clone + 'static,
    ) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["plugin-card"])
            .accessible_role(gtk::AccessibleRole::Article)
            .build();
        root.hook("plugin-card");
        name(&root, plugin.name);
        let head = gtk::Box::builder().css_classes(["plugin-head"]).build();
        let title = text("plugin-name", plugin.name);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_hexpand(true);
        head.append(&title);
        if has_settings(plugin) {
            let label = format!("{} settings", plugin.name);
            let open = icon_button(Shape::Settings2, &label, "small");
            open.set_valign(gtk::Align::Center);
            let with = context.clone();
            open.connect_clicked(move |_| {
                with.over.open(PluginSettings::new(&with, plugin));
            });
            head.append(&open);
        }
        let switch = Switch::alone("", false);
        let settings = context.app.stores.settings.clone();
        switch.on_change(move |on| settings.update(|s| s.set_plugin_enabled(plugin.id, on)));
        head.append(&switch.root);
        root.append(&head);
        let about = wrapped("plugin-about", plugin.description);
        about.set_vexpand(true);
        about.set_yalign(0.0);
        root.append(&about);

        let foot = gtk::Box::builder().css_classes(["plugin-foot"]).build();
        foot.append(&text("plugin-from", "Built in"));
        let held_back = text("plugin-from", "Off in safe mode");
        foot.append(&held_back);
        foot.append(&gtk::Box::builder().hexpand(true).build());
        let tags = plugin.tags.iter().map(|&tag| {
            let button = gtk::Button::builder()
                .label(tag)
                .css_classes(["plugin-tag"])
                .build();
            let choose = choose.clone();
            button.connect_clicked(move |_| choose(tag));
            foot.append(&button);
            (tag, button)
        });
        let tags = tags.collect();
        root.append(&foot);
        Self {
            plugin,
            root,
            switch,
            held_back,
            tags,
        }
    }
}
