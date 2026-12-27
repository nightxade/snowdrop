//! The user's own emoji in the picker: to write with, to add to, and to take from.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::accessible::State;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, pango};
use snowdrop_core::Subscription;
use snowdrop_core::stores::custom_emoji::{
    CUSTOM_EMOJI_NAME_MAX, CUSTOM_EMOJI_TEXT_MAX_LENGTH, CustomEmoji, EmojiBody, image_of,
};
use snowdrop_core::stores::ui::ToastKind;
use snowdrop_pictures::Room;
use snowdrop_view::emoji::Collection;

use crate::context::Context;
use crate::controls::{Segments, Variant, button};
use crate::icon::{Icon, Shape};
use crate::parts::{icon_button, name};
use crate::picking::{Wanted, read_picture};
use crate::picture::{Picture, SPARE};
use crate::style::Mark;
use crate::wrap::wrapping;

const ABOUT: &str =
    "Your collection on this device. An image inserts :name:; a text emoticon inserts its text.";
const EMPTY: &str = "Add an image or text emoticon below to make your first emoji.";
/// The room for a picture, in px of the design.
const SIDE: u32 = 36;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Image,
    Text,
}

pub struct Own {
    pub root: gtk::Stack,
    _inner: Rc<Inner>,
    _watching: Subscription,
}

struct Inner {
    context: Context,
    collection: Collection,
    root: gtk::Stack,
    search: gtk::Text,
    list: gtk::Box,
    items: RefCell<Vec<Item>>,
    /// Why there is nothing in the list.
    nothing: gtk::Label,
    error: gtk::Label,
    kind: Cell<Kind>,
    name: gtk::Text,
    text: gtk::Text,
    add: gtk::Button,
    limits: gtk::Label,
    manage: gtk::Button,
    managing: Cell<bool>,
    /// A picture is on its way into the collection.
    busy: Cell<bool>,
    /// Gets what goes into the text.
    picked: Box<dyn Fn(&str)>,
}

struct Item {
    name: String,
    root: gtk::Box,
    remove: gtk::Button,
    /// It is drawn, and moves, for as long as this is there.
    _picture: Option<Picture>,
}

impl Own {
    pub fn new(context: &Context, picked: impl Fn(&str) + 'static) -> Self {
        let inner = Rc::new(Inner {
            context: context.clone(),
            collection: context.own_emoji.clone(),
            root: gtk::Stack::new(),
            search: input("Find a custom emoji", "Find your emoji"),
            list: wrapping("own-emoji-list"),
            items: RefCell::default(),
            nothing: note("hint", ""),
            error: note("own-emoji-error", ""),
            kind: Cell::new(Kind::Image),
            name: input("Custom emoji name", "emoji_name"),
            text: input("Emoticon text", r"¯\_(ツ)_/¯"),
            add: button("", Variant::Primary),
            limits: note("hint", ""),
            manage: button("Manage", Variant::Ghost),
            managing: Cell::default(),
            busy: Cell::default(),
            picked: Box::new(picked),
        });
        inner.search.hook("own-emoji-search");
        inner.name.hook("own-emoji-name");
        inner.text.hook("own-emoji-text");
        inner.add.hook("own-emoji-add");
        inner.manage.hook("own-emoji-manage");
        inner.lay_out();
        inner.listen();
        inner.draw_form();
        let local = &context.app.stores.local;
        let this = Rc::downgrade(&inner);
        let watching = local.watch(
            |local| Rc::clone(local.custom_emoji()),
            move |all| {
                if let Some(this) = this.upgrade() {
                    this.fill(all);
                }
            },
        );
        Self {
            root: inner.root.clone(),
            _inner: inner,
            _watching: watching,
        }
    }
}

impl Inner {
    fn lay_out(self: &Rc<Self>) {
        let page = vertical("own-emoji");
        page.set_accessible_role(gtk::AccessibleRole::Group);
        name(&page, "My emoji");
        page.append(&note("hint", ABOUT));
        page.append(&self.search);
        let inside = vertical("own-emoji-inside");
        inside.append(&self.nothing);
        inside.append(&self.list);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&inside)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        page.append(&scroller);
        self.error.set_accessible_role(gtk::AccessibleRole::Alert);
        page.append(&self.error);

        let form = vertical("own-emoji-form");
        let this = Rc::downgrade(self);
        let kinds = [(Kind::Image, "Image"), (Kind::Text, "Text")];
        let kinds = Segments::new("Emoji kind", &kinds, Kind::Image);
        kinds.on_change(move |kind| {
            if let Some(this) = this.upgrade() {
                this.kind.set(kind);
                this.say(None);
                this.draw_form();
            }
        });
        kinds.root.set_halign(gtk::Align::Start);
        form.append(&kinds.root);
        self.name
            .set_max_length(i32::try_from(CUSTOM_EMOJI_NAME_MAX).unwrap_or(0));
        self.text
            .set_max_length(i32::try_from(CUSTOM_EMOJI_TEXT_MAX_LENGTH).unwrap_or(0));
        self.add.add_css_class("small");
        let line = gtk::Box::builder().css_classes(["own-emoji-line"]).build();
        line.append(&self.name);
        line.append(&self.add);
        form.append(&line);
        form.append(&self.text);
        page.append(&form);

        let foot = gtk::Box::builder().css_classes(["own-emoji-line"]).build();
        self.limits.set_hexpand(true);
        self.manage.add_css_class("small");
        self.manage.set_valign(gtk::Align::Center);
        foot.append(&self.limits);
        foot.append(&self.manage);
        page.append(&foot);
        self.root.add_named(&page, Some("all"));
    }

    fn listen(self: &Rc<Self>) {
        let on = |act: fn(&Rc<Self>)| {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade() {
                    act(&this);
                }
            }
        };
        let find = on(|this| this.draw_list());
        self.search.connect_text_notify(move |_| find());
        in_lowercase(&self.name, on(|this| this.draw_form()));
        let written = on(|this| this.draw_form());
        self.text.connect_text_notify(move |_| written());
        let add = on(Self::add);
        self.add.connect_clicked(move |_| add());
        let manage = on(|this| {
            this.managing.set(!this.managing.get());
            this.draw_list();
        });
        self.manage.connect_clicked(move |_| manage());
    }

    // The collection

    fn fill(self: &Rc<Self>, all: &[CustomEmoji]) {
        while let Some(item) = self.list.first_child() {
            self.list.remove(&item);
        }
        let items = all.iter().map(|emoji| self.item(emoji));
        let items: Vec<_> = items.inspect(|item| self.list.append(&item.root)).collect();
        self.items.replace(items);
        if all.is_empty() {
            self.managing.set(false);
        }
        self.draw_list();
    }

    fn item(self: &Rc<Self>, emoji: &CustomEmoji) -> Item {
        let token = format!(":{}:", emoji.name());
        let insert = gtk::Button::builder()
            .css_classes(["own-emoji-one"])
            .build();
        let mut drawn = None;
        let writes = match emoji.body() {
            EmojiBody::Image(url) => {
                let picture = Picture::new(gtk::ContentFit::Contain);
                if let Some(media) = image_of(url) {
                    picture.show(media, self.room(), |_| {});
                }
                insert.set_child(Some(&picture.placed("own-emoji-picture")));
                drawn = Some(picture);
                insert.set_tooltip_text(Some(&token));
                name(&insert, &format!("Insert {token}"));
                format!("{token} ")
            }
            EmojiBody::Text(text) => {
                let label = crate::parts::line("own-emoji-text");
                label.set_text(text);
                label.set_xalign(0.5);
                insert.set_child(Some(&label));
                insert.set_tooltip_text(Some(&format!("{text} ({token})")));
                name(&insert, &format!("Insert {text}"));
                format!("{text} ")
            }
        };
        let this = Rc::downgrade(self);
        insert.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                (this.picked)(&writes);
            }
        });
        let remove = icon_button(Shape::Trash, &format!("Remove {token}"), "own-emoji-remove");
        remove.set_child(Some(&Icon::new(Shape::Trash, 16)));
        let (this, emoji) = (Rc::downgrade(self), emoji.name().to_owned());
        let asked = emoji.clone();
        remove.connect_clicked(move |button| {
            if let Some(this) = this.upgrade() {
                this.ask(&asked, button);
            }
        });
        let root = gtk::Box::builder().css_classes(["own-emoji-item"]).build();
        root.append(&insert);
        root.append(&remove);
        Item {
            name: emoji,
            root,
            remove,
            _picture: drawn,
        }
    }

    fn room(&self) -> Room {
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        Room::Within(SIDE * screen, SIDE * screen)
    }

    fn draw_list(&self) {
        let found = self.collection.found(&self.search.text());
        let items = self.items.borrow();
        for item in &*items {
            item.root
                .set_visible(found.iter().any(|emoji| emoji.name() == item.name));
            item.remove.set_visible(self.managing.get());
        }
        self.nothing.set_visible(found.is_empty());
        self.nothing.set_text(if items.is_empty() {
            EMPTY
        } else {
            "No matching emoji."
        });
        self.manage.set_visible(!items.is_empty());
        let says = if self.managing.get() {
            "Done"
        } else {
            "Manage"
        };
        self.manage.set_label(says);
    }

    // Adding one

    fn draw_form(&self) {
        let busy = self.busy.get();
        let named = !self.name.text().is_empty();
        let (label, ready, limits) = match self.kind.get() {
            Kind::Image => (
                if busy { "Adding…" } else { "Add image" },
                named && !busy,
                "Up to 256 KB and 1024 × 1024 pixels".to_owned(),
            ),
            Kind::Text => (
                "Add text",
                named && !busy && !self.text.text().trim().is_empty(),
                format!("Up to {CUSTOM_EMOJI_TEXT_MAX_LENGTH} characters, no line breaks"),
            ),
        };
        self.add.set_label(label);
        self.limits.set_text(&limits);
        self.text.set_visible(self.kind.get() == Kind::Text);
        self.name.set_sensitive(!busy);
        // An insensitive button would take the focus with it.
        if !ready && self.add.is_focus() {
            self.name.grab_focus();
        }
        self.add.set_sensitive(ready);
    }

    fn say(&self, error: Option<&str>) {
        self.error.set_text(error.unwrap_or_default());
        self.error.set_visible(error.is_some());
        if let Some(error) = error {
            let priority = gtk::AccessibleAnnouncementPriority::High;
            self.error.announce(error, priority);
        }
    }

    fn add(self: &Rc<Self>) {
        self.say(None);
        match self.kind.get() {
            Kind::Text => {
                let added = self
                    .collection
                    .save_text(&self.name.text(), &self.text.text());
                if added.is_ok() {
                    self.text.set_text("");
                }
                self.added(added);
            }
            Kind::Image => self.choose_picture(),
        }
    }

    fn choose_picture(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let begun = this.clone();
        choose_picture(
            &self.context,
            &self.add,
            &self.name.text(),
            move || {
                if let Some(this) = begun.upgrade() {
                    this.busy.set(true);
                    this.draw_form();
                }
            },
            move |added| {
                let this = this.upgrade();
                if let Some(this) = &this {
                    this.busy.set(false);
                    this.added(added.map_err(ToOwned::to_owned));
                }
                this.is_some()
            },
        );
    }

    fn added(&self, added: Result<(), String>) {
        match added {
            Ok(()) => self.name.set_text(""),
            Err(why) => self.say(Some(&why)),
        }
        self.draw_form();
    }

    // Taking one out

    /// In the place of the list: a dialog of the window would be behind the picker.
    fn ask(self: &Rc<Self>, emoji: &str, from: &gtk::Button) {
        let question = vertical("own-emoji-question");
        question.set_accessible_role(gtk::AccessibleRole::AlertDialog);
        question.set_valign(gtk::Align::Center);
        let title = format!("Remove :{emoji}:?");
        name(&question, &title);
        question.append(&note("own-emoji-title", &title));
        question.append(&note(
            "hint",
            "It leaves your collection on this device. Messages you already sent keep it.",
        ));
        let cancel = button("Cancel", Variant::Ghost);
        let remove = button("Remove", Variant::Danger);
        let line = gtk::Box::builder()
            .css_classes(["own-emoji-answers"])
            .halign(gtk::Align::End)
            .build();
        line.append(&cancel);
        line.append(&remove);
        question.append(&line);

        let back = {
            let (this, question, from) =
                (Rc::downgrade(self), question.downgrade(), from.downgrade());
            move |removed: Option<&str>| {
                let (Some(this), Some(question)) = (this.upgrade(), question.upgrade()) else {
                    return;
                };
                this.root.set_visible_child_name("all");
                if let Some(emoji) = removed {
                    this.collection.remove(emoji);
                }
                let from = from.upgrade().filter(WidgetExt::is_mapped);
                if !from.is_some_and(|from| from.grab_focus()) {
                    this.search.grab_focus();
                }
                // Not while its own button is still being clicked.
                glib::idle_add_local_once(move || this.root.remove(&question));
            }
        };
        let answer = back.clone();
        cancel.connect_clicked(move |_| answer(None));
        let (answer, emoji) = (back.clone(), emoji.to_owned());
        remove.connect_clicked(move |_| answer(Some(&emoji)));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_escape = key == gdk::Key::Escape;
            if is_escape {
                back(None);
            }
            is_escape.into()
        });
        question.add_controller(keys);
        self.root.add_child(&question);
        self.root.set_visible_child(&question);
        cancel.grab_focus();
    }
}

/// Emoji have no capitals in their names: what is typed into `name` loses them.
pub fn in_lowercase(name: &gtk::Text, changed: impl Fn() + 'static) {
    name.connect_text_notify(move |name| {
        let typed = name.text();
        let lower = typed.to_lowercase();
        if lower == typed.as_str() {
            changed();
        } else {
            let at = name.position();
            name.set_text(&lower);
            name.set_position(at);
        }
    });
}

/// Has the user choose a picture and adds it as `emoji`. `begun` hears that there is one, and
/// `added` what became of it, unless it says that nobody is there to hear: then a toast does.
pub fn choose_picture(
    context: &Context,
    from: &impl IsA<gtk::Widget>,
    emoji: &str,
    begun: impl Fn() + 'static,
    added: impl Fn(Result<(), &str>) -> bool + 'static,
) {
    let Some(window) = from.root().and_downcast::<gtk::Window>() else {
        return;
    };
    let (with, emoji) = (context.clone(), emoji.to_owned());
    let chosen = move |files: Vec<gio::File>| {
        let Some(file) = files.into_iter().next() else {
            return;
        };
        begun();
        glib::spawn_future_local(async move {
            let done = match read_picture(file).await {
                Ok(picture) => with.own_emoji.add_image(&emoji, picture).await,
                Err(why) => Err(why),
            };
            // The system's dialog can close what it was opened from.
            if added(done.as_ref().copied().map_err(String::as_str)) {
                return;
            }
            match done {
                Ok(()) => {
                    let toast = format!("Added :{emoji}: to your emoji.");
                    with.app.tell(ToastKind::Success, toast);
                }
                Err(why) => with.app.tell(ToastKind::Error, why),
            }
        });
    };
    (context.choose_files)(&window, Wanted::Picture, Box::new(chosen));
}

/// The two of the picker. `picked` is told which one the user went to.
pub fn modes(changed: impl Fn(bool) + 'static) -> gtk::Box {
    let root = gtk::Box::builder()
        .css_classes(["emoji-modes"])
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    name(&root, "Emoji collection");
    let both = ["Emoji", "My emoji"].map(|label| {
        let mode = button(label, Variant::Ghost);
        mode.add_css_class("small");
        mode.set_accessible_role(gtk::AccessibleRole::ToggleButton);
        root.append(&mode);
        mode
    });
    let draw = |both: &[gtk::Button; 2], own: bool| {
        for (mode, on) in both.iter().zip([!own, own]) {
            mode.mark("active", on);
            let on = if on {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            };
            mode.update_state(&[State::Pressed(on)]);
        }
    };
    draw(&both, false);
    let changed = Rc::new(changed);
    for (at, mode) in both.iter().enumerate() {
        let weak = both.each_ref().map(gtk::Button::downgrade);
        let changed = Rc::clone(&changed);
        mode.connect_clicked(move |_| {
            if let [Some(all), Some(own)] = weak.each_ref().map(glib::WeakRef::upgrade) {
                draw(&[all, own], at == 1);
            }
            changed(at == 1);
        });
    }
    root
}

fn vertical(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

fn input(label: &str, example: &str) -> gtk::Text {
    let input = gtk::Text::builder()
        .css_classes(["own-emoji-input"])
        .placeholder_text(example)
        .hexpand(true)
        .build();
    name(&input, label);
    input
}

pub(super) fn note(class: &str, says: &str) -> gtk::Label {
    let note = gtk::Label::builder()
        .label(says)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        // It fills what there is, and asks for no more.
        .max_width_chars(1)
        .hexpand(true)
        .xalign(0.0)
        .build();
    if !class.is_empty() {
        note.add_css_class(class);
    }
    note
}
