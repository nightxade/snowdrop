//! The settings of one plugin, in a dialog. Each takes effect at once.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::records::Json;
use snowdrop_plugins::{Kind, Own, Plugin, Setting, Value};
use snowdrop_view::settings::plugins::{has_settings, is_customised, reset};

use super::keep_focus;
use super::rows::{Row, Way};
use super::slider::Slider;
use crate::context::Context;
use crate::controls::{Line, Segments, Switch, Variant, button};
use crate::dialogs::confirm::{Ask, Manner, ask};
use crate::icon::{Icon, Shape};
use crate::modal::{Dialog, Frame, Size};
use crate::parts::name;
use crate::select::Select;

/// So many choices fit side by side.
const FEW: usize = 3;

type Draw = Box<dyn Fn(&Value)>;

pub struct PluginSettings {
    frame: Frame,
    first: RefCell<Option<gtk::Widget>>,
    done: gtk::Button,
    watching: RefCell<Vec<Subscription>>,
}

impl PluginSettings {
    pub fn new(context: &Context, plugin: &'static Plugin) -> Rc<Self> {
        let frame = Frame::new(Size::Large, gtk::AccessibleRole::Dialog);
        frame.say(plugin.name, Some("Changes apply immediately."));
        let back = button("", Variant::Ghost);
        let line = gtk::Box::builder().css_classes(["with-icon"]).build();
        line.append(&Icon::new(Shape::RotateCcw, 16));
        line.append(&gtk::Label::new(Some("Reset to defaults")));
        back.set_child(Some(&line));
        name(&back, "Reset to defaults");
        let done = button("Done", Variant::Primary);
        frame.end_with(&[&back, &done]);
        let with = context.clone();
        done.connect_clicked(move |_| with.over.close());
        let with = context.clone();
        back.connect_clicked(move |_| ask_to_reset(&with, plugin));

        let this = Rc::new(Self {
            frame,
            first: RefCell::default(),
            done,
            watching: RefCell::default(),
        });
        let own = Own {
            plugin: plugin.id,
            all: plugin.settings,
            store: context.app.stores.settings.clone(),
        };
        if !has_settings(plugin) {
            let none = gtk::Label::new(Some("This plugin has no settings."));
            this.frame.body.append(&none);
        }
        for setting in plugin.settings.iter().filter(|one| !one.is_hidden) {
            this.add(context, &own, setting);
        }
        let customised = context.app.stores.settings.watch(
            |settings| is_customised(plugin, settings),
            move |&customised| back.set_sensitive(customised),
        );
        this.watching.borrow_mut().push(customised);
        this
    }

    fn add(&self, context: &Context, own: &Own, setting: &'static Setting) {
        let id = format!("plugin.{}.{}", own.plugin, setting.key);
        let is_text = matches!(setting.kind, Kind::Text { .. });
        let way = if is_text { Way::Below } else { Way::Beside };
        let row = Row::called(context, &id, setting.label, way).about(setting.description);
        let set = {
            let own = own.clone();
            Rc::new(move |value: Json| own.set(setting.key, value))
        };
        let (control, draw): (gtk::Widget, Draw) = match setting.kind {
            Kind::Flag(_) => {
                let switch = Switch::alone(setting.label, false);
                switch.on_change(move |on| set(Json::Bool(on)));
                let root = switch.root.clone();
                (
                    root.upcast(),
                    Box::new(move |value| switch.set(*value == Value::Flag(true))),
                )
            }
            Kind::Number {
                least, most, step, ..
            } => {
                let slider = Slider::new((least, most), step, |value| value.to_string());
                name(&slider.scale, setting.label);
                slider.on_change(step, move |value| set(value.into()));
                let root = slider.root.clone();
                let draw = move |value: &Value| {
                    if let Value::Number(number) = value {
                        slider.set(*number);
                    }
                };
                (root.upcast(), Box::new(draw))
            }
            Kind::Choice { options, .. } if options.len() <= FEW => {
                let first = options.first().map_or("", |(value, _)| value);
                let segments = Segments::new(setting.label, options, first);
                segments.on_change(move |value| set(value.into()));
                let root = segments.root.clone();
                let draw = move |value: &Value| {
                    if let Value::Choice(value) = value {
                        segments.set(value);
                    }
                };
                (root.upcast(), Box::new(draw))
            }
            Kind::Choice { options, .. } => {
                let select = Select::new(setting.label, "", options);
                select.on_change(move |value| set(value.into()));
                let root = select.root.clone();
                let draw = move |value: &Value| {
                    if let Value::Choice(value) = value {
                        select.set(value);
                    }
                };
                (root.upcast(), Box::new(draw))
            }
            Kind::Text { placeholder, .. } => {
                let line = Line::new(setting.label, placeholder);
                line.on_change(move |text| set(text.into()));
                line.root.set_hexpand(true);
                let root = line.root.clone();
                let draw = move |value: &Value| {
                    if let Value::Text(text) = value {
                        line.set_text(text);
                    }
                };
                (root.upcast(), Box::new(draw))
            }
        };
        let row = row.with(&control);
        self.first.borrow_mut().get_or_insert(control);
        self.frame.body.append(row.root());
        let of = own.clone();
        let watching = own.store.watch(
            move |_| of.get(setting.key),
            move |value| {
                if let Some(value) = value {
                    draw(value);
                }
            },
        );
        self.watching.borrow_mut().push(watching);
    }
}

fn ask_to_reset(context: &Context, plugin: &'static Plugin) {
    let question = Ask {
        title: &format!("Reset {} settings?", plugin.name),
        body: "Every setting you changed here goes back to its default.",
        confirm: "Reset",
        busy: "Working…",
        manner: Manner::Danger,
    };
    let app = Rc::clone(&context.app);
    ask(context, &question, move || {
        reset(&app, plugin);
        Box::pin(std::future::ready(Ok(())))
    });
}

impl Dialog for PluginSettings {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        let first = self.first.borrow().as_ref().and_then(keep_focus::first);
        first.unwrap_or_else(|| self.done.clone().upcast())
    }

    fn refresh(&self) -> bool {
        true
    }
}
