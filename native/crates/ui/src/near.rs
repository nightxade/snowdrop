//! Tells once that a widget came on screen, or nearly: what is far down a long list is not
//! fetched before somebody scrolls there.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{glib, graphene};

use crate::frames::each_frame;

/// How far outside of what is seen counts as near, in px.
const MARGIN: f32 = 120.0;

/// It stops watching when it is dropped.
pub struct Near(Rc<Inner>);

struct Inner {
    widget: glib::WeakRef<gtk::Widget>,
    then: RefCell<Option<Box<dyn FnOnce()>>>,
    /// What scrolls it, and what tells of that.
    scrolls: RefCell<Vec<(glib::Object, glib::SignalHandlerId)>>,
    is_looking: Cell<bool>,
}

impl Near {
    pub fn new(widget: &impl IsA<gtk::Widget>, then: impl FnOnce() + 'static) -> Self {
        let widget = widget.upcast_ref::<gtk::Widget>();
        let inner = Rc::new(Inner {
            widget: widget.downgrade(),
            then: RefCell::new(Some(Box::new(then))),
            scrolls: RefCell::default(),
            is_looking: Cell::new(false),
        });
        let on_map = widget.connect_map({
            let inner = Rc::downgrade(&inner);
            move |_| look_soon(&inner)
        });
        inner.follow(widget, on_map);
        if widget.is_mapped() {
            look_soon(&Rc::downgrade(&inner));
        }
        Self(inner)
    }
}

impl Drop for Near {
    fn drop(&mut self) {
        self.0.then.take();
        self.0.stop();
    }
}

impl std::fmt::Debug for Near {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Near").finish_non_exhaustive()
    }
}

/// Looks where it is once it is laid out.
fn look_soon(inner: &Weak<Inner>) {
    let Some(this) = inner.upgrade() else { return };
    let Some(widget) = this.widget.upgrade() else {
        return;
    };
    if this.is_looking.replace(true) {
        return;
    }
    let inner = Weak::clone(inner);
    let is_placed = Cell::new(false);
    each_frame(&widget, move |widget, _| {
        let Some(this) = inner.upgrade() else {
            return glib::ControlFlow::Break;
        };
        // This comes before the layout of a frame, so it takes the next one.
        if widget.is_mapped() && (!is_placed.replace(true) || widget.width() == 0) {
            return glib::ControlFlow::Continue;
        }
        this.is_looking.set(false);
        if widget.is_mapped() {
            this.look(widget, &inner);
        }
        glib::ControlFlow::Break
    });
}

impl Inner {
    fn follow(&self, on: &impl IsA<glib::Object>, id: glib::SignalHandlerId) {
        self.scrolls
            .borrow_mut()
            .push((on.upcast_ref::<glib::Object>().clone(), id));
    }

    fn stop(&self) {
        for (on, id) in self.scrolls.take() {
            on.disconnect(id);
        }
    }

    fn look(&self, widget: &gtk::Widget, inner: &Weak<Self>) {
        let scroller = widget.ancestor(gtk::ScrolledWindow::static_type());
        let scroller = scroller.and_downcast::<gtk::ScrolledWindow>();
        if scroller.as_ref().is_none_or(|s| is_near(widget, s)) {
            self.stop();
            if let Some(then) = self.then.take() {
                then();
            }
            return;
        }
        // The first is the one that says it is on show.
        if let Some(scroller) = scroller.filter(|_| self.scrolls.borrow().len() == 1) {
            let moves = scroller.vadjustment();
            for signal in ["value-changed", "changed"] {
                let inner = Weak::clone(inner);
                let id = moves.connect_local(signal, false, move |_| {
                    look_soon(&inner);
                    None
                });
                self.follow(&moves, id);
            }
        }
    }
}

fn is_near(widget: &gtk::Widget, scroller: &gtk::ScrolledWindow) -> bool {
    let seen = graphene::Rect::new(
        0.0,
        -MARGIN,
        pixels(scroller.width()),
        pixels(scroller.height()) + 2.0 * MARGIN,
    );
    let place = widget.compute_bounds(scroller);
    place.is_none_or(|place| place.intersection(&seen).is_some())
}

#[allow(clippy::cast_precision_loss, reason = "a side of a window")]
fn pixels(side: i32) -> f32 {
    side as f32
}
