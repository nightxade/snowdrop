//! One page of the settings, under its title.

use std::collections::HashSet;
use std::rc::Rc;

use gtk::accessible::Property;
use gtk::prelude::*;
use snowdrop_view::settings::pages::Page;

use super::rows::{Content, LINE};
use super::{
    about, accessibility, appearance, behaviour, connection, custom_css, custom_emoji, data,
    keybinds, notifications, plugins, privacy, profile, theme_page, vim_keys,
};
use crate::context::Context;
use crate::icon::Shape;
use crate::line_length::in_lines_of;
use crate::parts::name;

/// Goes to another page.
pub type Go = Rc<dyn Fn(Page)>;

pub struct PageView {
    pub page: Page,
    pub root: gtk::Box,
    /// Around the title: a label does not take the keyboard.
    title: gtk::Box,
    content: Content,
}

pub const fn shape(page: Page) -> Shape {
    match page {
        Page::Profile => Shape::UserRound,
        Page::Privacy => Shape::Shield,
        Page::Appearance => Shape::Palette,
        Page::Accessibility => Shape::Accessibility,
        Page::Notifications => Shape::Bell,
        Page::Keybinds => Shape::Keyboard,
        Page::Behaviour => Shape::SlidersHorizontal,
        Page::CustomEmoji => Shape::Smile,
        Page::Plugins | Page::VimKeys => Shape::Puzzle,
        Page::Themes => Shape::Paintbrush,
        Page::CustomCss => Shape::Braces,
        Page::Connection => Shape::PlugZap,
        Page::Data => Shape::HardDrive,
        Page::About => Shape::Info,
    }
}

impl PageView {
    pub fn new(context: &Context, page: Page, go: Go) -> Self {
        let info = page.info();
        let title = gtk::Label::builder()
            .css_classes(["settings-page-title"])
            .label(info.title)
            .xalign(0.0)
            .build();
        let heading = gtk::Box::builder()
            .css_classes(["settings-page-heading"])
            .halign(gtk::Align::Start)
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        heading.append(&title);
        name(&heading, info.title);
        let about = gtk::Label::builder()
            .css_classes(["settings-page-about"])
            .label(info.description)
            .xalign(0.0)
            .halign(gtk::Align::Start)
            .wrap(true)
            .natural_wrap_mode(gtk::NaturalWrapMode::None)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["settings-page"])
            .build();
        root.update_property(&[Property::Label(info.title)]);
        root.append(&heading);
        root.append(&in_lines_of(LINE, &about));
        let made = match page {
            Page::Profile => profile::page(context),
            Page::Privacy => privacy::page(context),
            Page::Accessibility => accessibility::page(context),
            Page::Behaviour => behaviour::page(context),
            Page::Appearance => appearance::page(context),
            Page::Notifications => notifications::page(context, go),
            Page::Keybinds => keybinds::page(context),
            Page::Plugins => plugins::page(context),
            Page::CustomEmoji => custom_emoji::page(context),
            Page::Themes => theme_page::page(context),
            Page::CustomCss => custom_css::page(context),
            Page::Data => data::page(context),
            Page::Connection => connection::page(context),
            Page::About => about::page(context),
            Page::VimKeys => vim_keys::page(context),
        };
        root.append(&made.root);
        Self {
            page,
            root,
            title: heading,
            content: made,
        }
    }

    pub fn foot(&self) -> Option<&gtk::Box> {
        self.content.foot()
    }

    pub fn focus(&self) {
        self.title.grab_focus();
    }

    pub fn find(&self, found: Option<&HashSet<String>>) {
        self.content.find(found);
        // Among others it is no place of its own.
        self.title.set_focusable(found.is_none());
    }
}
