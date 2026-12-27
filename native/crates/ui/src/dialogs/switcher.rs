//! The quick switcher: goes to a chat or a space, or runs a command, by a part of its name.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::stores::ui::Place;
use snowdrop_view::switcher::{FoundChat, Hit, Scope, What};

use crate::context::Context;
use crate::icon::{Icon, Shape};
use crate::layout;
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::navigation;
use crate::palette::{About, Item, Line, Palette, Picture};
use crate::parts::{key_caps, name};
use crate::style::Mark;

pub struct Switcher(Rc<Inner>);

struct Inner {
    context: Context,
    frame: Frame,
    palette: Palette,
    scope: Cell<Scope>,
    chip: gtk::Label,
    glass: Icon,
    prefixes: Vec<(Scope, gtk::Button)>,
    hits: RefCell<Vec<Hit>>,
}

fn key(hit: &Hit) -> String {
    match &hit.what {
        What::Chat(chat) => format!("chat:{}", chat.id),
        What::Space { id, .. } => format!("space:{}", id.as_str()),
        What::Command { id, .. } => format!("command:{id}"),
    }
}

/// "↑ ↓ move"
fn hint(keys: &[&str], does: &str) -> gtk::Box {
    let hint = gtk::Box::builder().css_classes(["switcher-hint"]).build();
    for key in keys {
        hint.append(&key_caps(key));
    }
    hint.append(&gtk::Label::new(Some(does)));
    layout::hide("below-640", &hint);
    hint
}

fn prefix_button(scope: Scope) -> gtk::Button {
    let key = gtk::Label::builder()
        .css_classes(["switcher-prefix-key"])
        .label(scope.prefix())
        .valign(gtk::Align::Center)
        .build();
    let line = gtk::Box::builder().css_classes(["switcher-hint"]).build();
    line.append(&key);
    line.append(&gtk::Label::new(Some(scope.label())));
    let what = scope.label().to_lowercase();
    gtk::Button::builder()
        .css_classes(["switcher-prefix"])
        .child(&line)
        .tooltip_text(format!("Type {} to search {what}", scope.prefix()))
        .build()
}

impl Switcher {
    /// `typed` is what it opens with.
    pub fn new(context: &Context, typed: &str) -> Rc<Self> {
        let inner = Rc::new_cyclic(|this: &Weak<Inner>| {
            let with = this.clone();
            let search = move |_: &str| {
                if let Some(this) = with.upgrade() {
                    this.typed();
                }
            };
            let with = this.clone();
            let pick = move |key: &str| {
                if let Some(this) = with.upgrade() {
                    this.pick(key);
                }
            };
            let labels = ["Quick switcher", "", "Results"];
            let palette = Palette::new(context, labels, search, pick);
            let chip = gtk::Label::builder()
                .css_classes(["switcher-scope"])
                .valign(gtk::Align::Center)
                .build();
            let glass = Icon::new(Shape::Search, 18);
            palette.lead_with(&[glass.upcast_ref(), chip.upcast_ref()]);

            let frame = Frame::of_list(Size::Huge);
            frame.say("Quick switcher", None);
            frame.hide_header();
            frame.body.append(&palette.root);
            frame.show_footer(true);
            frame.footer.add_css_class("switcher-footer");
            for hint in [
                hint(&["↑", "↓"], "move"),
                hint(&["Enter"], "open"),
                hint(&["Esc"], "close"),
            ] {
                frame.footer.append(&hint);
            }
            let scopes = gtk::Box::builder()
                .css_classes(["switcher-prefixes"])
                .accessible_role(gtk::AccessibleRole::Group)
                .hexpand(true)
                .halign(gtk::Align::End)
                .build();
            name(&scopes, "Search scopes");
            let prefixes = Scope::NARROW.map(|scope| (scope, prefix_button(scope)));
            for (_, button) in &prefixes {
                scopes.append(button);
            }
            frame.footer.append(&scopes);
            Inner {
                context: context.clone(),
                frame,
                palette,
                scope: Cell::default(),
                chip,
                glass,
                prefixes: prefixes.into(),
                hits: RefCell::default(),
            }
        });
        inner.listen();
        let (scope, text) = Scope::of(typed);
        inner.look_in(scope, text);
        Rc::new(Self(inner))
    }
}

impl Dialog for Switcher {
    fn frame(&self) -> &Frame {
        &self.0.frame
    }

    fn first(&self) -> gtk::Widget {
        self.0.palette.text.clone().upcast()
    }

    fn refresh(&self) -> bool {
        self.0.draw(false);
        true
    }
}

impl Inner {
    fn listen(self: &Rc<Self>) {
        for (scope, button) in &self.prefixes {
            let (this, scope) = (Rc::downgrade(self), *scope);
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    let text = this.palette.query();
                    this.look_in(scope, &text);
                    this.palette.text.grab_focus_without_selecting();
                }
            });
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        // With nothing left to delete it is the scope that goes.
        keys.connect_key_pressed(move |_, key, _, _| {
            let this = this.upgrade().filter(|this| {
                let is_narrow = this.scope.get() != Scope::All;
                key == gdk::Key::BackSpace
                    && is_narrow
                    && this.palette.query().is_empty()
                    && !this.palette.is_composing()
            });
            if let Some(this) = &this {
                this.look_in(Scope::All, "");
            }
            this.is_some().into()
        });
        self.palette.text.add_controller(keys);
    }

    /// Looks for `text` in `scope`, as if that had been typed.
    fn look_in(&self, scope: Scope, text: &str) {
        self.scope.set(scope);
        let field = &self.palette.text;
        if field.text() == text {
            self.draw(true);
        } else {
            // This draws it.
            field.set_text(text);
            field.set_position(-1);
        }
    }

    fn typed(&self) {
        if self.scope.get() == Scope::All {
            let typed = self.palette.query();
            let (scope, text) = Scope::of(&typed);
            if scope != Scope::All {
                self.look_in(scope, text);
                return;
            }
        }
        self.draw(true);
    }

    fn draw(&self, afresh: bool) {
        let context = &self.context;
        let scope = self.scope.get();
        let is_narrow = scope != Scope::All;
        self.glass.set_visible(!is_narrow);
        self.chip.set_visible(is_narrow);
        self.chip.set_text(scope.label());
        let example = if is_narrow {
            format!("Search {}", scope.label().to_lowercase())
        } else {
            "Where would you like to go?".to_owned()
        };
        self.palette.text.set_placeholder_text(Some(&example));
        for (of, button) in &self.prefixes {
            button.mark("active", *of == scope);
        }

        let query = self.palette.query();
        let text = query.trim();
        let places = context.overview.places(&context.app.commands);
        let sections = places.search_in(scope, text, &context.order);
        let nothing = if text.is_empty() {
            "Nothing here yet.".to_owned()
        } else {
            format!("Nothing matches “{text}”.")
        };
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        for section in sections {
            lines.push(Line::Heading(section.heading));
            for hit in section.hits {
                lines.extend(self.item(&hit).map(Line::Item));
                hits.push(hit);
            }
        }
        self.hits.replace(hits);
        self.palette.show(lines, &nothing, afresh);
    }

    /// `None` for a chat that went just now.
    fn item(&self, hit: &Hit) -> Option<Item> {
        let (picture, about) = match &hit.what {
            What::Chat(chat) => {
                let face = self.context.overview.row(&chat.id)?.face;
                (Picture::Face(face), about_chat(chat))
            }
            What::Space {
                emoji, hue, marks, ..
            } => {
                let face = emoji.clone().unwrap_or_else(|| {
                    let initials = snowdrop_domain::color::initials_for(&hit.title);
                    initials.chars().take(2).collect()
                });
                let about = About {
                    words: vec!["Space".to_owned()],
                    marks: *marks,
                    ..About::default()
                };
                (Picture::Space { face, hue: *hue }, about)
            }
            What::Command { id, category } => {
                let settings = self.context.app.stores.settings.get();
                let keys = self.context.app.commands.shortcut(id, &settings.keybinds);
                let about = About {
                    words: category.iter().cloned().collect(),
                    keys: keys.map(|keys| keys.label()),
                    ..About::default()
                };
                (Picture::Command, about)
            }
        };
        Some(Item {
            key: key(hit),
            title: hit.title.clone(),
            marks: hit.marks.clone(),
            about,
            picture,
            ticked: None,
        })
    }

    fn pick(&self, picked: &str) {
        let hit = {
            let hits = self.hits.borrow();
            hits.iter().find(|hit| key(hit) == picked).cloned()
        };
        let Some(hit) = hit else { return };
        let context = &self.context;
        // First: a command may open a dialog of its own.
        dismiss(context);
        match hit.what {
            What::Chat(chat) => {
                let place = chat.space.map_or(Place::Home, |(id, _)| Place::Space(id));
                navigation::go_to_chat(context, place, &chat.id);
                context.picked();
            }
            What::Space { id, .. } => {
                let ui = &context.app.stores.ui;
                ui.update(|ui| ui.select_place(Place::Space(id)));
                context.left.forget();
                context.overview.catch_up();
                context.rail.focus_open();
            }
            What::Command { id, .. } => {
                // Not from inside the click or the key that chose it.
                let context = context.clone();
                glib::idle_add_local_once(move || context.execute(&id));
            }
        }
    }
}

fn about_chat(chat: &FoundChat) -> About {
    use snowdrop_domain::ids::ConversationKind;
    let place = match (&chat.space, chat.kind) {
        (_, ConversationKind::Direct) => "Direct message",
        (Some((_, name)), ConversationKind::Group) => name,
        (None, ConversationKind::Group) => "Home",
    };
    let archived = chat.archived.then_some("Archived");
    let words = archived.into_iter().chain([place]);
    About {
        words: words.map(str::to_owned).collect(),
        muted: chat.muted,
        marks: chat.marks,
        keys: None,
    }
}
