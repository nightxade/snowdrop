//! The card of a person, with what can be done there and the user's own note on them.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_view::{Profile, ask_for_trust_in};

use crate::arrange::{AtMost, arranged, px};
use crate::avatar::Avatar;
use crate::chat::verified_badge;
use crate::context::Context;
use crate::controls::Variant;
use crate::parts::{
    color_class, flowing, holds_focus, let_text_flow, line, name, row, set_expanded,
};
use crate::popover::{self, At};
use crate::style::Mark;

/// In px.
const WIDTH: f64 = 320.0;
/// The longest note, in characters.
const LONGEST: i32 = 500;

struct Card {
    context: Context,
    who: ContactId,
    group: Option<ConversationId>,
    popover: gtk::Popover,
    top: gtk::Box,
    facts: gtk::Box,
    shown: RefCell<Option<Profile>>,
}

/// Opens the card of someone, in the group it belongs to. `closed` is called when it closed.
pub fn open(
    context: &Context,
    who: &ContactId,
    group: Option<&ConversationId>,
    from: &gtk::Widget,
    at: At,
    closed: impl FnOnce() + 'static,
) -> Option<gtk::Popover> {
    ask_for_trust_in(&context.app, who);
    let root = column("profile");
    root.set_width_request(px(WIDTH * context.scale()));
    // A long name takes more lines, and not a wider card.
    let scale = context.scale();
    let sheet = arranged(
        "profile-sheet",
        AtMost {
            width: WIDTH,
            scale: Rc::new(move || scale),
        },
    );
    sheet.append(&root);
    let called = Profile::of(&context.app, who, group).name;
    let spoken = snowdrop_domain::text::strip_bidi_controls(&called);
    let card = Rc::new(Card {
        context: context.clone(),
        who: who.clone(),
        group: group.cloned(),
        popover: popover::sheet(&format!("{spoken}'s profile"), &sheet),
        top: gtk::Box::new(gtk::Orientation::Vertical, 0),
        facts: column("profile-facts"),
        shown: RefCell::default(),
    });
    let body = column("profile-body");
    body.append(&card.facts);
    body.append(&note(context, who));
    root.append(&card.top);
    root.append(&body);
    card.draw();
    let watching = card.watch();
    let button = from.downcast_ref::<gtk::Button>().cloned();
    let opener = button.clone();
    let popover = card.popover.clone();
    let is_open = popover::open(&popover, context, from, at, move || {
        if let Some(button) = &button {
            button.mark("open", false);
            set_expanded(button, false);
        }
        drop(watching);
        closed();
    });
    if !is_open {
        return None;
    }
    if let Some(button) = &opener {
        button.mark("open", true);
        set_expanded(button, true);
    }
    popover::begin(&popover);
    Some(popover)
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

/// Text that goes over as many lines as it needs, however it is written.
fn text(says: &str, class: &str) -> gtk::Label {
    flowing()
        .css_classes([class])
        .label(says)
        .xalign(0.0)
        .natural_wrap_mode(gtk::NaturalWrapMode::None)
        .build()
}

impl Card {
    fn watch(self: &Rc<Self>) -> [Subscription; 4] {
        let stores = &self.context.app.stores;
        let redraw = || {
            let this = Rc::clone(self);
            move || this.draw()
        };
        [
            stores.conversations.subscribe(redraw()),
            stores.contacts.subscribe(redraw()),
            // A request that is accepted.
            stores.local.subscribe(redraw()),
            stores.identities.subscribe(redraw()),
        ]
    }

    fn draw(&self) {
        let now = Profile::of(&self.context.app, &self.who, self.group.as_ref());
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        let had_focus = holds_focus(&self.facts) || holds_focus(&self.top);
        for part in [&self.top, &self.facts] {
            while let Some(before) = part.first_child() {
                part.remove(&before);
            }
        }
        self.top.append(&self.who_it_is(&now));
        self.tell(&now);
        self.shown.replace(Some(now));
        if had_focus {
            popover::begin(&self.popover);
        }
    }

    fn who_it_is(&self, now: &Profile) -> gtk::Box {
        let avatar = Avatar::revealing(&self.context.portraits, 48);
        avatar.draw(&now.face);
        avatar.root.set_valign(gtk::Align::Center);
        let called = row(&[text(&now.name, "profile-name").upcast_ref()]);
        if now.verified {
            called.append(&verified_badge());
        }
        let names = column("profile-names");
        names.set_valign(gtk::Align::Center);
        names.append(&called);
        if let Some(own) = &now.profile_name {
            names.append(&text(own, "profile-own-name"));
        }
        for role in &now.roles {
            let role = text(role, "profile-role");
            role.set_halign(gtk::Align::Start);
            names.append(&role);
        }
        let head = gtk::Box::builder()
            .css_classes(["profile-head", &color_class(&now.face.color)])
            .build();
        head.append(&avatar.root);
        head.append(&names);
        head
    }

    fn tell(&self, now: &Profile) {
        if let Some(about) = &now.about {
            self.facts.append(&text(about, "profile-about"));
        }
        if let Some(phone) = &now.phone {
            let what = line("profile-what");
            what.set_text("Phone");
            let value = gtk::Label::builder()
                .css_classes(["profile-value"])
                .label(phone)
                .build();
            self.facts
                .append(&row(&[what.upcast_ref(), value.upcast_ref()]));
        }
        let actions = column("profile-actions");
        let shown = [
            (&now.message, Variant::Primary),
            (&now.safety, Variant::Secondary),
            (&now.block, Variant::Ghost),
        ];
        for (item, variant) in shown {
            let Some(item) = item else { continue };
            let button = popover::button_for(&self.popover, &self.context, item, variant, true);
            if item.danger {
                button.add_css_class("takes-away");
            }
            if let Some(line) = button.child() {
                line.set_halign(gtk::Align::Center);
            }
            actions.append(&button);
        }
        if actions.first_child().is_some() {
            self.facts.append(&actions);
        }
        self.facts.set_visible(self.facts.first_child().is_some());
    }
}

/// What the user notes down about someone, kept as they type.
fn note(context: &Context, who: &ContactId) -> gtk::Box {
    let label = gtk::Label::builder()
        .css_classes(["profile-note-label"])
        .label("Note")
        .build();
    let hint = gtk::Label::builder()
        .css_classes(["profile-note-hint"])
        .label("only on this device")
        .build();
    let field = gtk::TextView::builder()
        .css_classes(["profile-note"])
        .accepts_tab(false)
        .build();
    let_text_flow(&field);
    name(&field, "Note, only on this device");
    let buffer = field.buffer();
    let local = &context.app.stores.local;
    buffer.set_text(local.get().note(who));
    buffer.connect_insert_text(|buffer, at, inserted| {
        let room = usize::try_from(LONGEST - buffer.char_count()).unwrap_or_default();
        if inserted.chars().count() > room {
            buffer.stop_signal_emission_by_name("insert-text");
            let fits: String = inserted.chars().take(room).collect();
            if !fits.is_empty() {
                buffer.insert(at, &fits);
            }
        }
    });
    let nothing = gtk::Label::builder()
        .css_classes(["profile-note-empty"])
        .label("Add a private note…")
        .accessible_role(gtk::AccessibleRole::Presentation)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .can_target(false)
        .visible(buffer.char_count() == 0)
        .build();
    let (stores, who, empty) = (context.app.stores.clone(), who.clone(), nothing.clone());
    buffer.connect_changed(move |buffer| {
        let (from, to) = buffer.bounds();
        let text = buffer.text(&from, &to, false);
        empty.set_visible(text.is_empty());
        stores.local.update(|local| local.set_note(&who, &text));
    });
    let scroller = gtk::ScrolledWindow::builder()
        .css_classes(["profile-note-field"])
        .child(&field)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .build();
    #[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
    scroller.set_max_content_height((160.0 * context.scale()).round() as i32);
    // It takes the height its text had when it did not know its width yet: ask it again.
    let of = field.downgrade();
    scroller.vadjustment().connect_upper_notify(move |_| {
        let of = of.clone();
        glib::idle_add_local_once(move || {
            if let Some(field) = of.upgrade() {
                field.queue_resize();
            }
        });
    });
    let over = gtk::Overlay::builder().child(&scroller).build();
    over.add_overlay(&nothing);
    let note = column("profile-note-part");
    note.append(&row(&[label.upcast_ref(), hint.upcast_ref()]));
    note.append(&over);
    note
}
