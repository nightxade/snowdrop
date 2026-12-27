//! The page about what others see, and what stays here.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::stores::privacy::effective_privacy;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::Modal;
use snowdrop_domain::ConversationId;
use snowdrop_view::dialog::{Question, answer};
use snowdrop_view::settings::blocked::{Blocked, Entry};
use snowdrop_view::settings::phone::PhoneSetting;

use super::behaviour::followed;
use super::rows::{Content, Row, Tone, Way};
use crate::avatar::Avatar;
use crate::context::Context;
use crate::controls::{Switch, Variant, button};
use crate::dialogs::confirm::{Ask, Manner, ask};
use crate::icon::Shape;
use crate::parts::{empty_state, line, name};

const CLEAR_URLS: &str = "clear-urls";

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    let section = page.section(Some("What others see"));
    section.add(&followed(
        context,
        &mut page,
        PhoneSetting::ReadReceipts,
        "privacy.receipts",
        "When on, people see when you’ve read their messages. Like Signal’s own apps, turning it \
         off also hides other people’s read marks on your messages.",
    ));
    section.add(&shown_receipts(context, &mut page));
    section.add(&followed(
        context,
        &mut page,
        PhoneSetting::TypingIndicators,
        "privacy.typing",
        "When on, people see “typing…” while you write to them. Off applies to every conversation.",
    ));

    let section = page.section(Some("Blocked"));
    let row = Row::new(context, "privacy.blocked", Way::Below).about(
        "Blocked people can’t call you or send you messages. Blocking a group leaves it; its \
         messages stay on this device. Blocks sync with your phone.",
    );
    let list = List::new(context);
    row.add(&list.root);
    section.add(&row);
    page.hold(list.listen());
    page.hold(list);

    let section = page.section(Some("Links"));
    section.add(&page.switch(
        context,
        "privacy.clearUrls",
        "Turns on the Clear URLs plugin: utm_*, fbclid and similar are removed from links before \
         you send them.",
        is_clearing,
        |s, on| s.set_plugin_enabled(CLEAR_URLS, on),
    ));

    let section = page.section(Some("On this device"));
    let row = Row::new(context, "privacy.local", Way::Below);
    row.add(&facts(context));
    section.add(&row);
    page
}

fn is_clearing(settings: &Settings) -> bool {
    let plugin = snowdrop_plugins::ALL
        .iter()
        .find(|one| one.id == CLEAR_URLS);
    plugin.is_some_and(|plugin| snowdrop_plugins::is_on(plugin, settings))
}

/// The marks on the user's own messages. The phone can take them away.
fn shown_receipts(context: &Context, page: &mut Content) -> Row {
    let switch = Switch::alone("", false);
    let row = Row::new(context, "privacy.showReceipts", Way::Beside)
        .about(
            "Shows the small delivered/read mark after your own messages, and who’s read a group \
             message in its Message details. Off hides the mark (a failed send still shows); this \
             is purely a display choice and doesn’t change what you send or receive.",
        )
        .with(&switch.root);
    let stores = &context.app.stores;
    let settings = stores.settings.clone();
    switch.on_change(move |on| settings.update(|s| s.behaviour.show_read_receipts = on));
    let draw = {
        let (app, row) = (Rc::downgrade(&context.app), row.clone());
        Rc::new(move || {
            let Some(app) = app.upgrade() else { return };
            let phone = app.stores.session.get().phone_privacy;
            let privacy = effective_privacy(&app.stores.settings.get().behaviour, phone);
            let is_hidden = privacy.from_phone.read_receipts && !privacy.send_read_receipts;
            switch.set(privacy.show_read_receipts);
            switch.root.set_sensitive(!is_hidden);
            let note = "Hidden while read receipts are off, as in Signal’s own apps.";
            row.note(Tone::Info, is_hidden.then_some(note));
        })
    };
    draw();
    let again = Rc::clone(&draw);
    page.hold(stores.session.subscribe(move || again()));
    page.hold(stores.settings.subscribe(move || draw()));
    row
}

fn facts(context: &Context) -> gtk::Box {
    let kept = if context.app.app().backend.kind() == "mock" {
        "This demo keeps nothing: its messages are gone when it closes."
    } else {
        "Message history is kept encrypted on this computer, and signal-cli’s own data sits in an \
         encrypted vault. Export or clear it under Data &amp; storage."
    };
    let all = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["facts"])
        .accessible_role(gtk::AccessibleRole::List)
        .build();
    for fact in [
        "Spaces, folders and categories are only on this device. Nobody sees how you organise them.",
        "Private notes about people, pins, mutes and drafts never leave this computer.",
        kept,
        "Snowdrop has no telemetry. Its fonts and code ship with it, and custom themes and Custom \
         CSS can’t load anything from the internet.",
        "Snowdrop talks to signal-cli, and signal-cli talks to Signal. Two things reach further: \
         link previews contact the linked site from this device (or your HTTPS_PROXY), which shows \
         it your IP address, and you can turn them off under Behaviour. Downloading signal-cli the \
         first time contacts github.com once.",
    ] {
        let item = gtk::Box::builder()
            .css_classes(["fact"])
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        let dot = gtk::Label::builder()
            .label("•")
            .css_classes(["fact-dot"])
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let text = gtk::Label::builder()
            .label(fact)
            .use_markup(true)
            .xalign(0.0)
            .wrap(true)
            .natural_wrap_mode(gtk::NaturalWrapMode::None)
            .max_width_chars(64)
            .build();
        item.append(&dot);
        item.append(&text);
        all.append(&item);
    }
    all
}

struct Line {
    chat: ConversationId,
    unblock: gtk::Button,
}

/// Who is blocked, each with a way back.
struct List {
    context: Context,
    root: gtk::Box,
    shown: RefCell<Option<Blocked>>,
    lines: RefCell<Vec<Line>>,
    nobody: RefCell<Option<gtk::Box>>,
    /// Whom the user was asked about last.
    asked: RefCell<Option<ConversationId>>,
}

impl List {
    fn new(context: &Context) -> Rc<Self> {
        let list = Rc::new(Self {
            context: context.clone(),
            root: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["blocked-list"])
                .build(),
            shown: RefCell::default(),
            lines: RefCell::default(),
            nobody: RefCell::default(),
            asked: RefCell::default(),
        });
        list.draw();
        list
    }

    fn listen(self: &Rc<Self>) -> [snowdrop_core::Subscription; 2] {
        let draw = || {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade() {
                    this.draw();
                }
            }
        };
        let stores = &self.context.app.stores;
        [
            stores.contacts.subscribe(draw()),
            stores.conversations.subscribe(draw()),
        ]
    }

    fn draw(self: &Rc<Self>) {
        let now = Blocked::of(&self.context.app, &self.context.order);
        if self.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        let before = self.shown.replace(Some(now.clone()));
        while let Some(gone) = self.root.first_child() {
            self.root.remove(&gone);
        }
        self.nobody.take();
        let mut lines = Vec::new();
        for (title, entries) in [("People", &now.people), ("Groups", &now.groups)] {
            if entries.is_empty() {
                continue;
            }
            let group = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .css_classes(["blocked-group"])
                .accessible_role(gtk::AccessibleRole::List)
                .build();
            name(&group, title);
            let heading = line("blocked-title");
            heading.set_text(title);
            group.append(&heading);
            for entry in entries {
                lines.push(self.line(&group, entry));
            }
            self.root.append(&group);
        }
        self.lines.replace(lines);
        if now.is_empty() {
            let nobody = empty_state(
                Shape::Ban,
                "No one is blocked",
                "Block someone from their profile or a chat menu. They can’t call you or send you \
                 messages.",
            );
            nobody.set_focusable(true);
            self.root.append(&nobody);
            self.nobody.replace(Some(nobody));
        }
        if let Some(before) = before {
            self.keep_focus(&before, &now);
        }
    }

    /// The question about someone who is not listed any more leaves the focus beside them.
    fn keep_focus(&self, before: &Blocked, now: &Blocked) {
        let Some(asked) = self.asked.borrow().clone() else {
            return;
        };
        let to = if now.has(&asked) {
            Some(asked)
        } else {
            now.beside(before, &asked)
        };
        let lines = self.lines.borrow();
        let button = to.and_then(|to| lines.iter().find(|line| line.chat == to));
        let nobody = self.nobody.borrow();
        let widget = button.map(|line| line.unblock.upcast_ref::<gtk::Widget>());
        if let Some(widget) = widget.or(nobody.as_ref().map(Cast::upcast_ref)) {
            self.context.over.go_back_to(widget);
        }
    }

    fn line(self: &Rc<Self>, group: &gtk::Box, entry: &Entry) -> Line {
        let row = gtk::Box::builder()
            .css_classes(["blocked-line"])
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        let avatar = Avatar::new(&self.context.portraits, 32);
        avatar.draw(&entry.face);
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        let called = line("blocked-name");
        called.set_text(&entry.name);
        text.append(&called);
        if !entry.detail.is_empty() {
            let detail = line("blocked-detail");
            detail.set_text(&entry.detail);
            text.append(&detail);
        }
        let unblock = button("Unblock", Variant::Secondary);
        unblock.add_css_class("small");
        unblock.set_valign(gtk::Align::Center);
        name(&unblock, &format!("Unblock {}", entry.name));
        let (this, chat): (Weak<Self>, _) = (Rc::downgrade(self), entry.chat.clone());
        unblock.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.ask(&chat);
            }
        });
        row.append(&avatar.root);
        row.append(&text);
        row.append(&unblock);
        group.append(&row);
        Line {
            chat: entry.chat.clone(),
            unblock,
        }
    }

    fn ask(&self, chat: &ConversationId) {
        self.asked.replace(Some(chat.clone()));
        let modal = Modal::Block {
            chat: chat.clone(),
            unblock: true,
        };
        let app = Rc::clone(&self.context.app);
        let Some(question) = Question::of(&app, &modal) else {
            return;
        };
        let question = Ask {
            title: &question.title,
            body: &question.body,
            confirm: question.confirm,
            busy: question.busy,
            manner: Manner::Careful,
        };
        ask(&self.context, &question, move || {
            Box::pin(answer(Rc::clone(&app), modal.clone(), Vec::new()))
        });
    }
}
