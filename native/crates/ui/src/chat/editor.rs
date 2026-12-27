//! The editor of a message, in the place of its text.

use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::EditSession;
use snowdrop_domain::{Message, MessageId};
use snowdrop_view::compose::Editor as Model;

use super::Here;
use super::writing::{Field, LinkBar, Press};
use crate::style::Mark;

/// How much of the window's height the text takes before it scrolls.
const TALLEST: f64 = 0.4;

pub struct Editor {
    pub root: gtk::Box,
    /// The message it was made for, which has another id once it is sent.
    pub id: MessageId,
    here: Here,
    field: Rc<Field>,
    _link: LinkBar,
    _model: Rc<Model>,
    _watching: Vec<Subscription>,
}

impl Editor {
    pub fn new(here: &Here, message: &Message) -> Self {
        let context = &here.context;
        let order = Rc::clone(&context.order);
        let model = Rc::new(Model::new(&context.app, order, message));
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["message-editor"])
            .build();
        let space = gtk::Box::builder().css_classes(["editor-box"]).build();
        let field = Rc::new(Field::new(context, &model.writing, &space, TALLEST));
        field.root.hook("message-editor");
        field.set_label("Edit message", false);
        space.append(&field.root);
        let pressed = Rc::downgrade(&model);
        field.on_press(move |press| {
            let Some(model) = pressed.upgrade() else {
                return false;
            };
            match press {
                Press::Send => model.save(),
                Press::Escape => model.cancel(),
                Press::Up => return false,
            }
            true
        });
        let back = Rc::downgrade(&field);
        let link = LinkBar::new(context, &model.link, move || {
            if let Some(field) = back.upgrade() {
                field.focus();
            }
        });
        let problem = gtk::Label::builder()
            .css_classes(["editor-problem"])
            .accessible_role(gtk::AccessibleRole::Alert)
            .wrap(true)
            .xalign(0.0)
            .build();
        root.append(&link.root);
        root.append(&space);
        root.append(&problem);
        let (hint, setting) = hint(here, &model);
        root.append(&hint);
        let says = model.problem.watch(Option::clone, move |why| {
            let why = why.as_deref().unwrap_or_default();
            problem.set_text(why);
            problem.set_visible(!why.is_empty());
            if !why.is_empty() {
                problem.announce(why, gtk::AccessibleAnnouncementPriority::High);
            }
        });
        // Before the editor goes, or GTK gives the focus to whatever is next.
        let chat = context.chat.clone();
        let done = model.done.subscribe(move |()| chat.focus_below());
        Self {
            root,
            id: message.id.clone(),
            here: here.clone(),
            field,
            _link: link,
            _model: model,
            _watching: vec![setting, says, done],
        }
    }

    /// Gives it the focus, once each time the user begins to edit: a row that comes back from
    /// scrolling does not take it again.
    pub fn begin(&self, session: EditSession) {
        if self.here.edited.replace(Some(session)) == Some(session) {
            return;
        }
        if self.field.focus() {
            return;
        }
        // The row has no window yet.
        let field = Rc::downgrade(&self.field);
        self.root.connect_map(move |_| {
            if let Some(field) = Weak::upgrade(&field) {
                field.focus();
            }
        });
    }
}

/// "escape to cancel · enter to save"
fn hint(here: &Here, model: &Rc<Model>) -> (gtk::Box, Subscription) {
    let hint = gtk::Box::builder().css_classes(["editor-hint"]).build();
    let words = |text: &str| {
        let label = gtk::Label::new(Some(text));
        hint.append(&label);
        label
    };
    let button = |label: &str, does: fn(&Model)| {
        let button = gtk::Button::builder()
            .css_classes(["editor-link"])
            .label(label)
            .focusable(false)
            .build();
        let model = Rc::downgrade(model);
        button.connect_clicked(move |_| {
            if let Some(model) = model.upgrade() {
                does(&model);
            }
        });
        hint.append(&button);
    };
    words("escape to");
    button("cancel", Model::cancel);
    let to_save = words("");
    button("save", Model::save);
    let sends = |settings: &Settings| settings.behaviour.enter_to_send;
    let settings = &here.context.app.stores.settings;
    let setting = settings.watch(sends, move |enter| {
        let key = if *enter { "enter" } else { "shift+enter" };
        to_save.set_text(&format!("· {key} to"));
    });
    (hint, setting)
}
