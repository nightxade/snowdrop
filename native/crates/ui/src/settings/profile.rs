//! The page of the user's own profile.

use std::rc::{Rc, Weak};

use gtk::accessible::Property;
use gtk::prelude::*;
use snowdrop_view::menu::Choice;
use snowdrop_view::settings::profile::{Field, ProfileEdits, Shown};

use super::foot::Unsaved;
use super::rows::{Content, Row, Way};
use crate::arrange::{AtMost, arranged};
use crate::context::Context;
use crate::controls::{Alert, Line, Variant, button, heading, on_enter, set_busy, with_icon};
use crate::emoji;
use crate::icon::{Icon, Shape};
use crate::parts::{icon_button, name};
use crate::photo::{Counter, Photo};
use crate::popover::At;
use crate::style::Mark;

/// The widest the fields are, at 100%, in px.
const WIDTH: f64 = 520.0;

pub fn page(context: &Context) -> Content {
    let edits = &context.profile;
    edits.open();
    let mut page = Content::new();
    let nobody = gtk::Label::builder()
        .css_classes(["setting-about"])
        .label("Your profile appears here once Snowdrop has connected.")
        .xalign(0.0)
        .wrap(true)
        .build();
    page.root.append(&nobody);
    let section = page.section(None);
    let card = Row::new(context, "profile.card", Way::Below);
    let form = Form::new(context);
    let with = context.clone();
    let narrow = AtMost {
        width: WIDTH,
        scale: Rc::new(move || with.scale()),
    };
    let place = arranged("profile-place", narrow);
    place.append(&form.root);
    card.add(&place);
    section.add(&card);
    let copy = with_icon(Shape::Copy, "Copy");
    copy.add_css_class("small");
    let account = Row::new(context, "profile.account", Way::Beside).with(&copy);
    name(&copy, "Copy account ID");
    section.add(&account);
    let with = context.clone();
    copy.connect_clicked(move |_| {
        if let Some(now) = with.profile.now() {
            with.choose(&Choice::Copy {
                text: now.account,
                what: "account ID",
            });
        }
    });
    page.set_foot(&form.unsaved.root);
    let draw = {
        let (edits, form) = (edits.clone(), Rc::clone(&form));
        move || {
            let now = edits.now();
            nobody.set_visible(now.is_none());
            card.set_wanted(now.is_some());
            account.set_wanted(now.is_some());
            if let Some(now) = &now {
                account.say_markup(&format!(
                    "<tt>{}</tt>",
                    gtk::glib::markup_escape_text(&now.account)
                ));
                form.draw(now);
            }
        }
    };
    draw();
    page.hold(edits.on_change(draw));
    page.hold(form);
    page
}

/// One line of it, with how much room is left.
struct Entry {
    line: Line,
    left: Counter,
}

impl Entry {
    fn new(label: &str, example: &str) -> Self {
        let line = Line::new(label, example);
        line.root.prepend(&heading(label));
        let left = Counter::new();
        line.field.append(&left.0);
        Self { line, left }
    }

    fn draw(&self, now: &Shown, field: Field, text: &str) {
        self.line.set_text(text);
        self.left.draw(now.left(field));
        // It keeps the focus.
        self.line.text.set_editable(!now.is_saving());
        set_busy(&self.line.field, now.is_saving());
    }
}

struct Form {
    context: Context,
    root: gtk::Box,
    photo: Rc<Photo>,
    given_name: Entry,
    family_name: Entry,
    about: Entry,
    emoji: gtk::Label,
    drop_emoji: gtk::Button,
    pick_emoji: gtk::Button,
    status: gtk::Label,
    error: Alert,
    needs_name: gtk::Label,
    hint: gtk::Label,
    unsaved: Unsaved,
}

fn hint(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["hint"])
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(1)
        .hexpand(true)
        .build()
}

impl Form {
    fn new(context: &Context) -> Rc<Self> {
        let edits = context.profile.clone();
        let photo = Photo::new(context, "Choose a profile photo", move |told| {
            edits.photo(told);
        });
        let edits = context.profile.clone();
        photo.can_be_removed(move || edits.remove_photo());
        let given_name = Entry::new("First name", "");
        given_name
            .line
            .text
            .update_property(&[Property::Required(true)]);
        let family_name = Entry::new("Last name", "");
        let about = Entry::new("About", "Say something about yourself");
        let emoji = gtk::Label::builder().css_classes(["field-emoji"]).build();
        about.line.field.prepend(&emoji);
        let small = |shape, label: &str| {
            let button = icon_button(shape, label, "field-button");
            button.set_child(Some(&Icon::new(shape, 14)));
            button
        };
        let drop_emoji = small(Shape::X, "Remove emoji");
        let pick_emoji = small(Shape::SmilePlus, "Add emoji");
        about.line.field.append(&drop_emoji);
        about.line.field.append(&pick_emoji);

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["profile-form"])
            .build();
        let fields = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["profile-fields"])
            .build();
        for entry in [&given_name, &family_name, &about] {
            fields.append(&entry.line.root);
        }
        let status = hint("");
        status.set_accessible_role(gtk::AccessibleRole::Status);
        let (error, needs_name, about_it) =
            (Alert::new(), hint("A first name is required."), hint(""));
        let line = crate::parts::row(&[
            Icon::new(Shape::Info, 14).upcast_ref(),
            about_it.upcast_ref(),
        ]);
        line.add_css_class("profile-hint");
        root.append(&photo.root);
        root.append(&fields);
        for part in [&status, &error.0, &needs_name] {
            root.append(part);
        }
        root.append(&line);
        let form = Rc::new(Self {
            context: context.clone(),
            root,
            photo,
            given_name,
            family_name,
            about,
            emoji,
            drop_emoji,
            pick_emoji,
            status,
            error,
            needs_name,
            hint: about_it,
            unsaved: Unsaved::new(
                "You have unsaved profile changes.",
                &button("Save", Variant::Primary),
            ),
        });
        form.listen();
        form
    }

    fn listen(self: &Rc<Self>) {
        let lines = [
            (&self.given_name, Field::GivenName),
            (&self.family_name, Field::FamilyName),
            (&self.about, Field::About),
        ];
        for (entry, field) in lines {
            let edits = self.context.profile.clone();
            entry.line.on_change(move |typed| edits.write(field, typed));
        }
        let on = |act: fn(&ProfileEdits)| {
            let edits = self.context.profile.clone();
            move || act(&edits)
        };
        on_enter(&self.root, on(ProfileEdits::save));
        let save = on(ProfileEdits::save);
        self.unsaved.save.connect_clicked(move |_| save());
        let discard = on(ProfileEdits::discard);
        self.unsaved.discard.connect_clicked(move |_| discard());
        let drop = on(|edits| edits.pick_emoji(""));
        self.drop_emoji.connect_clicked(move |_| drop());
        let this = Rc::downgrade(self);
        self.pick_emoji.connect_clicked(move |button| {
            if let Some(this) = this.upgrade() {
                this.choose_emoji(button);
            }
        });
    }

    fn choose_emoji(self: &Rc<Self>, from: &gtk::Button) {
        let edits = self.context.profile.clone();
        let this: Weak<Self> = Rc::downgrade(self);
        let closed = move || {
            if let Some(this) = this.upgrade() {
                this.pick_emoji.mark("open", false);
            }
        };
        self.pick_emoji.mark("open", true);
        emoji::open(
            &self.context,
            from.upcast_ref(),
            At::BelowEnd,
            move |emoji| edits.pick_emoji(emoji),
            closed,
        );
    }

    fn draw(&self, now: &Shown) {
        self.photo.say(now.phone.as_deref());
        self.photo.set_picked(now.photo.as_ref());
        self.photo.draw(now.face.clone(), now.is_busy());
        self.given_name.draw(now, Field::GivenName, &now.given_name);
        self.family_name
            .draw(now, Field::FamilyName, &now.family_name);
        self.about.draw(now, Field::About, &now.about);
        self.emoji.set_text(&now.emoji);
        let has_emoji = !now.emoji.is_empty();
        self.emoji.set_visible(has_emoji);
        let can_pick = !now.is_saving() && !now.about.is_empty();
        let label = if has_emoji {
            "Change emoji"
        } else {
            "Add emoji"
        };
        name(&self.pick_emoji, label);
        self.pick_emoji.set_tooltip_text(Some(label));
        // What goes or is of no use would take the focus with it.
        let leaves = [
            (&self.drop_emoji, !has_emoji),
            (&self.pick_emoji, !can_pick),
        ];
        if leaves
            .iter()
            .any(|(button, goes)| *goes && button.is_focus())
        {
            self.about.line.text.grab_focus_without_selecting();
        }
        self.drop_emoji.set_visible(has_emoji);
        set_busy(&self.drop_emoji, now.is_saving());
        self.pick_emoji.set_sensitive(can_pick);

        self.status.set_text(now.status());
        self.status.set_visible(!now.status().is_empty());
        self.error.say(now.problem.as_deref());
        self.needs_name.set_visible(now.needs_name);
        self.hint.set_text(now.hint);

        let bar = &self.unsaved;
        bar.save
            .set_label(if now.is_saving() { "Saving…" } else { "Save" });
        set_busy(&bar.save, now.is_busy());
        set_busy(&bar.discard, now.is_busy());
        if now.needs_name && bar.save.is_focus() {
            self.given_name.line.text.grab_focus();
        }
        bar.save.set_sensitive(!now.needs_name);
        bar.show(now.is_changed, || {
            self.given_name.line.text.grab_focus_without_selecting();
        });
    }
}
