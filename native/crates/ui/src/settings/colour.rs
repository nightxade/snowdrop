//! A colour: one of a few, or any other, picked or typed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::accessible::{Property, State};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use snowdrop_view::settings::look::typed_colour;

use crate::canvas::{Canvas, colour};
use crate::choices;
use crate::parts::name;
use crate::style::Mark;
use crate::wrap::wrapping;

pub struct ColourField {
    pub root: gtk::Box,
    inner: Rc<Inner>,
}

struct Inner {
    presets: Vec<(&'static str, gtk::CheckButton)>,
    /// None of the presets: what the others are then in a group with.
    none: gtk::CheckButton,
    custom: gtk::Box,
    pick: Canvas,
    hex: gtk::Text,
    now: RefCell<String>,
    drawing: Cell<bool>,
    changed: Box<dyn Fn(String)>,
}

fn dot(class: &str, hex: &str) -> Canvas {
    let fill = colour(hex);
    Canvas::new(class, move |pen, width, height| {
        pen.fill([0.0, 0.0, width, height], 0.0, &fill);
    })
}

impl ColourField {
    pub fn new(
        label: &str,
        presets: &'static [(&'static str, &'static str)],
        changed: impl Fn(String) + 'static,
    ) -> Self {
        let root = wrapping("colour-field");
        let line = wrapping("colour-presets");
        line.set_accessible_role(gtk::AccessibleRole::RadioGroup);
        choices::steer(&line);
        name(&line, label);
        let none = gtk::CheckButton::new();
        let presets: Vec<_> = presets
            .iter()
            .map(|&(value, label)| {
                let choice = gtk::CheckButton::builder()
                    .child(&dot("colour-dot", value))
                    .css_classes(["hue-choice"])
                    .tooltip_text(label)
                    .group(&none)
                    .build();
                name(&choice, label);
                line.append(&choice);
                (value, choice)
            })
            .collect();
        root.append(&line);

        let pick = dot("colour-picked", "#808080");
        let picker = gtk::Button::builder()
            .css_classes(["colour-picker"])
            .child(&pick)
            .valign(gtk::Align::Center)
            .build();
        name(&picker, &format!("Custom {}", label.to_lowercase()));
        let hex = gtk::Text::builder()
            .css_classes(["colour-hex"])
            .placeholder_text("#5fbf9f")
            .max_length(7)
            .width_chars(8)
            .max_width_chars(8)
            .build();
        name(&hex, "Hex value");
        let custom = gtk::Box::builder().css_classes(["colour-custom"]).build();
        custom.append(&picker);
        custom.append(&hex);
        root.append(&custom);

        let inner = Rc::new(Inner {
            presets,
            none,
            custom,
            pick,
            hex,
            now: RefCell::default(),
            drawing: Cell::default(),
            changed: Box::new(changed),
        });
        inner.listen(&picker);
        Self { root, inner }
    }

    pub fn set(&self, value: &str) {
        self.inner.set(&value.to_ascii_lowercase());
    }
}

impl Inner {
    fn listen(self: &Rc<Self>, picker: &gtk::Button) {
        for (value, choice) in &self.presets {
            let (this, value) = (Rc::downgrade(self), *value);
            choice.connect_toggled(move |choice| {
                choice.mark("checked", choice.is_active());
                if let Some(this) = this.upgrade()
                    && choice.is_active()
                    && !this.drawing.get()
                {
                    (this.changed)(value.to_ascii_lowercase());
                }
            });
        }
        let this = Rc::downgrade(self);
        self.hex.connect_changed(move |hex| {
            let Some(this) = this.upgrade().filter(|this| !this.drawing.get()) else {
                return;
            };
            let text = hex.text();
            let typed = typed_colour(&text);
            let is_wrong = typed.is_none() && !matches!(&*text, "" | "#");
            this.custom.mark("invalid", is_wrong);
            let invalid = if is_wrong {
                gtk::AccessibleInvalidState::True
            } else {
                gtk::AccessibleInvalidState::False
            };
            hex.update_state(&[State::Invalid(invalid)]);
            if let Some(typed) = typed {
                // The field is in the middle of telling of the change.
                glib::idle_add_local_once(move || (this.changed)(typed));
            }
        });
        let this = Rc::downgrade(self);
        picker.connect_clicked(move |picker| {
            let Some(this) = this.upgrade() else { return };
            let window = picker.root().and_downcast::<gtk::Window>();
            let first = colour(&this.now.borrow());
            let dialog = gtk::ColorDialog::builder().with_alpha(false).build();
            let done = move |picked: Result<gdk::RGBA, glib::Error>| {
                // An error is the user who changed their mind.
                if let Ok(picked) = picked {
                    (this.changed)(hex_of(&picked));
                }
            };
            dialog.choose_rgba(
                window.as_ref(),
                Some(&first),
                None::<&gio::Cancellable>,
                done,
            );
        });
    }

    fn set(&self, value: &str) {
        self.drawing.set(true);
        let preset = self
            .presets
            .iter()
            .find(|(one, _)| one.eq_ignore_ascii_case(value));
        preset
            .map_or(&self.none, |(_, choice)| choice)
            .set_active(true);
        self.custom.mark("active", preset.is_none());
        let fill = colour(value);
        self.pick.draw(move |pen, width, height| {
            pen.fill([0.0, 0.0, width, height], 0.0, &fill);
        });
        // What the user is typing stays as they type it.
        if typed_colour(&self.hex.text()).as_deref() != Some(value) {
            self.hex.set_text(value);
            self.custom.mark("invalid", false);
        }
        value.clone_into(&mut self.now.borrow_mut());
        self.drawing.set(false);
        self.pick.update_property(&[Property::Description(value)]);
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a byte first"
)]
fn hex_of(colour: &gdk::RGBA) -> String {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [red, green, blue] = [colour.red(), colour.green(), colour.blue()].map(byte);
    format!("#{red:02x}{green:02x}{blue:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_comes_back_as_it_was() {
        for hex in ["#5fbf9f", "#000000", "#ffffff", "#0a0b0c"] {
            assert_eq!(hex_of(&colour(hex)), hex);
        }
    }
}
