//! What stands below the messages of the open chat.

mod composer;
mod levels;
mod mode;
mod recorder;
mod request;
mod tray;

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::ui::Modal;
use snowdrop_view::Foot as Shows;

use super::Here;
use crate::modal::dismiss;
pub use composer::Composer;
use request::RequestBar;

/// What is below the messages, for the rest of the window.
pub trait Below {
    /// Gives the focus to the field, or to the messages where nothing can be written.
    fn focus(&self);
    fn contains(&self, widget: &gtk::Widget) -> bool;
    /// A voice note is being recorded.
    fn is_recording(&self) -> bool;
    /// Does something with the composer, if there is one. Says whether there is.
    fn on_composer(&self, act: &dyn Fn(&Composer)) -> bool;
    /// Types what was pressed into the field, if there is one.
    fn type_into(&self, keys: &gtk::EventControllerKey) -> bool;
}

pub struct Foot {
    pub root: gtk::Box,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

struct Inner {
    here: Here,
    root: gtk::Box,
    part: RefCell<Part>,
}

#[derive(Default)]
enum Part {
    #[default]
    Nothing,
    Composer(Composer),
    Request(RequestBar, bool),
    Notice(bool),
}

/// What had the focus in a part that goes.
enum Held {
    Composer,
    Button(gtk::glib::GString),
}

impl Foot {
    pub fn new(here: &Here) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let inner = Rc::new(Inner {
            here: here.clone(),
            root: root.clone(),
            part: RefCell::default(),
        });
        let (shows, mut watching) = Shows::follow(&here.context.app, &here.chat);
        let this = Rc::downgrade(&inner);
        watching.push(shows.watch(Option::clone, move |shows| {
            if let Some(this) = this.upgrade() {
                this.draw(shows.as_ref());
            }
        }));
        Self {
            root,
            inner,
            _watching: watching,
        }
    }

    pub fn below(&self) -> Rc<dyn Below> {
        Rc::new(Rc::downgrade(&self.inner))
    }
}

impl Inner {
    fn draw(&self, shows: Option<&Shows>) {
        // Already there, as another one or as it is.
        match (&*self.part.borrow(), shows) {
            (Part::Composer(_), Some(Shows::Composer)) | (Part::Nothing, None) => return,
            (Part::Request(bar, blocked), Some(Shows::Request(request)))
                if *blocked == request.blocked =>
            {
                bar.draw(request);
                return;
            }
            (Part::Notice(left), Some(now @ (Shows::Left | Shows::AdminsOnly)))
                if *left == (*now == Shows::Left) =>
            {
                return;
            }
            _ => {}
        }
        self.close_what_is_open(shows);
        let held = self.held();
        let part = match shows {
            None => Part::Nothing,
            Some(Shows::Composer) => Part::Composer(Composer::new(&self.here)),
            Some(Shows::Request(request)) => {
                Part::Request(RequestBar::new(&self.here, request), request.blocked)
            }
            Some(Shows::Left) => Part::Notice(true),
            Some(Shows::AdminsOnly) => Part::Notice(false),
        };
        let root: Option<gtk::Box> = match &part {
            Part::Nothing => None,
            Part::Composer(composer) => Some(composer.root.clone()),
            Part::Request(bar, _) => Some(bar.root.clone()),
            Part::Notice(left) => Some(request::notice(*left)),
        };
        let before = self.root.first_child();
        if let Some(root) = root {
            self.root.append(&root);
        }
        let gone = self.part.replace(part);
        // Before it goes, or GTK gives the focus to whatever is next.
        match held {
            Some(Held::Button(label)) => {
                let same = match &*self.part.borrow() {
                    Part::Request(bar, _) => bar.focus(&label),
                    _ => false,
                };
                if !same {
                    self.here.context.go_on_writing();
                }
            }
            Some(Held::Composer) => self.here.rows.focus_list(),
            None => {}
        }
        if let Some(before) = before {
            self.root.remove(&before);
        }
        drop(gone);
    }

    /// What was opened from here goes along with it.
    fn close_what_is_open(&self, now: Option<&Shows>) {
        match &*self.part.borrow() {
            Part::Composer(composer) => composer.close_picker(),
            // Its questions, once it was answered elsewhere.
            Part::Request(..) if !matches!(now, Some(Shows::Request(_))) => {
                let (context, here) = (&self.here.context, &self.here.chat);
                let asks = matches!(
                    context.app.stores.ui.get().modal(),
                    Some(
                        Modal::DeleteRequest { chat } | Modal::Block { chat, unblock: false }
                    ) if chat == here
                );
                if asks {
                    dismiss(context);
                }
            }
            _ => {}
        }
    }

    fn held(&self) -> Option<Held> {
        match &*self.part.borrow() {
            Part::Composer(_) => {
                let window = self.root.root().and_downcast::<gtk::Window>()?;
                let focus = gtk::prelude::GtkWindowExt::focus(&window)?;
                focus.is_ancestor(&self.root).then_some(Held::Composer)
            }
            Part::Request(bar, _) => bar.focused().map(Held::Button),
            Part::Nothing | Part::Notice(_) => None,
        }
    }

    fn focus(&self) {
        let is_there = match &*self.part.borrow() {
            Part::Composer(composer) => composer.focus(),
            _ => false,
        };
        if !is_there {
            self.here.rows.focus_list();
        }
    }
}

impl Below for Weak<Inner> {
    fn focus(&self) {
        if let Some(this) = self.upgrade() {
            this.focus();
        }
    }

    fn contains(&self, widget: &gtk::Widget) -> bool {
        self.upgrade()
            .is_some_and(|this| widget.is_ancestor(&this.root))
    }

    fn is_recording(&self) -> bool {
        self.upgrade().is_some_and(|this| {
            let part = this.part.borrow();
            matches!(&*part, Part::Composer(composer) if composer.is_recording())
        })
    }

    fn on_composer(&self, act: &dyn Fn(&Composer)) -> bool {
        let Some(this) = self.upgrade() else {
            return false;
        };
        match &*this.part.borrow() {
            Part::Composer(composer) => act(composer),
            _ => return false,
        }
        true
    }

    fn type_into(&self, keys: &gtk::EventControllerKey) -> bool {
        let Some(this) = self.upgrade() else {
            return false;
        };
        let field = match &*this.part.borrow() {
            Part::Composer(composer) => composer.field().clone(),
            _ => return false,
        };
        field.grab_focus() && keys.forward(&field)
    }
}
