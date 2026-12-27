//! Says which of Vim's modes the composer is in, and what is typed of a command.

use std::cell::Cell;

use gtk::accessible::Property;
use gtk::prelude::*;
use snowdrop_plugins::Shown;
use snowdrop_vim::Mode;

use crate::style::Mark;

pub struct ModePill {
    pub root: gtk::Box,
    mode: gtk::Label,
    keys: gtk::Label,
    last: Cell<Option<Mode>>,
}

fn spoken(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "Normal mode",
        Mode::Insert => "Insert mode",
        Mode::Visual => "Visual mode",
        Mode::VisualLine => "Visual line mode",
    }
}

impl ModePill {
    pub fn new() -> Self {
        let mode = gtk::Label::builder().css_classes(["vim-label"]).build();
        let keys = gtk::Label::builder().css_classes(["vim-keys"]).build();
        let root = gtk::Box::builder()
            .css_classes(["vim-pill"])
            .valign(gtk::Align::Center)
            .tooltip_text("Vim mode · Esc for Normal mode, ? for keys")
            .visible(false)
            .build();
        root.hook("vim-mode");
        root.append(&mode);
        root.append(&keys);
        Self {
            root,
            mode,
            keys,
            last: Cell::default(),
        }
    }

    /// `field` is what is written in, which has the mode as its description.
    pub fn draw(&self, shown: Option<&Shown>, field: &gtk::Widget) {
        self.root.set_visible(shown.is_some());
        let mode = shown.map(|shown| shown.mode);
        let before = self.last.replace(mode);
        let Some(Shown { mode, pending, .. }) = shown else {
            if before.is_some() {
                field.reset_property(gtk::AccessibleProperty::Description);
            }
            return;
        };
        self.keys.set_text(&pending.replace(' ', "␣"));
        self.keys.set_visible(!pending.is_empty());
        if before == Some(*mode) {
            return;
        }
        self.mode.set_text(mode.label());
        self.root.mark("normal", *mode == Mode::Normal);
        let is_visual = matches!(mode, Mode::Visual | Mode::VisualLine);
        self.root.mark("visual", is_visual);
        let now = spoken(*mode);
        field.update_property(&[Property::Description(&format!("Vim: {now}"))]);
        if before.is_some() {
            field.announce(now, gtk::AccessibleAnnouncementPriority::Medium);
        }
    }
}
