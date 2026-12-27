//! Where messages are written.

use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_view::compose::{Around, Composer as Model, Escaped};

use crate::chat::Here;
use crate::chat::writing::{Field, LinkBar, Press};
use crate::emoji;
use crate::icon::Shape;
use crate::parts::{color_class, icon_button, set_expanded};
use crate::popover::At;
use crate::style::Mark;

/// How much of the window's height the text takes before it scrolls.
const TALLEST: f64 = 0.5;
/// Between the emoji button and the picker, in px at 100%.
const GAP: f64 = 8.0;

pub struct Composer {
    pub root: gtk::Box,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

struct Inner {
    here: Here,
    model: Model,
    field: Rc<Field>,
    shell: gtk::Box,
    error: gtk::Label,
    reply: ReplyBar,
    _preview: LinkBar,
    emoji: gtk::Button,
    typing: Typing,
}

struct ReplyBar {
    root: gtk::Box,
    name: gtk::Label,
    cancel: gtk::Button,
}

/// Its height is always there, so that nothing moves when someone types.
struct Typing {
    root: gtk::Box,
    dots: gtk::Box,
    text: gtk::Label,
}

impl ReplyBar {
    fn new() -> Self {
        let name = gtk::Label::builder()
            .css_classes(["reply-name"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let text = gtk::Box::builder()
            .css_classes(["line"])
            .hexpand(true)
            .build();
        text.append(&gtk::Label::new(Some("Replying to")));
        text.append(&name);
        let cancel = icon_button(Shape::X, "Cancel reply (Esc)", "small");
        let root = gtk::Box::builder().css_classes(["reply-bar"]).build();
        root.hook("reply-bar");
        root.append(&text);
        root.append(&cancel);
        Self { root, name, cancel }
    }
}

impl Typing {
    fn new() -> Self {
        let dots = gtk::Box::builder()
            .css_classes(["typing-dots"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .valign(gtk::Align::Center)
            .build();
        for _ in 0..3 {
            let dot = gtk::Box::builder().css_classes(["typing-dot"]).build();
            dots.append(&dot);
        }
        let text = crate::parts::line("typing-text");
        let root = gtk::Box::builder().css_classes(["typing-line"]).build();
        root.hook("typing-line");
        root.append(&dots);
        root.append(&text);
        Self { root, dots, text }
    }

    fn draw(&self, text: Option<&str>) {
        self.dots.set_visible(text.is_some());
        self.text.set_text(text.unwrap_or_default());
    }
}

impl Composer {
    pub fn new(here: &Here) -> Self {
        let context = &here.context;
        let order = Rc::clone(&context.order);
        let model = Model::new(&context.app, here.chat.clone(), order);
        let line = gtk::Box::builder().css_classes(["composer-field"]).build();
        let space = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["composer-box"])
            .build();
        space.append(&line);
        let field = Rc::new(Field::new(context, &model.writing, &space, TALLEST));
        field.root.hook("composer-input");
        let emoji = icon_button(Shape::Smile, "Emoji", "composer-button");
        emoji.set_valign(gtk::Align::End);
        line.append(&field.root);
        line.append(&emoji);
        let reply = ReplyBar::new();
        let shell = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["composer-shell"])
            .build();
        shell.append(&reply.root);
        let back = Rc::downgrade(&field);
        let preview = LinkBar::new(context, &model.link, move || {
            if let Some(field) = back.upgrade() {
                field.focus();
            }
        });
        shell.append(&preview.root);
        shell.append(&space);
        let error = gtk::Label::builder()
            .css_classes(["composer-error"])
            .accessible_role(gtk::AccessibleRole::Alert)
            .wrap(true)
            .xalign(0.0)
            .visible(false)
            .build();
        let typing = Typing::new();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .build();
        root.hook("composer");
        root.append(&error);
        root.append(&shell);
        root.append(&typing.root);
        let inner = Rc::new(Inner {
            here: here.clone(),
            model,
            field,
            shell,
            error,
            reply,
            _preview: preview,
            emoji,
            typing,
        });
        inner.listen();
        let this = Rc::downgrade(&inner);
        let around = inner.model.around.watch(Around::clone, move |around| {
            if let Some(this) = this.upgrade() {
                this.draw(around);
            }
        });
        let rows = Rc::clone(&here.rows);
        let went = inner.model.went.subscribe(move |()| rows.go_to_latest());
        let marked = inner.shell.clone();
        let linked = inner.model.link.card.watch(Option::is_some, move |shown| {
            marked.mark("link", *shown);
        });
        // Drawn first above, when there was no one to upgrade to.
        Self {
            root,
            inner,
            _watching: vec![around, went, linked],
        }
    }

    pub fn focus(&self) -> bool {
        self.inner.field.focus()
    }

    pub fn field(&self) -> &gtk::Widget {
        self.inner.field.widget()
    }
}

impl Inner {
    fn draw(&self, around: &Around) {
        self.field.set_label(&around.placeholder, true);
        self.typing.draw(around.typing.as_deref());
        let error = around.error.as_deref().unwrap_or_default();
        let is_new = !error.is_empty() && self.error.text() != error;
        self.error.set_text(error);
        self.error.set_visible(!error.is_empty());
        if is_new {
            let priority = gtk::AccessibleAnnouncementPriority::High;
            self.error.announce(error, priority);
        }
        let answers = around.answers.as_ref();
        self.shell.mark("reply", answers.is_some());
        self.reply.root.set_visible(answers.is_some());
        if let Some(answers) = answers {
            self.reply.name.set_text(&answers.name);
            let color = color_class(answers.color.as_deref().unwrap_or_default());
            self.reply.name.set_css_classes(&["reply-name", &color]);
        }
    }

    fn listen(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.field.on_press(move |press| {
            let this = this.upgrade();
            this.is_some_and(|this| this.pressed(press))
        });
        let cancel = |this: &Weak<Self>| {
            if let Some(this) = this.upgrade() {
                this.field.focus();
                this.model.cancel_answer();
            }
        };
        let this = Rc::downgrade(self);
        self.reply.cancel.connect_clicked(move |_| cancel(&this));
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_escape = key == gtk::gdk::Key::Escape;
            if is_escape {
                cancel(&this);
            }
            is_escape.into()
        });
        self.reply.root.add_controller(keys);
        let this = Rc::downgrade(self);
        self.emoji.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.pick_emoji();
            }
        });
    }

    fn pressed(&self, press: Press) -> bool {
        match press {
            Press::Send => self.model.send(),
            Press::Up => {
                let Some(edited) = self.model.edit_last() else {
                    return false;
                };
                self.here.rows.reveal(&edited);
            }
            Press::Escape => {
                if self.model.escape() == Escaped::Nothing {
                    self.here.rows.focus_list();
                }
            }
        }
        true
    }

    fn pick_emoji(self: &Rc<Self>) {
        let context = &self.here.context;
        self.emoji.mark("active", true);
        set_expanded(&self.emoji, true);
        let (picks, closes) = (Rc::downgrade(self), Rc::downgrade(self));
        #[allow(clippy::cast_possible_truncation, reason = "a gap")]
        let gap = (GAP * context.scale()).round() as i32;
        emoji::open(
            context,
            self.emoji.upcast_ref(),
            At::AboveEnd(gap),
            move |emoji| {
                if let Some(this) = picks.upgrade() {
                    this.field.insert(emoji);
                }
            },
            move || {
                if let Some(this) = closes.upgrade() {
                    this.emoji.mark("active", false);
                    set_expanded(&this.emoji, false);
                    this.field.focus();
                }
            },
        );
    }
}
