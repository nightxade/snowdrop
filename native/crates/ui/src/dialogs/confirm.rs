//! Asks before something in the settings is done, then does it. A question about a chat or a
//! message is [`super::question`].

use std::cell::Cell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use gtk::prelude::*;

use crate::context::Context;
use crate::controls::{Alert, Variant, button, set_busy};
use crate::modal::{Dialog, Frame, Size};

/// What is asked.
pub struct Ask<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub confirm: &'static str,
    /// While it is being done.
    pub busy: &'static str,
    pub manner: Manner,
}

/// How much there is to lose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manner {
    /// Something, so Enter does no harm by accident.
    Careful,
    /// It is gone for good.
    Danger,
}

/// What comes after it was done.
pub enum Next {
    Close,
    Open(Rc<dyn Dialog>),
    /// Everything ends with it: nothing can be done here until then.
    End,
}
type Run = Box<dyn Fn() -> LocalBoxFuture<'static, Result<Next, String>>>;

pub struct Confirm {
    context: Context,
    frame: Frame,
    cancel: gtk::Button,
    go_on: gtk::Button,
    error: Alert,
    labels: [&'static str; 2],
    busy: Cell<bool>,
    run: Run,
}

/// Asks, over the settings. What `run` gives as an error is said, and the question stays.
pub fn ask(
    context: &Context,
    ask: &Ask<'_>,
    run: impl Fn() -> LocalBoxFuture<'static, Result<(), String>> + 'static,
) {
    ask_then(context, ask, move || {
        let done = run();
        Box::pin(async move { done.await.map(|()| Next::Close) })
    });
}

/// The same, where it can lead to another dialog.
pub fn ask_then(
    context: &Context,
    ask: &Ask<'_>,
    run: impl Fn() -> LocalBoxFuture<'static, Result<Next, String>> + 'static,
) {
    let (role, variant) = if ask.manner == Manner::Danger {
        (gtk::AccessibleRole::AlertDialog, Variant::Danger)
    } else {
        (gtk::AccessibleRole::Dialog, Variant::Primary)
    };
    let frame = Frame::new(Size::Small, role);
    frame.say(ask.title, Some(ask.body));
    let error = Alert::new();
    frame.body.append(&error.0);
    let cancel = button("Cancel", Variant::Ghost);
    let confirm = button(ask.confirm, variant);
    frame.end_with(&[&cancel, &confirm]);
    let this = Rc::new(Confirm {
        context: context.clone(),
        frame,
        cancel,
        go_on: confirm,
        error,
        labels: [ask.confirm, ask.busy],
        busy: Cell::default(),
        run: Box::new(run),
    });
    let with = Rc::downgrade(&this);
    this.cancel.connect_clicked(move |_| {
        if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
            this.context.over.close();
        }
    });
    let with = Rc::downgrade(&this);
    this.go_on.connect_clicked(move |_| {
        if let Some(this) = with.upgrade().filter(|this| !this.busy.get()) {
            this.go();
        }
    });
    context.over.open(this);
}

impl Confirm {
    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.go_on.set_label(self.labels[usize::from(busy)]);
        for button in [&self.cancel, &self.go_on] {
            set_busy(button, busy);
        }
    }

    fn go(self: &Rc<Self>) {
        self.set_busy(true);
        self.error.say(None);
        let (this, work) = (Rc::clone(self), (self.run)());
        let work = async move {
            let done = work.await;
            if matches!(done, Ok(Next::End)) {
                return;
            }
            this.set_busy(false);
            match done {
                Ok(next) => {
                    this.context.over.close();
                    if let Next::Open(next) = next {
                        this.context.over.open(next);
                    }
                }
                Err(why) => this.error.say(Some(&why)),
            }
        };
        self.context.app.app().runtime.spawn(work).detach();
    }
}

impl Dialog for Confirm {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.cancel.clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        self.busy.get()
    }
}
