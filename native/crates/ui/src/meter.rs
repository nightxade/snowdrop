//! How far something is, or how full.

use gtk::prelude::*;

use crate::parts::name;

pub struct Meter {
    pub root: gtk::ProgressBar,
}

/// So that it can be seen that there is one.
const LEAST: f64 = 0.01;

impl Meter {
    /// How far something is, shown while there is a percent.
    pub fn of_progress(label: &str) -> Self {
        let this = Self::with(label, gtk::AccessibleRole::ProgressBar);
        this.root.set_visible(false);
        this
    }

    /// How full something is.
    pub fn of_room(label: &str) -> Self {
        Self::with(label, gtk::AccessibleRole::Meter)
    }

    fn with(label: &str, role: gtk::AccessibleRole) -> Self {
        let root = gtk::ProgressBar::builder()
            .css_classes(["meter"])
            .hexpand(true)
            .accessible_role(role)
            .build();
        name(&root, label);
        Self { root }
    }

    /// Of 1.
    pub fn fill(&self, share: f64) {
        self.root.set_fraction(share.clamp(LEAST, 1.0));
    }

    pub fn show(&self, percent: Option<u8>) {
        self.root.set_visible(percent.is_some());
        if let Some(percent) = percent {
            self.fill(f64::from(percent) / 100.0);
        }
    }
}
