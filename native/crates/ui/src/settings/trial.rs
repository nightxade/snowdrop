//! Asks whether something that could hide everything stays. It goes by itself when nobody answers.

use gtk::prelude::*;
use snowdrop_view::settings::trial::Trial;

use crate::context::Context;
use crate::parts::{holds_focus, name};

/// A bar over the whole window. It is dressed in a style sheet above that of the user, so theirs
/// can't hide, move or recolour it.
pub struct TrialBar {
    root: gtk::Box,
    over: Option<gtk::Overlay>,
}

/// The layer that such a bar goes on.
pub type Top = std::rc::Rc<gtk::glib::WeakRef<gtk::Overlay>>;

impl TrialBar {
    /// Shows while `trial` runs. The keyboard goes to `back` when the bar goes with it.
    pub fn new(
        context: &Context,
        question: &'static str,
        trial: &Trial,
        back: &gtk::Widget,
        [keep, revert]: [Box<dyn Fn()>; 2],
    ) -> Self {
        let root = gtk::Box::builder()
            .css_classes(["trial"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::AlertDialog)
            .visible(false)
            .build();
        name(&root, question);
        let says = gtk::Label::builder().css_classes(["trial-says"]).build();
        root.append(&says);
        for (label, class, act) in [
            ("Keep", "trial-keep", keep),
            ("Revert", "trial-revert", revert),
        ] {
            let button = gtk::Button::builder()
                .label(label)
                .css_classes([class])
                .build();
            button.connect_clicked(move |_| act());
            root.append(&button);
        }
        let over = context.top.upgrade();
        if let Some(over) = &over {
            over.add_overlay(&root);
        }
        let (bar, back) = (root.downgrade(), back.downgrade());
        let runs = trial.clone();
        trial.on_change(move || {
            let Some(bar) = bar.upgrade() else { return };
            let left = runs.left();
            if let Some(left) = left {
                says.set_text(&format!("{question} Reverting in {left}s"));
                if !bar.get_visible() {
                    let priority = gtk::AccessibleAnnouncementPriority::High;
                    bar.announce(&says.text(), priority);
                }
            } else if holds_focus(&bar)
                && let Some(back) = back.upgrade()
            {
                back.grab_focus();
            }
            bar.set_visible(left.is_some());
        });
        Self { root, over }
    }
}

impl Drop for TrialBar {
    fn drop(&mut self) {
        if let Some(over) = &self.over {
            over.remove_overlay(&self.root);
        }
    }
}
