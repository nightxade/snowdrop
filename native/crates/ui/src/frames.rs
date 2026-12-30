//! What is done from frame to frame.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_core::working::Working;

/// Does `step` before the layout of each frame until it breaks. The app is at something meanwhile,
/// but only while `widget` can be seen: no frame comes to what can't.
pub fn each_frame<W: IsA<gtk::Widget>>(
    widget: &W,
    step: impl Fn(&W, &gdk::FrameClock) -> glib::ControlFlow + 'static,
) {
    let working = Rc::new(RefCell::new(widget.is_mapped().then(Working::begin)));
    let (seen, hidden) = (Rc::clone(&working), Rc::clone(&working));
    let watched = Cell::new(Some([
        widget.connect_map(move |_| {
            seen.replace(Some(Working::begin()));
        }),
        widget.connect_unmap(move |_| {
            hidden.take();
        }),
    ]));
    widget.add_tick_callback(move |widget, clock| {
        let goes_on = step(widget, clock);
        if goes_on.is_break() {
            working.take();
            for id in watched.take().into_iter().flatten() {
                widget.disconnect(id);
            }
        }
        goes_on
    });
}
