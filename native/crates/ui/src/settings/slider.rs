//! A number between two ends, and what it is now in words.

use std::cell::Cell;
use std::rc::Rc;

use gtk::accessible::Property;
use gtk::prelude::*;

pub struct Slider {
    pub root: gtk::Box,
    pub scale: gtk::Scale,
    says: gtk::Label,
    format: fn(f64) -> String,
    /// It is being drawn: that is not the user.
    drawing: Rc<Cell<bool>>,
}

impl Slider {
    pub fn new(ends: (f64, f64), step: f64, format: fn(f64) -> String) -> Self {
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, ends.0, ends.1, step);
        scale.set_hexpand(true);
        let says = gtk::Label::builder()
            .css_classes(["slider-value"])
            .xalign(1.0)
            .width_chars(4)
            .build();
        let root = gtk::Box::builder().css_classes(["slider"]).build();
        root.append(&scale);
        root.append(&says);
        Self {
            root,
            scale,
            says,
            format,
            drawing: Rc::default(),
        }
    }

    pub fn on_change(&self, step: f64, changed: impl Fn(f64) + 'static) {
        let drawing = Rc::clone(&self.drawing);
        self.scale.connect_value_changed(move |scale| {
            if !drawing.get() {
                // Dragged, it is anywhere between.
                changed((scale.value() / step).round() * step);
            }
        });
    }

    pub fn set(&self, value: f64) {
        self.drawing.set(true);
        self.scale.set_value(value);
        self.drawing.set(false);
        let says = (self.format)(value);
        self.says.set_text(&says);
        self.scale.update_property(&[Property::ValueText(&says)]);
    }
}
