//! What opens over the window and closes by itself: menus and the emoji picker.

use std::cell::Cell;

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_view::menu::Item;

use crate::behind::Behind;
use crate::context::Context;
use crate::controls::{Variant, button};
use crate::icon::Icon;
use crate::keys;
use crate::menu::shape_of;
use crate::parts::{holds_focus, name, row};

/// Between a menu and its button, in px.
pub const GAP: i32 = 6;

/// Where it opens.
#[derive(Clone, Copy)]
pub enum At {
    /// At a point in what it belongs to.
    Point(f64, f64),
    Below,
    /// Below, and ending where it ends.
    BelowEnd,
    Beside,
    /// Above, so far away.
    Above(i32),
    /// Above, and ending where it ends.
    AboveEnd(i32),
    /// On the other side of it, so far away.
    Before(i32),
}

/// What a picker leaves of the window's width, and how much of the height it takes at most.
const BESIDE: f64 = 24.0;
const TALLEST: f64 = 0.6;
/// It is never lower than this, at 100%, in px.
const LOWEST: f64 = 200.0;
/// The shadow above and below it, in px. Some displays count it as a part of what they place.
const SHADOW: f64 = 96.0;

/// How high something can be that opens there. GTK closes at once what fits neither above nor
/// below; it only moves what is beside.
fn room(window: &gtk::Window, from: &gtk::Widget, at: At) -> f64 {
    let height = f64::from(window.height());
    let gap = match at {
        At::Below | At::BelowEnd => GAP,
        At::Above(gap) | At::AboveEnd(gap) => gap,
        At::Point(..) | At::Beside | At::Before(_) => return height,
    };
    let Some(place) = from.compute_bounds(window) else {
        return height;
    };
    let above = f64::from(place.y());
    let below = height - above - f64::from(place.height());
    above.max(below) - f64::from(gap)
}

/// A popover to pick something from, of one size whatever is in it: `size` at 100%, in px, where
/// the window has the room.
pub fn picker(
    context: &Context,
    from: &gtk::Widget,
    at: At,
    label: &str,
    class: &str,
    size: (f64, f64),
) -> Option<gtk::Popover> {
    let window = from.root().and_downcast::<gtk::Window>()?;
    let popover = gtk::Popover::builder()
        .css_classes(["picker", class])
        .accessible_role(gtk::AccessibleRole::Dialog)
        .has_arrow(false)
        .build();
    crate::cursor::follow(&popover);
    name(&popover, label);
    let scale = context.scale();
    let (width, height) = (f64::from(window.width()), f64::from(window.height()));
    #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
    let px = |at: f64| at.round() as i32;
    let room = room(&window, from, at) - SHADOW;
    let tallest = (height * TALLEST).min(room).max(LOWEST * scale);
    popover.set_size_request(
        px((size.0 * scale).min(width - BESIDE * scale)),
        px((size.1 * scale).min(tallest)),
    );
    Some(popover)
}

/// A popover to read something in and choose from, as large as what is in it.
pub fn sheet(label: &str, child: &impl IsA<gtk::Widget>) -> gtk::Popover {
    let popover = gtk::Popover::builder()
        .css_classes(["picker"])
        .accessible_role(gtk::AccessibleRole::Dialog)
        .has_arrow(false)
        .child(child)
        .build();
    crate::cursor::follow(&popover);
    name(&popover, label);
    popover
}

/// A button for `item` in `popover`, which it closes first where it opens something else.
pub fn button_for(
    popover: &gtk::Popover,
    context: &Context,
    item: &Item,
    variant: Variant,
    closes: bool,
) -> gtk::Button {
    let button = button("", variant);
    let is_main = matches!(variant, Variant::Primary);
    if !is_main {
        button.add_css_class("small");
    }
    let line = row(&[]);
    if let Some(icon) = item.icon {
        let size = if is_main { 16 } else { 14 };
        line.append(&Icon::new(shape_of(icon), size));
    }
    line.append(&gtk::Label::new(Some(&item.label)));
    button.set_child(Some(&line));
    name(&button, &item.label);
    let (context, choice) = (context.clone(), item.choice.clone());
    let popover = popover.downgrade();
    button.connect_clicked(move |_| {
        if let Some(popover) = popover.upgrade().filter(|_| closes) {
            // First, so that a dialog gives the focus back to the chat and not to this.
            popover.popdown();
        }
        context.choose(&choice);
    });
    button
}

/// Gives the first thing in an open popover the focus, unless GTK did. Says whether one has it.
pub fn begin(popover: &gtk::Popover) -> bool {
    let Some(child) = popover.child().filter(|_| popover.is_mapped()) else {
        return false;
    };
    holds_focus(&child) || child.child_focus(gtk::DirectionType::TabForward)
}

/// While it lives, a widget has no tooltip: that would lie over what the widget opened.
struct Quiet(Option<glib::WeakRef<gtk::Widget>>);

impl Quiet {
    fn new(widget: &gtk::Widget) -> Self {
        Self(widget.has_tooltip().then(|| {
            widget.set_has_tooltip(false);
            widget.downgrade()
        }))
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        if let Some(widget) = self.0.as_ref().and_then(glib::WeakRef::upgrade) {
            widget.set_has_tooltip(true);
        }
    }
}

/// Opens `popover` at `from`. `closed` is called when it closed, whatever closed it, with the
/// focus back where it was; what the popover is made of may live in there. Says whether it opened.
pub fn open(
    popover: &gtk::Popover,
    context: &Context,
    from: &gtk::Widget,
    at: At,
    closed: impl FnOnce() + 'static,
) -> bool {
    let Some(window) = from.root().and_downcast::<gtk::Window>() else {
        return false;
    };
    // Not on what it belongs to, which may go while it is open.
    let Some(shell) = window.child() else {
        return false;
    };
    let Some(place) = from.compute_bounds(&shell) else {
        return false;
    };
    #[allow(clippy::cast_possible_truncation, reason = "a place in a window")]
    let px = |at: f64| at.round() as i32;
    let (x, y) = (f64::from(place.x()), f64::from(place.y()));
    let around = match at {
        At::Point(in_x, in_y) => gdk::Rectangle::new(px(x + in_x), px(y + in_y), 1, 1),
        At::Below | At::BelowEnd | At::Beside | At::Above(_) | At::AboveEnd(_) | At::Before(_) => {
            gdk::Rectangle::new(
                px(x),
                px(y),
                px(place.width().into()),
                px(place.height().into()),
            )
        }
    };
    keys::listen_in(popover, &window, context);
    popover.set_parent(&shell);
    popover.set_pointing_to(Some(&around));
    let (side, offset) = match at {
        At::Point(..) => (gtk::PositionType::Bottom, (0, 0)),
        At::Below | At::BelowEnd => (gtk::PositionType::Bottom, (0, GAP)),
        At::Beside => (gtk::PositionType::Right, (GAP, 0)),
        At::Above(gap) | At::AboveEnd(gap) => (gtk::PositionType::Top, (0, -gap)),
        At::Before(gap) => (gtk::PositionType::Left, (-gap, 0)),
    };
    popover.set_position(side);
    popover.set_offset(offset.0, offset.1);
    match at {
        At::Beside | At::Before(_) => popover.set_valign(gtk::Align::Start),
        At::BelowEnd | At::AboveEnd(_) => popover.set_halign(gtk::Align::End),
        At::Point(..) | At::Below | At::Above(_) => popover.set_halign(gtk::Align::Start),
    }

    let behind = Behind::new(&context.around(), &shell);
    behind.note_opener();
    if gtk::prelude::GtkWindowExt::focus(&window).is_none() {
        behind.set_opener(from);
    }
    let quiet = Quiet::new(from);
    let closed = Cell::new(Some((closed, quiet)));
    popover.connect_closed(move |popover| {
        let Some((closed, quiet)) = closed.take() else {
            return;
        };
        drop(quiet);
        behind.give_back();
        closed();
        let popover = popover.clone();
        // Not while it is still closing.
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
    true
}

/// Closes `popover` because what it is about goes. Not while that is on its way out: the focus goes
/// to what is there then.
pub fn close_soon(popover: &gtk::Popover) {
    let of = popover.downgrade();
    glib::idle_add_local_once(move || {
        if let Some(popover) = of.upgrade() {
            popover.popdown();
        }
    });
}

/// Whether something is open over `window`, also what leaves the keyboard where it was.
pub fn is_any_open(window: &gtk::Window) -> bool {
    let first = window.child().and_then(|shell| shell.first_child());
    let mut children = std::iter::successors(first, WidgetExt::next_sibling);
    children.any(|child| child.is::<gtk::Popover>() && child.is_visible())
}

/// Closes what is open in `window`, so that a shortcut does not act behind it.
pub fn close_all(window: &gtk::Window) {
    let mut child = window.child().and_then(|shell| shell.first_child());
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Some(open) = widget.downcast_ref::<gtk::Popover>() {
            open.popdown();
        }
    }
}
