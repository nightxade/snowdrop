//! The page with the user's own emoji: adding to them, and taking from them.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::stores::custom_emoji::{
    CUSTOM_EMOJI_NAME_MAX, CUSTOM_EMOJI_TEXT_MAX_LENGTH, CustomEmoji, EmojiBody, LIBRARY_MAX,
    image_of,
};
use snowdrop_pictures::Room;

use super::rows::{Content, Row, Section, Tone, Way};
use crate::context::Context;
use crate::controls::{Segments, Variant, button, text_field};
use crate::dialogs::confirm::{Ask, Manner, ask};
use crate::emoji::own::{choose_picture, in_lowercase};
use crate::icon::{Icon, Shape};
use crate::parts::{icon_button, line};
use crate::picture::{Picture, SPARE};
use crate::wrap::wrapping;

/// The room for a picture, in px of the design.
const SIDE: u32 = 44;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Image,
    Text,
}

/// What a new one is made with.
struct Form {
    context: Context,
    kind: Cell<Kind>,
    name: gtk::Text,
    text: gtk::Text,
    image: Row,
    words: Row,
    preview: gtk::Label,
    choose: gtk::Button,
    add: gtk::Button,
    busy: Cell<bool>,
}

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let section = page.section(Some("Add an emoji"));
    section.say("Type :name: in the composer, or pick it from the emoji picker's “My emoji” tab.");
    page.hold(Form::new(context, &section));
    let section = page.section(Some("Your collection"));
    let row = Row::new(context, "customEmoji.collection", Way::Below).wordless();
    let grid = wrapping("emoji-tiles");
    row.add(&grid);
    section.add(&row);
    let with = context.clone();
    let local = &context.app.stores.local;
    // What moves in a picture does so for as long as this is there.
    let pictures: RefCell<Vec<Picture>> = RefCell::default();
    page.hold(local.watch(
        |local| Rc::clone(local.custom_emoji()),
        move |all| {
            section.say(&if all.is_empty() {
                "No custom emoji yet — add one above.".to_owned()
            } else {
                format!("{} of {LIBRARY_MAX} used.", all.len())
            });
            grid.set_visible(!all.is_empty());
            while let Some(gone) = grid.first_child() {
                grid.remove(&gone);
            }
            pictures.replace(
                all.iter()
                    .filter_map(|one| tile(&with, &grid, one))
                    .collect(),
            );
        },
    ));
    page
}

/// Puts one into the grid. Gives its picture, if it is one.
fn tile(context: &Context, grid: &gtk::Box, emoji: &CustomEmoji) -> Option<Picture> {
    let token = format!(":{}:", emoji.name());
    let tile = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["emoji-tile"])
        .build();
    let mut drawn = None;
    match emoji.body() {
        EmojiBody::Image(url) => {
            let picture = Picture::new(gtk::ContentFit::Contain);
            if let Some(media) = image_of(url) {
                let side = SIDE * u32::try_from(grid.scale_factor()).unwrap_or(1) * SPARE;
                picture.show(media, Room::Within(side, side), |_| {});
            }
            let place = picture.placed("emoji-tile-picture");
            place.set_halign(gtk::Align::Center);
            tile.append(&place);
            drawn = Some(picture);
        }
        EmojiBody::Text(text) => {
            let shown = line("emoji-tile-text");
            shown.set_text(text);
            shown.set_xalign(0.5);
            shown.set_max_width_chars(28);
            shown.set_tooltip_text(Some(text));
            tile.append(&shown);
        }
    }
    let called = line("emoji-tile-name");
    called.set_text(&token);
    called.set_xalign(0.5);
    called.set_max_width_chars(28);
    tile.append(&called);
    let remove = icon_button(
        Shape::Trash,
        &format!("Remove {token}"),
        "emoji-tile-remove",
    );
    remove.set_child(Some(&Icon::new(Shape::Trash, 16)));
    remove.set_halign(gtk::Align::Center);
    let (with, name) = (context.clone(), emoji.name().to_owned());
    remove.connect_clicked(move |_| ask_to_remove(&with, &name));
    tile.append(&remove);
    grid.append(&tile);
    drawn
}

fn ask_to_remove(context: &Context, name: &str) {
    let title = format!("Remove :{name}:?");
    let question = Ask {
        title: &title,
        body: "It leaves your collection on this device. Messages you already sent keep it.",
        confirm: "Remove",
        busy: "Remove",
        manner: Manner::Danger,
    };
    let (all, name) = (context.own_emoji.clone(), name.to_owned());
    ask(context, &question, move || {
        all.remove(&name);
        Box::pin(std::future::ready(Ok(())))
    });
}

impl Form {
    fn new(context: &Context, section: &Section) -> Rc<Self> {
        let kinds = Segments::new(
            "",
            &[(Kind::Image, "Image"), (Kind::Text, "Text")],
            Kind::Image,
        );
        section.add(&Row::new(context, "customEmoji.kind", Way::Beside).with(&kinds.root));
        let (field, name) = text_field("Name", "emoji_name", CUSTOM_EMOJI_NAME_MAX);
        field.add_css_class("emoji-input");
        let row = Row::new(context, "customEmoji.name", Way::Beside)
            .about("1–32 lowercase letters, numbers, +, - or _.")
            .with(&field);
        section.add(&row);
        let choose = button("", Variant::Secondary);
        let image = Row::new(context, "customEmoji.upload", Way::Below)
            .about("PNG, JPEG, GIF or WebP; up to 256 KB and 1024 × 1024 pixels.")
            .with(&choose);
        section.add(&image);
        let (field, text) = text_field("Text", r"¯\_(ツ)_/¯", CUSTOM_EMOJI_TEXT_MAX_LENGTH);
        field.add_css_class("emoji-input");
        let (preview, add) = (
            line("emoji-written"),
            button("Add text emoji", Variant::Secondary),
        );
        let words = Row::new(context, "customEmoji.text", Way::Below).about(&format!(
            "Up to {CUSTOM_EMOJI_TEXT_MAX_LENGTH} characters, no line breaks. Sent exactly as \
             shown."
        ));
        let written = wrapping("emoji-write");
        written.append(&field);
        written.append(&preview);
        written.append(&add);
        words.add(&written);
        section.add(&words);
        let form = Rc::new(Self {
            context: context.clone(),
            kind: Cell::new(Kind::Image),
            name,
            text,
            image,
            words,
            preview,
            choose,
            add,
            busy: Cell::default(),
        });
        form.listen(&kinds);
        form.draw();
        form
    }

    fn listen(self: &Rc<Self>, kinds: &Segments<Kind>) {
        let on = |act: fn(&Rc<Self>)| {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade() {
                    act(&this);
                }
            }
        };
        let this = Rc::downgrade(self);
        kinds.on_change(move |kind| {
            if let Some(this) = this.upgrade() {
                this.kind.set(kind);
                this.say(None);
                this.draw();
            }
        });
        in_lowercase(&self.name, on(|this| this.draw()));
        let written = on(|this| this.draw());
        self.text.connect_text_notify(move |_| written());
        let choose = on(Self::choose);
        self.choose.connect_clicked(move |_| choose());
        let add = on(Self::add);
        self.add.connect_clicked(move |_| add());
    }

    fn draw(&self) {
        let (is_text, busy) = (self.kind.get() == Kind::Text, self.busy.get());
        self.image.set_wanted(!is_text);
        self.words.set_wanted(is_text);
        let is_named = !self.name.text().is_empty();
        self.name.set_sensitive(!busy);
        self.choose
            .set_label(if busy { "Adding…" } else { "Choose image" });
        let text = self.text.text();
        let text = text.trim();
        self.preview
            .set_text(if text.is_empty() { "—" } else { text });
        for (button, ready) in [
            (&self.choose, is_named && !busy),
            (&self.add, is_named && !text.is_empty()),
        ] {
            // An insensitive button would take the focus with it.
            if !ready && button.is_focus() {
                self.name.grab_focus();
            }
            button.set_sensitive(ready);
        }
    }

    fn say(&self, why: Option<&str>) {
        for row in [&self.image, &self.words] {
            row.note(Tone::Danger, why);
        }
    }

    fn add(self: &Rc<Self>) {
        self.say(None);
        let all = &self.context.own_emoji;
        match all.save_text(&self.name.text(), &self.text.text()) {
            Ok(()) => {
                self.name.set_text("");
                self.text.set_text("");
                self.name.grab_focus();
            }
            Err(why) => self.say(Some(&why)),
        }
    }

    fn choose(self: &Rc<Self>) {
        self.say(None);
        let this: Weak<Self> = Rc::downgrade(self);
        let busy = this.clone();
        choose_picture(
            &self.context,
            &self.choose,
            &self.name.text(),
            move || {
                if let Some(this) = busy.upgrade() {
                    this.busy.set(true);
                    this.draw();
                }
            },
            move |added| {
                let Some(this) = this.upgrade() else {
                    return false;
                };
                this.busy.set(false);
                match added {
                    Ok(()) => this.name.set_text(""),
                    Err(why) => this.say(Some(why)),
                }
                this.draw();
                true
            },
        );
    }
}
