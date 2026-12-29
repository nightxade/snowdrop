//! One of a few, from a list that opens below.

use std::cell::Cell;
use std::rc::Rc;

use gtk::accessible::Property;
use gtk::glib;
use gtk::prelude::*;

use crate::icon::{Icon, Shape};

/// Draws the one that is chosen, with the arrow.
fn chosen() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        let line = gtk::Box::builder().build();
        line.append(&label);
        let arrow = Icon::new(Shape::ChevronDown, 16);
        arrow.add_css_class("select-arrow");
        line.append(&arrow);
        item.set_child(Some(&line));
        item.property_expression("item")
            .chain_property::<gtk::StringObject>("string")
            .bind(&label, "label", gtk::Widget::NONE);
    });
    factory
}

/// It shows what is so, not what the user picked: that it becomes so is up to whoever is told.
pub struct Select<T> {
    pub root: gtk::DropDown,
    values: Rc<[T]>,
    /// The one that is so.
    now: Rc<Cell<u32>>,
}

impl<T: Copy + PartialEq + 'static> Select<T> {
    pub fn new(label: &str, hint: &str, choices: &[(T, &str)]) -> Self {
        let labels: Vec<&str> = choices.iter().map(|(_, label)| *label).collect();
        let root = gtk::DropDown::from_strings(&labels);
        root.add_css_class("select");
        // GTK's own arrow is heavier than the other icons.
        root.set_show_arrow(false);
        root.set_list_factory(root.factory().as_ref());
        root.set_factory(Some(&chosen()));
        root.set_valign(gtk::Align::Center);
        root.update_property(&[Property::Label(label), Property::Description(hint)]);
        Self {
            root,
            values: choices.iter().map(|(value, _)| *value).collect(),
            now: Rc::default(),
        }
    }

    pub fn on_change(&self, changed: impl Fn(T) + 'static) {
        let (values, now) = (Rc::clone(&self.values), Rc::clone(&self.now));
        self.root.connect_selected_notify(move |root| {
            let at = root.selected();
            if at == now.get() {
                return;
            }
            if let Some(value) = values.get(at as usize) {
                changed(*value);
            }
            // It is still at closing its list.
            let (root, now) = (root.downgrade(), Rc::clone(&now));
            glib::idle_add_local_once(move || {
                if let Some(root) = root.upgrade() {
                    root.set_selected(now.get());
                }
            });
        });
    }

    pub fn set(&self, value: T) {
        let at = self.values.iter().position(|one| *one == value);
        if let Some(at) = at.and_then(|at| u32::try_from(at).ok()) {
            self.now.set(at);
            self.root.set_selected(at);
        }
    }
}
