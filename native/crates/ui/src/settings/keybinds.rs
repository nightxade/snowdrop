//! The page where shortcuts are changed.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::commands::Keybind;
use snowdrop_core::commands::record::{Recorded, record};
use snowdrop_view::settings::keys::{self, Line, Taken};

use super::rows::{Content, Row, Tone, Way};
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::dialogs::confirm::{Ask, Manner, ask};
use crate::icon::{Icon, Shape};
use crate::keep_focus::ANCHOR;
use crate::keys::pressed;
use crate::parts::{icon_button, key_caps, name};
use crate::style::Mark;
use crate::wrap::wrapping;

struct Shortcuts {
    context: Context,
    reset: gtk::Button,
    rows: RefCell<HashMap<String, Rc<Shortcut>>>,
}

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let intro = wrapping("shortcuts-intro");
    let says = wrapping("shortcuts-how");
    let text = |text| gtk::Label::builder().label(text).build();
    says.append(&text("Click a shortcut, then press the new keys. "));
    says.append(&key_caps("Esc"));
    says.append(&text(" cancels, "));
    says.append(&key_caps("Backspace"));
    says.append(&text(" removes it."));
    let reset = button("", Variant::Ghost);
    reset.add_css_class("small");
    let line = gtk::Box::builder().css_classes(["with-icon"]).build();
    line.append(&Icon::new(Shape::RotateCcw, 14));
    line.append(&text("Reset all"));
    reset.set_child(Some(&line));
    name(&reset, "Reset all");
    says.set_hexpand(true);
    intro.append(&says);
    intro.append(&reset);
    page.around(&intro);

    let this = Rc::new(Shortcuts {
        context: context.clone(),
        reset,
        rows: RefCell::default(),
    });
    let mut rows = HashMap::new();
    for group in keys::groups(&context.app) {
        let section = page.section(Some(&group.title));
        for line in &group.lines {
            let shortcut = Shortcut::new(context, &this, line);
            section.add(&shortcut.row);
            rows.insert(line.id.clone(), shortcut);
        }
    }
    this.rows.replace(rows);
    this.draw();
    let with = Rc::downgrade(&this);
    page.hold(context.app.stores.settings.subscribe(move || {
        if let Some(this) = with.upgrade() {
            this.draw();
        }
    }));
    let with = Rc::downgrade(&this);
    this.reset.connect_clicked(move |_| {
        if let Some(this) = with.upgrade() {
            this.ask_to_reset();
        }
    });
    page.hold(this);
    page
}

impl Shortcuts {
    fn draw(&self) {
        let rows = self.rows.borrow();
        for group in keys::groups(&self.context.app) {
            for line in &group.lines {
                if let Some(row) = rows.get(&line.id) {
                    row.draw(line);
                }
            }
        }
        let has_any = !self.context.app.stores.settings.get().keybinds.is_empty();
        self.reset.set_sensitive(has_any);
    }

    fn ask_to_reset(self: &Rc<Self>) {
        let question = Ask {
            title: "Reset all shortcuts?",
            body: "Every shortcut you changed or removed goes back to its default.",
            confirm: "Reset all",
            busy: "Working…",
            manner: Manner::Danger,
        };
        let this = Rc::downgrade(self);
        ask(&self.context, &question, move || {
            if let Some(this) = this.upgrade() {
                for row in this.rows.borrow().values() {
                    row.problem.take();
                }
                let settings = &this.context.app.stores.settings;
                settings.update(snowdrop_core::stores::settings::Settings::reset_keybinds);
            }
            Box::pin(std::future::ready(Ok(())))
        });
    }

    /// Only one shortcut at a time asks whether to take the keys of another.
    fn forget_questions(&self) {
        for row in self.rows.borrow().values() {
            row.asks.take();
        }
    }
}

struct Shortcut {
    context: Context,
    page: Weak<Shortcuts>,
    id: String,
    title: String,
    row: Row,
    recorder: gtk::Button,
    is_recording: Cell<bool>,
    reset: gtk::Button,
    line: RefCell<Option<Line>>,
    /// Why the keys that were pressed last will not do.
    problem: Cell<Option<&'static str>>,
    /// The keys that were pressed, and who has them.
    asks: RefCell<Option<Taken>>,
    question: gtk::Box,
}

impl Shortcut {
    fn new(context: &Context, page: &Rc<Shortcuts>, line: &Line) -> Rc<Self> {
        let recorder = gtk::Button::builder()
            .css_classes(["key-recorder", ANCHOR])
            .build();
        let reset = icon_button(
            Shape::RotateCcw,
            &format!("Reset {} to default", line.title),
            "small",
        );
        reset.set_valign(gtk::Align::Center);
        let slot = gtk::Box::builder().css_classes(["recorder-reset"]).build();
        slot.append(&reset);
        let controls = gtk::Box::builder().css_classes(["recorder-line"]).build();
        controls.append(&recorder);
        controls.append(&slot);
        let id = format!("keybind.{}", line.id);
        let row = Row::called(context, &id, &line.title, Way::Beside).with(&controls);
        let question = wrapping("shortcut-question");
        question.set_accessible_role(gtk::AccessibleRole::Group);
        name(&question, "Shortcut already in use");
        question.set_visible(false);
        row.add(&question);
        let this = Rc::new(Self {
            context: context.clone(),
            page: Rc::downgrade(page),
            id: line.id.clone(),
            title: line.title.clone(),
            row,
            recorder,
            is_recording: Cell::default(),
            reset,
            line: RefCell::default(),
            problem: Cell::default(),
            asks: RefCell::default(),
            question,
        });
        this.listen();
        this
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        self.recorder.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.record(true);
            }
        });
        let with = Rc::downgrade(self);
        self.recorder.connect_has_focus_notify(move |recorder| {
            if let Some(this) = with.upgrade().filter(|_| !recorder.has_focus()) {
                this.record(false);
            }
        });
        let keys = gtk::EventControllerKey::new();
        // Before the button takes Enter and Space.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let with = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, code, held| {
            let this = with.upgrade().filter(|this| this.is_recording.get());
            this.map_or(glib::Propagation::Proceed, |this| {
                this.press(key, code, held)
            })
        });
        self.recorder.add_controller(keys);
        let with = Rc::downgrade(self);
        self.reset.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                let settings = &this.context.app.stores.settings;
                settings.update(|settings| settings.set_keybind(&this.id, None));
            }
        });
    }

    fn press(&self, key: gdk::Key, code: u32, held: gdk::ModifierType) -> glib::Propagation {
        let press = pressed(&self.recorder, (key, code, held));
        let Some(recorded) = record(&press) else {
            return glib::Propagation::Stop;
        };
        self.record(false);
        match recorded {
            // Tab goes on to the next.
            Recorded::Cancel if press.key == "Tab" => return glib::Propagation::Proceed,
            Recorded::Cancel => {}
            Recorded::Unbind => self.take(""),
            Recorded::Set(keys) => self.take(&keys),
        }
        glib::Propagation::Stop
    }

    fn take(&self, keys: &str) {
        let app = &self.context.app;
        if let Some(page) = self.page.upgrade() {
            page.forget_questions();
        }
        self.problem.set(None);
        match keys::choose(app, &self.id, keys) {
            Ok(()) => {}
            Err(keys::Refused::Problem(why)) => self.problem.set(Some(why)),
            Err(keys::Refused::Taken(taken)) => drop(self.asks.replace(Some(taken))),
        }
        if let Some(page) = self.page.upgrade() {
            page.draw();
        }
        if self.question.get_visible() {
            // The answer that does it is first.
            self.question.child_focus(gtk::DirectionType::TabForward);
        }
    }

    fn record(&self, on: bool) {
        if self.is_recording.replace(on) != on {
            let line = self.line.borrow();
            self.draw_recorder(line.as_ref().and_then(|line| line.keys.as_ref()));
        }
    }

    fn draw(&self, line: &Line) {
        self.row.say(&line.about);
        self.draw_recorder(line.keys.as_ref());
        self.reset.set_visible(line.is_changed);
        let asks = self.asks.borrow();
        self.draw_question(asks.as_ref());
        let why = self.problem.get().map(str::to_owned);
        let why = why.or_else(|| line.clash.clone());
        let why = why.filter(|_| asks.is_none());
        let shape = Shape::TriangleAlert;
        self.row.note_with(shape, Tone::Warning, why.as_deref());
        drop(asks);
        self.line.replace(Some(line.clone()));
    }

    fn draw_recorder(&self, keys: Option<&Keybind>) {
        let on = self.is_recording.get();
        self.recorder.mark("recording", on);
        let shown = |class: &str, text: &str| {
            let label = gtk::Label::builder().css_classes([class]).label(text);
            label.build().upcast::<gtk::Widget>()
        };
        let label = keys.map(Keybind::label);
        let (child, state) = if on {
            let state = "press the new shortcut, Escape to cancel, Backspace to clear";
            (shown("recorder-listens", "Press keys…"), state.to_owned())
        } else {
            let state = label.as_deref().unwrap_or("not set");
            let child = label.as_deref().map_or_else(
                || shown("recorder-unset", "Not set"),
                |label| {
                    let caps = key_caps(label);
                    caps.set_halign(gtk::Align::Center);
                    caps.upcast()
                },
            );
            (child, format!("{state}. Activate to change."))
        };
        self.recorder.set_child(Some(&child));
        name(
            &self.recorder,
            &format!("Shortcut for {}: {state}", self.title),
        );
    }

    fn draw_question(&self, taken: Option<&Taken>) {
        self.question.set_visible(taken.is_some());
        while let Some(child) = self.question.first_child() {
            self.question.remove(&child);
        }
        let Some(taken) = taken else { return };
        self.question.append(&Icon::new(Shape::TriangleAlert, 14));
        self.question.append(&key_caps(&taken.label));
        let says = gtk::Label::builder()
            .label(format!("is used by {}. Move it here?", taken.by))
            .css_classes(["shortcut-asks"])
            .build();
        self.question.append(&says);
        let yes = button("Reassign", Variant::Primary);
        let no = button("Cancel", Variant::Ghost);
        for (button, takes) in [(&yes, true), (&no, false)] {
            button.add_css_class("small");
            let page = self.page.clone();
            let id = self.id.clone();
            button.connect_clicked(move |_| {
                // The button goes with the answer.
                let (page, id) = (page.clone(), id.clone());
                glib::idle_add_local_once(move || {
                    if let Some(page) = page.upgrade() {
                        page.answer(&id, takes);
                    }
                });
            });
            self.question.append(button);
        }
    }
}

impl Shortcuts {
    fn answer(&self, id: &str, is_yes: bool) {
        let row = self.rows.borrow().get(id).cloned();
        let Some(row) = row else { return };
        let taken = row.asks.take();
        if let Some(taken) = taken.filter(|_| is_yes) {
            keys::reassign(&self.context.app, id, &taken);
        }
        self.draw();
        row.recorder.grab_focus();
    }
}
