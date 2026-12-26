//! What the app says in passing, in the corner of the window.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::stores::ui::{Toast, ToastId, ToastKind};
use snowdrop_core::{Subscription, Timer};
use snowdrop_domain::ids::Millis;

use crate::context::Context;
use crate::icon::{Icon, Shape};

/// How many show at once.
const SHOWN: usize = 4;

const fn stays(kind: ToastKind) -> Duration {
    match kind {
        ToastKind::Error => Duration::from_secs(8),
        ToastKind::Info | ToastKind::Success => Duration::from_millis(4500),
    }
}

pub struct Toasts {
    pub root: gtk::Box,
    _list: Rc<List>,
    _watching: Subscription,
}

struct List {
    context: Context,
    root: gtk::Box,
    /// The oldest first, as they are on screen.
    shown: RefCell<Vec<Shown>>,
    /// The pointer or the keyboard is on them: none goes away by itself.
    held: Cell<bool>,
    /// Where the focus was before it came here.
    before: glib::WeakRef<gtk::Widget>,
}

struct Shown {
    id: ToastId,
    root: gtk::Box,
    /// How long it still stays, as of `since`.
    left: Duration,
    since: Millis,
    going: Option<Timer>,
}

impl Toasts {
    pub fn new(context: &Context) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .css_classes(["toasts"])
            .visible(false)
            .build();
        let list = Rc::new(List {
            context: context.clone(),
            root: root.clone(),
            shown: RefCell::default(),
            held: Cell::new(false),
            before: glib::WeakRef::new(),
        });
        list.listen();
        let this = Rc::downgrade(&list);
        let watching = context.app.stores.ui.watch(
            |ui| ui.toasts().to_vec(),
            move |toasts| {
                if let Some(this) = this.upgrade() {
                    this.show(toasts);
                }
            },
        );
        Self {
            root,
            _list: list,
            _watching: watching,
        }
    }
}

impl List {
    fn show(self: &Rc<Self>, toasts: &[Toast]) {
        let toasts = &toasts[toasts.len().saturating_sub(SHOWN)..];
        let focused = {
            let shown = self.shown.borrow();
            shown.iter().position(|toast| has_focus(&toast.root))
        };
        let (kept, gone): (Vec<_>, Vec<_>) = self
            .shown
            .take()
            .into_iter()
            .partition(|shown| toasts.iter().any(|toast| toast.id == shown.id));
        let mut shown = kept;
        for toast in toasts {
            if !shown.iter().any(|shown| shown.id == toast.id) {
                let root = self.draw(toast);
                self.root.append(&root);
                let priority = match toast.kind {
                    ToastKind::Error => gtk::AccessibleAnnouncementPriority::High,
                    _ => gtk::AccessibleAnnouncementPriority::Medium,
                };
                self.root.announce(&toast.message, priority);
                let left = stays(toast.kind);
                shown.push(Shown {
                    id: toast.id,
                    root,
                    left,
                    since: self.now(),
                    going: self.goes_after(toast.id, left),
                });
            }
        }
        // Before any goes: the focus is never on something that is gone.
        if let Some(at) = focused
            && gone.iter().any(|toast| has_focus(&toast.root))
        {
            match shown.get(at).or(shown.last()) {
                Some(next) => {
                    next.root.grab_focus();
                }
                None => self.leave(),
            }
        }
        for toast in gone {
            self.root.remove(&toast.root);
        }
        self.root.set_visible(!shown.is_empty());
        if shown.is_empty() {
            self.held.set(false);
        }
        self.shown.replace(shown);
    }

    fn draw(self: &Rc<Self>, toast: &Toast) -> gtk::Box {
        let root = gtk::Box::builder()
            .css_classes(["toast"])
            .accessible_role(gtk::AccessibleRole::Status)
            .focusable(true)
            .build();
        let (kind, icon) = match toast.kind {
            ToastKind::Info => ("info", None),
            ToastKind::Success => ("success", Some(Shape::CircleCheck)),
            ToastKind::Error => ("error", Some(Shape::CircleAlert)),
        };
        root.add_css_class(kind);
        if let Some(icon) = icon {
            let icon = Icon::new(icon, 18);
            icon.set_valign(gtk::Align::Start);
            root.append(&icon);
        }
        let text = gtk::Label::builder()
            .css_classes(["title"])
            .label(&toast.message)
            .wrap(true)
            .max_width_chars(1)
            .hexpand(true)
            .xalign(0.0)
            .build();
        root.append(&text);
        if let Some(action) = &toast.action {
            let button = gtk::Button::builder()
                .css_classes(["action"])
                .label(&action.label)
                .valign(gtk::Align::Start)
                .build();
            let (this, id, run) = (Rc::downgrade(self), toast.id, Rc::clone(&action.run));
            button.connect_clicked(move |_| {
                run();
                dismiss(&this, id);
            });
            root.append(&button);
        }
        root
    }

    fn now(&self) -> Millis {
        self.context.app.app().runtime.now()
    }

    fn goes_after(self: &Rc<Self>, id: ToastId, time: Duration) -> Option<Timer> {
        let runtime = &self.context.app.app().runtime;
        let this = Rc::downgrade(self);
        let go = move || dismiss(&this, id);
        (!self.held.get()).then(|| runtime.after(time, go))
    }

    /// Their time stands still while the user is on them.
    fn hold(self: &Rc<Self>, held: bool) {
        if self.held.replace(held) == held {
            return;
        }
        let now = self.now();
        for toast in self.shown.borrow_mut().iter_mut() {
            if held {
                let gone = u64::try_from(now - toast.since).unwrap_or(0);
                toast.left = toast.left.saturating_sub(Duration::from_millis(gone));
            }
            toast.since = now;
            toast.going = self.goes_after(toast.id, toast.left);
        }
    }

    fn leave(&self) {
        if let Some(before) = self.before.upgrade() {
            before.grab_focus();
        }
    }

    fn listen(self: &Rc<Self>) {
        let pointer = gtk::EventControllerMotion::new();
        let focus = gtk::EventControllerFocus::new();
        let is_on = {
            let (pointer, focus) = (pointer.downgrade(), focus.downgrade());
            let this = Rc::downgrade(self);
            move || {
                if let (Some(pointer), Some(focus), Some(this)) =
                    (pointer.upgrade(), focus.upgrade(), this.upgrade())
                {
                    this.hold(pointer.contains_pointer() || focus.contains_focus());
                }
            }
        };
        let changed = is_on.clone();
        pointer.connect_contains_pointer_notify(move |_| changed());
        focus.connect_contains_focus_notify(move |_| is_on());
        self.root.add_controller(pointer);
        self.root.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| match this.upgrade() {
            Some(this) if key == gdk::Key::Escape => {
                this.leave();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        self.root.add_controller(keys);

        // What had the focus last that is not a toast.
        let this = Rc::downgrade(self);
        self.root.connect_root_notify(move |root| {
            let Some(window) = root.root().and_downcast::<gtk::Window>() else {
                return;
            };
            window.add_controller(goes_to_latest(&this));
            let this = Weak::clone(&this);
            window.connect_focus_widget_notify(move |window| {
                let focus = gtk::prelude::GtkWindowExt::focus(window);
                if let (Some(this), Some(focus)) = (this.upgrade(), focus)
                    && !focus.is_ancestor(&this.root)
                {
                    this.before.set(Some(&focus));
                }
            });
        });
    }
}

/// Alt+T, wherever the focus is.
fn goes_to_latest(list: &Weak<List>) -> gtk::ShortcutController {
    let list = Weak::clone(list);
    let go = gtk::CallbackAction::new(move |_, _| {
        let latest = list.upgrade().and_then(|list| {
            let shown = list.shown.borrow();
            shown.last().map(|toast| toast.root.clone())
        });
        latest.is_some_and(|toast| toast.grab_focus()).into()
    });
    let keys = gtk::KeyvalTrigger::new(gdk::Key::t, gdk::ModifierType::ALT_MASK);
    let controller = gtk::ShortcutController::new();
    controller.set_scope(gtk::ShortcutScope::Global);
    controller.add_shortcut(gtk::Shortcut::new(Some(keys), Some(go)));
    controller
}

fn dismiss(list: &Weak<List>, id: ToastId) {
    if let Some(list) = list.upgrade() {
        let ui = &list.context.app.stores.ui;
        ui.update(|ui| ui.dismiss_toast(id));
    }
}

fn has_focus(widget: &gtk::Box) -> bool {
    widget.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
}
