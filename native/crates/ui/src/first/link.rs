//! The code to scan with the phone, and what goes with it.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::Modal;
use snowdrop_view::linking::{LONGEST_NAME, Linking, State, Step};

use super::{Card, Shown, back, said};
use crate::arrange::{Place, Plan, Scale, arranged, px};
use crate::context::Context;
use crate::controls::{Alert, Doer, Line, Variant, button, on_enter};
use crate::icon::{Icon, Shape};
use crate::parts::name;
use crate::passphrase::labelled;
use crate::qr;
use crate::style::Mark;

const FIRST: (&str, &str) = (
    "Link Snowdrop to your phone",
    "signal-cli is running but has no account yet. Link it to the Signal account on your phone, \
     the same way you’d add Signal Desktop. Your phone stays the main device.",
);
const AGAIN: (&str, &str) = (
    "Link Snowdrop again",
    "Link it to the same Signal account as before. Your messages stay on this computer.",
);
const STEPS: [&str; 3] = [
    "Open Signal on your phone.",
    "Go to <b>Settings → Linked devices → Link new device</b>.",
    "Point your phone at the code. Keep this window open until it finishes.",
];
/// The code and the room it is in.
const CODE: f64 = 208.0;
const FRAME: f64 = 224.0;

/// The code with what there is to say on its right, or below it where there is no room.
struct BesideCode(Scale);

const ACROSS: f64 = 32.0;
const LEAST: f64 = 240.0;

impl Plan for BesideCode {
    fn widths(&self, children: &[gtk::Widget]) -> (i32, i32) {
        let widths = children
            .iter()
            .map(|child| child.measure(gtk::Orientation::Horizontal, -1));
        widths.fold((0, 0), |(least, best), (min, nat, ..)| {
            (least.max(min), best + nat)
        })
    }

    fn places(&self, children: &[gtk::Widget], width: i32, _: Option<i32>) -> Vec<Place> {
        let [code, says] = children else {
            return Vec::new();
        };
        let height = |child: &gtk::Widget, wide| child.measure(gtk::Orientation::Vertical, wide).1;
        let scale = (self.0)();
        let across = px(ACROSS * scale);
        let side = code.measure(gtk::Orientation::Horizontal, -1).1;
        let beside = width - side - across;
        let (x, y, wide) = if beside >= px(LEAST * scale) {
            (side + across, 0, beside)
        } else {
            (0, side + across, width)
        };
        vec![
            Place {
                x: if y == 0 { 0 } else { (width - side) / 2 },
                y: 0,
                width: side,
                height: side,
            },
            Place {
                x,
                y,
                width: wide,
                height: height(says, wide),
            },
        ]
    }
}

pub struct Link {
    root: gtk::Box,
    parts: Rc<Parts>,
    _watching: Subscription,
}

struct Parts {
    context: Context,
    linking: Linking,
    card: Card,
    frame: gtk::Box,
    steps: gtk::Box,
    form: gtk::Box,
    line: Line,
    show: Doer,
    waiting: gtk::Box,
    status: Status,
    linking_as: gtk::Label,
    error: Alert,
    go_on: gtk::Button,
    sign_out: gtk::Button,
    cancel: gtk::Button,
    was: Cell<Option<std::mem::Discriminant<Step>>>,
}

/// An icon, and what is going on.
struct Status {
    root: gtk::Box,
    icon: Icon,
    says: gtk::Label,
}

impl Status {
    fn new() -> Self {
        let root = gtk::Box::builder()
            .css_classes(["first-status"])
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        let icon = Icon::new(Shape::Loader, 16);
        let says = said("first-status-text", "");
        says.set_hexpand(true);
        root.append(&icon);
        root.append(&says);
        Self { root, icon, says }
    }

    fn say(&self, is_done: bool, text: &str) {
        self.icon.set_shape(if is_done {
            Shape::CircleCheck
        } else {
            Shape::Loader
        });
        self.icon.mark("spinning", !is_done);
        self.root.mark("done", is_done);
        self.says.set_text(text);
        name(&self.root, text);
    }
}

/// What to do on the phone.
fn steps() -> gtk::Box {
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["link-steps"])
        .accessible_role(gtk::AccessibleRole::List)
        .build();
    for (at, step) in (1..).zip(STEPS) {
        let row = gtk::Box::builder()
            .css_classes(["link-step"])
            .accessible_role(gtk::AccessibleRole::ListItem)
            .build();
        let number = said("link-step-number", &format!("{at}."));
        number.set_valign(gtk::Align::Start);
        row.append(&number);
        let text = said("link-step-text", "");
        text.set_markup(step);
        text.set_hexpand(true);
        row.append(&text);
        list.append(&row);
    }
    list
}

impl Link {
    pub fn new(context: &Context, is_again: bool) -> Self {
        let linking = Linking::new(&context.app, is_again);
        let (title, about) = if is_again { AGAIN } else { FIRST };
        let card = Card::new(None, title, about);
        card.root.hook("link-device");
        let with = context.clone();
        let body = arranged("link-body", BesideCode(Rc::new(move || with.scale())));
        let side = px(FRAME * context.scale());
        let frame = gtk::Box::builder()
            .css_classes(["link-code"])
            .width_request(side)
            .height_request(side)
            .build();
        body.append(&frame);
        let says = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["link-side"])
            .build();
        body.append(&says);
        card.add(&body);

        let steps = steps();
        says.append(&steps);
        let line = Line::new("Device name", "");
        line.say(Some("Shown in Signal’s list of linked devices."), false);
        line.text
            .set_max_length(i32::try_from(LONGEST_NAME).unwrap_or(i32::MAX));
        let field = labelled("Device name", &line);
        field.set_hexpand(true);
        let show = Doer::new(Shape::RotateCw, "Show code", Variant::Primary);
        let form = super::form(&field, &show.button);
        says.append(&form);
        let waiting = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-waiting"])
            .build();
        let status = Status::new();
        waiting.append(&status.root);
        let linking_as = said("link-as", "");
        let change = gtk::Button::builder()
            .label("Change name")
            .css_classes(["inline-link"])
            .valign(gtk::Align::Center)
            .build();
        let named = gtk::Box::builder().css_classes(["link-name"]).build();
        named.append(&linking_as);
        named.append(&change);
        waiting.append(&named);
        says.append(&waiting);
        let error = card.error.clone();
        says.append(&error.0);
        let go_on = button("Continue to conversations", Variant::Primary);
        let sign_out = button("Sign out first…", Variant::Secondary);
        for button in [&go_on, &sign_out] {
            button.set_halign(gtk::Align::Start);
            says.append(button);
        }

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["first-column"])
            .build();
        root.append(&card.root);
        let cancel = back("Cancel");
        root.append(&cancel);

        let parts = Rc::new(Parts {
            context: context.clone(),
            linking,
            card,
            frame,
            steps,
            form,
            line,
            show,
            waiting,
            status,
            linking_as,
            error,
            go_on,
            sign_out,
            cancel,
            was: Cell::default(),
        });
        parts.listen(&change);
        let with = Rc::downgrade(&parts);
        let watching = parts.linking.state().watch(Clone::clone, move |state| {
            if let Some(parts) = with.upgrade() {
                parts.draw(state);
            }
        });
        Self {
            root,
            parts,
            _watching: watching,
        }
    }
}

impl Parts {
    fn listen(self: &Rc<Self>, change: &gtk::Button) {
        let on = |act: fn(&Self)| {
            let with = Rc::downgrade(self);
            move || {
                if let Some(parts) = with.upgrade() {
                    act(&parts);
                }
            }
        };
        let start = on(|parts| parts.linking.start());
        on_enter(&self.form, start.clone());
        self.show.on_press(move |_| start());
        let with = Rc::downgrade(self);
        self.line.on_change(move |name| {
            if let Some(parts) = with.upgrade() {
                parts.linking.rename(name);
            }
        });
        let edit = on(|parts| parts.linking.edit());
        change.connect_clicked(move |_| edit());
        let go_on = on(|parts| parts.linking.go_on());
        self.go_on.connect_clicked(move |_| go_on());
        let cancel = on(|parts| parts.linking.give_up());
        self.cancel.connect_clicked(move |_| cancel());
        let sign_out = on(|parts| {
            let ui = parts.context.app.stores.ui.clone();
            parts.linking.give_up();
            ui.update(|ui| ui.open_modal(Modal::SignOut));
        });
        self.sign_out.connect_clicked(move |_| sign_out());
    }

    fn draw(&self, state: &State) {
        let State { name, step } = state;
        self.line.set_text(name);
        let can_start = self.linking.is_possible() && !name.trim().is_empty();
        self.show.button.set_sensitive(can_start);
        let now = std::mem::discriminant(step);
        if self.was.replace(Some(now)) == Some(now) {
            return;
        }
        let is_naming = matches!(step, Step::Naming | Step::Failed { .. });
        let had_focus = crate::parts::holds_focus(&self.card.root);
        self.draw_code(step);
        self.steps.set_visible(!matches!(step, Step::Linked(_)));
        let has_failed = matches!(step, Step::Failed { .. });
        self.show.say(if has_failed {
            "Get a new code"
        } else {
            "Show code"
        });
        self.show.show_icon(has_failed);
        self.linking_as.set_markup(&format!(
            "Linking as <b>{}</b>.",
            gtk::glib::markup_escape_text(name)
        ));
        let warning = match step {
            Step::Linked(warning) => warning.as_deref(),
            _ => None,
        };
        let is_other = self.linking.is_again()
            && matches!(
                step,
                Step::Failed {
                    is_other_account: true,
                    ..
                }
            );
        self.say(name, step);
        self.go_on.set_visible(warning.is_some());
        self.sign_out.set_visible(is_other);
        // Once it is linked there is nothing left to give up.
        let is_linked = matches!(step, Step::Linked(_));
        self.cancel
            .set_visible(self.linking.is_again() && !is_linked);
        let first: Option<gtk::Widget> = match step {
            Step::Naming => Some(self.line.text.clone().upcast()),
            Step::Failed { .. } => Some(self.show.button.clone().upcast()),
            Step::Linked(Some(_)) => Some(self.go_on.clone().upcast()),
            _ => None,
        };
        if !is_naming && first.is_none() && had_focus {
            // What had it goes, and what comes does something else.
            if let Some(window) = self.card.root.root() {
                window.set_focus(None::<&gtk::Widget>);
            }
        }
        self.form.set_visible(is_naming);
        if let Some(first) = first {
            first.grab_focus();
        }
    }

    fn say(&self, name: &str, step: &Step) {
        let (title, about) = match step {
            Step::Linked(_) => (
                "Snowdrop is linked",
                format!(
                    "Your phone lists this device as {name}. Your phone stays the main device."
                ),
            ),
            _ if self.linking.is_again() => (AGAIN.0, AGAIN.1.to_owned()),
            _ => (FIRST.0, FIRST.1.to_owned()),
        };
        self.card.say(title, &about);
        let status = match step {
            Step::Starting => Some("Asking signal-cli for a code…".to_owned()),
            Step::Waiting(_) => Some("Waiting for your phone…".to_owned()),
            Step::Linked(None) => Some(format!("Linked as {name}. Loading your conversations…")),
            _ => None,
        };
        self.waiting.set_visible(status.is_some());
        let is_linked = matches!(step, Step::Linked(_));
        if let Some(named) = self.linking_as.parent() {
            named.set_visible(!is_linked);
        }
        self.status.say(is_linked, &status.unwrap_or_default());
        let error = match step {
            _ if !self.linking.is_possible() => Some("This backend can’t link devices.".to_owned()),
            Step::Failed {
                has_expired: true, ..
            } => Some(
                "The code wasn’t scanned in time. Get a new one and scan it within a minute or two."
                    .to_owned(),
            ),
            Step::Failed {
                why,
                is_other_account: true,
                ..
            } => Some(why.clone()),
            Step::Failed { why, .. } => Some(format!("signal-cli said: {why}")),
            Step::Linked(warning) => warning.clone(),
            _ => None,
        };
        self.error.say(error.as_deref());
    }

    fn draw_code(&self, step: &Step) {
        while let Some(child) = self.frame.first_child() {
            self.frame.remove(&child);
        }
        self.frame.mark("waiting", matches!(step, Step::Waiting(_)));
        let (shape, text, tone) = match step {
            Step::Waiting(address) => {
                let side = px(CODE * self.context.scale());
                let label = "QR code to scan with the Signal app on your phone";
                if let Some(code) = qr::code(qr::Said::Text(address), side, label) {
                    code.set_hexpand(true);
                    code.set_valign(gtk::Align::Center);
                    self.frame.append(&code);
                }
                return;
            }
            Step::Naming => (Shape::QrCode, "Your code appears here", "plain"),
            Step::Starting => (Shape::Loader, "Getting a code…", "plain"),
            Step::Linked(_) => (Shape::CircleCheck, "Linked", "success"),
            Step::Failed { has_expired, .. } => {
                let says = if *has_expired {
                    "Code expired"
                } else {
                    "Linking failed"
                };
                (Shape::TriangleAlert, says, "danger")
            }
        };
        let holder = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["link-placeholder"])
            .hexpand(true)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        holder.mark_as("tone", tone);
        let icon = Icon::new(shape, 28);
        icon.mark("spinning", shape == Shape::Loader);
        icon.set_halign(gtk::Align::Center);
        holder.append(&icon);
        holder.append(&gtk::Label::new(Some(text)));
        self.frame.append(&holder);
    }
}

impl Shown for Link {
    fn root(&self) -> &gtk::Box {
        &self.root
    }

    fn first(&self) -> Option<gtk::Widget> {
        Some(self.parts.line.text.clone().upcast())
    }
}
