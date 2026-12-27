//! Safety numbers on screen: one to compare, and those that changed.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_view::dialog::safety::{Changed, Changes, Number, SafetyNumber, SafetyReview, Viewed};

use crate::avatar::Avatar;
use crate::context::Context;
use crate::controls::{Alert, Variant, button, set_busy};
use crate::icon::{Icon, Shape};
use crate::keyed::{Drawn, Keyed};
use crate::modal::{Dialog, Frame, Size, dismiss};
use crate::parts::{line, name};
use crate::qr;
use crate::style::Mark;

/// How wide and high the QR code is, in px.
const CODE: f64 = 132.0;
/// How many blocks of digits are beside each other; one less where there is no room.
const ACROSS: u32 = 4;
const VERIFY: &str = "Verify Safety Number";

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes([class])
        .build()
}

fn words(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(1)
        .hexpand(true)
        .build()
}

/// The number the user has with someone, and the button that marks it.
struct Viewer {
    context: Context,
    root: gtk::Box,
    number: SafetyNumber,
    /// In place of the number.
    says: gtk::Label,
    failed: Alert,
    fine: gtk::Button,
    shown: gtk::Box,
    card: gtk::Box,
    code: gtk::Box,
    digits: gtk::FlowBox,
    state: gtk::Label,
    change: gtk::Button,
    problem: Alert,
    hints: [gtk::Label; 2],
    drawn: RefCell<Option<Box<Number>>>,
    watching: Cell<Option<Subscription>>,
}

impl Viewer {
    /// `done` is called when there is nothing to do here.
    fn new(context: &Context, who: &ContactId, done: impl Fn() + 'static) -> Rc<Self> {
        let says = words("safety-says");
        let failed = Alert::new();
        failed
            .0
            .set_text("Couldn’t read the safety number. Check the connection and try again.");
        let fine = button("OK", Variant::Primary);
        fine.set_halign(gtk::Align::Start);
        fine.connect_clicked(move |_| done());

        let code = gtk::Box::builder().halign(gtk::Align::Center).build();
        let digits = gtk::FlowBox::builder()
            .css_classes(["safety-digits"])
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(ACROSS - 1)
            .max_children_per_line(ACROSS)
            .halign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        let state = gtk::Label::builder().css_classes(["hint"]).build();
        let change = button("", Variant::Primary);
        change.set_halign(gtk::Align::Center);
        let card = column("safety-card");
        card.append(&code);
        card.append(&digits);
        card.append(&state);
        card.append(&change);
        let problem = Alert::new();
        let hints = [words("hint"), words("hint")];
        let shown = column("safety");
        shown.append(&card);
        shown.append(&problem.0);
        for hint in &hints {
            shown.append(hint);
        }
        let root = column("safety");
        root.append(&says);
        root.append(&failed.0);
        root.append(&fine);
        root.append(&shown);
        let this = Rc::new(Self {
            context: context.clone(),
            root,
            number: SafetyNumber::new(&context.app, who),
            says,
            failed,
            fine,
            shown,
            card,
            code,
            digits,
            state,
            change,
            problem,
            hints,
            drawn: RefCell::default(),
            watching: Cell::default(),
        });
        let with = Rc::downgrade(&this);
        let changed = this.number.changed().subscribe(move |()| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        });
        this.watching.set(Some(changed));
        let with = Rc::downgrade(&this);
        this.change.connect_clicked(move |_| {
            if let Some(this) = with.upgrade() {
                this.number.change();
            }
        });
        this.draw();
        this
    }

    fn draw(&self) {
        let view = self.number.view();
        self.says.set_text(match view {
            Viewed::Loading => "Loading safety number…",
            Viewed::Nothing => {
                "This user can’t be verified until you’ve exchanged messages with them."
            }
            _ => "",
        });
        self.says
            .set_visible(matches!(view, Viewed::Loading | Viewed::Nothing));
        self.failed.0.set_visible(view == Viewed::Failed);
        self.fine.set_visible(view == Viewed::Nothing);
        let is_there = matches!(view, Viewed::Number(_));
        let came = is_there && !self.shown.get_visible();
        self.shown.set_visible(is_there);
        let has_come = came || view == Viewed::Nothing;
        if let Viewed::Number(number) = view {
            self.draw_number(number);
        }
        set_busy(&self.change, self.number.is_busy());
        if has_come {
            self.take_focus();
        }
    }

    fn draw_number(&self, number: Box<Number>) {
        let before = self.drawn.borrow_mut().take();
        self.card.mark("verified", number.is_verified);
        self.state.set_text(number.state);
        self.change.set_label(number.change);
        for (class, on) in [
            ("primary", !number.is_verified),
            ("secondary", number.is_verified),
        ] {
            if on {
                self.change.add_css_class(class);
            } else {
                self.change.remove_css_class(class);
            }
        }
        self.problem.say(number.problem.as_deref());
        let texts = number.hints.iter().map(Some).chain([None, None]);
        for (label, hint) in self.hints.iter().zip(texts) {
            label.set_visible(hint.is_some());
            label.set_text(hint.map_or("", String::as_str));
        }
        let is_same = before
            .as_ref()
            .is_some_and(|b| b.blocks == number.blocks && b.qr == number.qr);
        if !is_same {
            self.draw_code(&number);
        }
        self.drawn.replace(Some(number));
    }

    fn draw_code(&self, number: &Number) {
        while let Some(old) = self.code.first_child() {
            self.code.remove(&old);
        }
        while let Some(old) = self.digits.first_child() {
            self.digits.remove(&old);
        }
        let with = &number.name;
        let label =
            format!("QR code of your safety number with {with}. They can scan it to verify.");
        #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
        let side = (CODE * self.context.scale()).round() as i32;
        let code = number.qr.as_deref();
        let code = code.and_then(|code| qr::code(qr::Said::Bytes(code), side, &label));
        self.code.set_visible(code.is_some());
        if let Some(code) = code {
            self.code.append(&code);
        }
        name(&self.digits, &format!("Safety number with {with}"));
        for block in &number.blocks {
            let digits = gtk::Label::new(Some(block));
            let block = gtk::FlowBoxChild::builder()
                .css_classes(["safety-block"])
                .child(&digits)
                .focusable(false)
                .build();
            self.digits.append(&block);
        }
    }

    /// The button came after the dialog. It takes the keyboard, though from no other button.
    fn take_focus(&self) {
        let focus = self.root.root().and_then(|window| window.focus());
        if focus.is_some_and(|focus| focus.is::<gtk::Button>()) {
            return;
        }
        if !self.change.grab_focus() {
            self.fine.grab_focus();
        }
    }
}

/// The safety number with one person.
pub struct Verify {
    frame: Frame,
    viewer: Rc<Viewer>,
}

impl Verify {
    pub fn new(context: &Context, who: &ContactId) -> Rc<Self> {
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.say(VERIFY, None);
        frame.root.set_focusable(true);
        let with = context.clone();
        let viewer = Viewer::new(context, who, move || dismiss(&with));
        frame.body.append(&viewer.root);
        Rc::new(Self { frame, viewer })
    }
}

impl Dialog for Verify {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.frame.root.clone().upcast()
    }

    fn refresh(&self) -> bool {
        self.viewer.draw();
        true
    }
}

/// Asks what to do with a message that was held back.
pub struct Review {
    context: Context,
    frame: Frame,
    /// The message, and those it waits for.
    held: SafetyReview,
    list: gtk::Box,
    people: RefCell<Keyed<ContactId, PersonLine>>,
    error: Alert,
    /// The number the user looks at, in place of the list.
    viewer: RefCell<Option<Rc<Viewer>>>,
    looked_at: RefCell<Option<ContactId>>,
    cancel: gtk::Button,
    go_through: gtk::Button,
    next: gtk::Button,
    watching: Cell<Option<Subscription>>,
}

impl Review {
    pub fn new(
        context: &Context,
        chat: &ConversationId,
        nonce: &str,
        who: &[ContactId],
    ) -> Option<Rc<Self>> {
        let held = SafetyReview::new(&context.app, chat, nonce, who);
        if !held.is_possible() {
            return None;
        }
        let frame = Frame::new(Size::Small, gtk::AccessibleRole::Dialog);
        frame.root.set_focusable(true);
        let list = column("safety");
        let shield = gtk::Box::builder()
            .css_classes(["safety-shield"])
            .halign(gtk::Align::Start)
            .build();
        let icon = Icon::new(Shape::ShieldCheck, 24);
        icon.set_hexpand(true);
        shield.append(&icon);
        list.append(&shield);
        let people = column("safety-people");
        people.set_accessible_role(gtk::AccessibleRole::List);
        name(&people, "People whose safety number changed");
        list.append(&people);
        let error = Alert::new();
        list.append(&error.0);
        frame.body.append(&list);
        let cancel = button("Cancel", Variant::Ghost);
        let go_through = button("Review", Variant::Secondary);
        let next = button("", Variant::Primary);
        frame.end_with(&[&cancel, &go_through, &next]);
        let this = Rc::new(Self {
            context: context.clone(),
            frame,
            held,
            list,
            people: RefCell::new(Keyed::new(people)),
            error,
            viewer: RefCell::default(),
            looked_at: RefCell::default(),
            cancel,
            go_through,
            next,
            watching: Cell::default(),
        });
        this.listen();
        this.draw();
        Some(this)
    }

    fn listen(self: &Rc<Self>) {
        let with = Rc::downgrade(self);
        let changed = self.held.changed().subscribe(move |()| {
            if let Some(this) = with.upgrade() {
                this.draw();
            }
        });
        self.watching.set(Some(changed));
        let pressed = |button: &gtk::Button, then: fn(&Rc<Self>)| {
            let with: Weak<Self> = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = with.upgrade().filter(|this| !this.held.is_busy()) {
                    then(&this);
                }
            });
        };
        pressed(&self.cancel, |this| {
            if !this.go_back() {
                dismiss(&this.context);
            }
        });
        pressed(&self.go_through, |this| {
            this.held.review();
            // The button is gone: on to the first of them.
            let people = this.people.borrow();
            if let Some((_, first)) = people.shown().first() {
                first.look.grab_focus();
            }
        });
        pressed(&self.next, |this| {
            if this.held.view().sends {
                let context = this.context.clone();
                this.held.send(move || dismiss(&context));
            } else {
                this.held.reviewed();
                this.cancel.grab_focus();
            }
        });
    }

    fn look_at(self: &Rc<Self>, who: &ContactId) {
        if self.held.is_busy() {
            return;
        }
        let with = Rc::downgrade(self);
        let viewer = Viewer::new(&self.context, who, move || {
            if let Some(this) = with.upgrade() {
                this.go_back();
            }
        });
        // The button that was pressed goes.
        self.frame.root.grab_focus();
        self.frame.body.append(&viewer.root);
        self.viewer.replace(Some(viewer));
        self.looked_at.replace(Some(who.clone()));
        self.draw();
    }

    /// From the number to the list. False if there was none.
    fn go_back(self: &Rc<Self>) -> bool {
        let Some(viewer) = self.viewer.take() else {
            return false;
        };
        let who = self.looked_at.take();
        self.draw();
        let people = self.people.borrow();
        let mut lines = people.shown().iter();
        match lines.find(|(id, _)| Some(id) == who.as_ref()) {
            Some((_, line)) => line.look.grab_focus(),
            None => self.cancel.grab_focus(),
        };
        self.frame.body.remove(&viewer.root);
        true
    }

    fn draw(self: &Rc<Self>) {
        let view = self.held.view();
        let looks = self.viewer.borrow().is_some();
        self.list.set_visible(!looks);
        self.next.set_visible(!looks);
        self.go_through.set_visible(!looks && view.can_review);
        if looks {
            self.frame.say(VERIFY, None);
            self.cancel.set_label("Back");
        } else {
            let Changes { description, .. } = &view;
            self.frame.say("Safety Number Changes", Some(description));
            self.cancel.set_label("Cancel");
        }
        let people = view.people.iter().map(|one| (one.who.clone(), one));
        self.people
            .borrow_mut()
            .show(people, |one| PersonLine::new(self, one));
        self.next.set_label(view.next);
        for button in [&self.cancel, &self.go_through, &self.next] {
            set_busy(button, view.is_busy);
        }
        self.error.say(view.failure);
    }
}

struct PersonLine {
    root: gtk::Box,
    avatar: Avatar,
    name: gtk::Label,
    about: gtk::Label,
    look: gtk::Button,
}

impl PersonLine {
    fn new(review: &Rc<Review>, one: &Changed) -> Self {
        let avatar = Avatar::new(&review.context.portraits, 32);
        let (called, about) = (line("safety-name"), line("safety-about"));
        let text = column("text");
        text.set_valign(gtk::Align::Center);
        text.append(&called);
        text.append(&about);
        let look = button("View", Variant::Ghost);
        look.add_css_class("small");
        look.set_valign(gtk::Align::Center);
        let (with, who) = (Rc::downgrade(review), one.who.clone());
        look.connect_clicked(move |_| {
            if let Some(review) = with.upgrade() {
                review.look_at(&who);
            }
        });
        let root = gtk::Box::builder()
            .css_classes(["safety-person"])
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        root.append(&avatar.root);
        root.append(&text);
        root.append(&look);
        Self {
            root,
            avatar,
            name: called,
            about,
            look,
        }
    }
}

impl Drawn<Changed> for PersonLine {
    fn root(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn draw(&self, now: &Changed) {
        self.avatar.draw(&now.face);
        self.name.set_text(&now.name);
        self.about
            .set_text(now.about.as_deref().unwrap_or_default());
        self.about.set_visible(now.about.is_some());
        let label = format!("View safety number with {}", now.name);
        name(&self.look, &label);
    }
}

/// [`Dialog`] has no way to get at the `Rc` it is in.
pub struct Reviewing(pub Rc<Review>);

impl Dialog for Reviewing {
    fn frame(&self) -> &Frame {
        &self.0.frame
    }

    fn first(&self) -> gtk::Widget {
        self.0.cancel.clone().upcast()
    }

    fn refresh(&self) -> bool {
        let viewer = self.0.viewer.borrow().clone();
        if let Some(viewer) = viewer {
            viewer.draw();
        }
        self.0.draw();
        self.0.held.is_possible()
    }

    fn is_busy(&self) -> bool {
        self.0.held.is_busy()
    }

    fn turn_back(&self) -> bool {
        self.0.go_back()
    }
}
