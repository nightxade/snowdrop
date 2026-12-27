//! Dragging something of the window to another place in it. The pointer takes a picture of it
//! along; it stays where it is, dimmed, until it lands. This is not the system's drag and drop: it
//! never leaves the window, and is the same on every system.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::graphene::{Point, Rect};
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{gdk, glib};

use crate::context::Context;

/// How far the pointer goes before a press is no click, in px.
const FAR_ENOUGH: f64 = 6.0;
/// This close to the end of a list, in px, it scrolls,
const NEAR_END: f32 = 32.0;
/// at so many px in a second.
const SPEED: f64 = 480.0;

/// What is dragged. Every place is one in the window.
pub trait Carried {
    /// What the picture is of.
    fn shown(&self) -> gtk::Widget;
    /// The picture only goes up and down.
    fn is_upright(&self) -> bool {
        false
    }
    /// What scrolls when it comes to an end of it.
    fn scrolls(&self) -> Vec<gtk::ScrolledWindow>;
    /// The pointer is there.
    fn over(&self, at: Point);
    /// It is over, and what `over` showed is to go. Unless the user gave up, it was let go there.
    fn end(&self, dropped: Option<Point>);
}

struct Active {
    carried: Rc<dyn Carried>,
    /// The pointer.
    at: Point,
    keys: gtk::EventControllerKey,
    ticks: gtk::TickCallbackId,
}

#[derive(Default)]
struct State {
    layer: glib::WeakRef<Layer>,
    active: RefCell<Option<Active>>,
    scrolled_at: Cell<i64>,
}

/// How anything in the window is dragged.
#[derive(Clone, Default)]
pub struct Handle(Rc<State>);

impl Handle {
    /// Above everything it can be dragged over.
    pub fn layer(&self) -> Layer {
        let layer: Layer = glib::Object::builder()
            .property("can-target", false)
            .property("overflow", gtk::Overflow::Hidden)
            .build();
        self.0.layer.set(Some(&layer));
        layer
    }

    /// Gives up, as with Escape.
    pub fn cancel(&self) {
        self.end(false);
    }

    fn begin(&self, carried: Rc<dyn Carried>, from: Point) {
        self.cancel();
        let Some(layer) = self.0.layer.upgrade() else {
            return;
        };
        let (Some(root), shown) = (layer.root(), carried.shown()) else {
            return;
        };
        let Some(place) = shown.compute_bounds(&layer) else {
            return;
        };
        let image = gtk::WidgetPaintable::new(Some(&shown)).current_image();
        layer.imp().picture.replace(Some(Picture {
            image,
            place,
            from,
            is_upright: carried.is_upright(),
        }));

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = self.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_escape = key == gdk::Key::Escape;
            if is_escape {
                this.cancel();
            }
            is_escape.into()
        });
        root.add_controller(keys.clone());
        let this = self.clone();
        self.0.scrolled_at.set(0);
        let ticks = layer.add_tick_callback(move |_, clock| {
            this.scroll(clock.frame_time());
            glib::ControlFlow::Continue
        });
        self.0.active.replace(Some(Active {
            carried,
            at: from,
            keys,
            ticks,
        }));
    }

    fn go_to(&self, at: Point) {
        let carried = {
            let mut active = self.0.active.borrow_mut();
            let Some(active) = active.as_mut() else {
                return;
            };
            active.at = at;
            Rc::clone(&active.carried)
        };
        if let Some(layer) = self.0.layer.upgrade() {
            layer.imp().at.set(Some(at));
            layer.queue_draw();
        }
        carried.over(at);
    }

    fn end(&self, is_dropped: bool) {
        let Some(active) = self.0.active.take() else {
            return;
        };
        active.ticks.remove();
        if let Some(layer) = self.0.layer.upgrade() {
            layer.imp().picture.take();
            layer.imp().at.take();
            layer.queue_draw();
        }
        // It may be the one that runs now.
        let keys = active.keys;
        glib::idle_add_local_once(move || {
            if let Some(widget) = keys.widget() {
                widget.remove_controller(&keys);
            }
        });
        active.carried.end(is_dropped.then_some(active.at));
    }

    /// One frame of scrolling, while the pointer is at an end of a list.
    fn scroll(&self, now: i64) {
        let before = self.0.scrolled_at.replace(now);
        let active = self.0.active.borrow();
        let found = active
            .as_ref()
            .map(|active| (Rc::clone(&active.carried), active.at));
        drop(active);
        let Some((carried, at)) = found.filter(|_| before != 0) else {
            return;
        };
        for scroller in carried.scrolls() {
            let Some(room) = in_window(&scroller).filter(|room| room.contains_point(&at)) else {
                continue;
            };
            let (above, below) = (at.y() - room.y(), room.y() + room.height() - at.y());
            let toward = match (above < NEAR_END, below < NEAR_END) {
                (true, false) => -1.0,
                (false, true) => 1.0,
                _ => continue,
            };
            #[allow(clippy::cast_precision_loss, reason = "the time of a frame")]
            let seconds = (now - before) as f64 / 1e6;
            let moves = scroller.vadjustment();
            let was = moves.value();
            moves.set_value(was + toward * SPEED * seconds);
            if (moves.value() - was).abs() > f64::EPSILON {
                carried.over(at);
            }
        }
    }
}

/// Lets `widget` be dragged, whenever `carry` gives what that carries.
pub fn on_drag(
    widget: &impl IsA<gtk::Widget>,
    context: &Context,
    carry: impl Fn(&Context) -> Option<Rc<dyn Carried>> + 'static,
) {
    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    let is_ours: Rc<Cell<bool>> = Rc::default();
    let (with, ours) = (context.clone(), Rc::clone(&is_ours));
    drag.connect_drag_update(move |drag, x, y| {
        let Some(at) = pointer(drag) else { return };
        if ours.get() {
            with.drag.go_to(at);
            return;
        }
        if x.hypot(y) < FAR_ENOUGH {
            return;
        }
        let from = drag.start_point().and_then(|from| place(drag, from));
        let Some((from, carried)) = from.and_then(|from| Some((from, carry(&with)?))) else {
            return;
        };
        ours.set(true);
        // Then letting go is no click.
        drag.set_state(gtk::EventSequenceState::Claimed);
        with.drag.begin(carried, from);
        with.drag.go_to(from);
        with.drag.go_to(at);
    });
    let (with, ours) = (context.clone(), Rc::clone(&is_ours));
    drag.connect_drag_end(move |_, _, _| {
        if ours.replace(false) {
            with.drag.end(true);
        }
    });
    let with = context.clone();
    drag.connect_cancel(move |_, _| {
        if is_ours.replace(false) {
            with.drag.cancel();
        }
    });
    widget.add_controller(drag);
}

fn pointer(drag: &gtk::GestureDrag) -> Option<Point> {
    place(drag, drag.point(None)?)
}

/// A point of the gesture's widget, in the window.
#[allow(clippy::cast_possible_truncation, reason = "a place on the screen")]
fn place(drag: &gtk::GestureDrag, (x, y): (f64, f64)) -> Option<Point> {
    let widget = drag.widget()?;
    let root = widget.root()?;
    widget.compute_point(&root, &Point::new(x as f32, y as f32))
}

/// Where a widget is in its window, if it shows.
pub fn in_window(widget: &impl IsA<gtk::Widget>) -> Option<Rect> {
    let widget = widget.as_ref();
    let root = widget.root().filter(|_| widget.is_mapped())?;
    widget.compute_bounds(&root)
}

#[derive(Debug)]
pub struct Picture {
    image: gdk::Paintable,
    /// Where it was taken.
    place: Rect,
    /// Where the pointer was then.
    from: Point,
    is_upright: bool,
}

glib::wrapper! {
    /// Draws the picture.
    pub struct Layer(ObjectSubclass<imp::Layer>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::glib;
    use gtk::graphene::Point;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    /// It covers a little of what is below.
    const SOLID: f64 = 0.9;

    #[derive(Debug, Default)]
    pub struct Layer {
        pub picture: RefCell<Option<super::Picture>>,
        pub at: Cell<Option<Point>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Layer {
        const NAME: &'static str = "SnowdropDragLayer";
        type Type = super::Layer;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Layer {}

    impl WidgetImpl for Layer {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let picture = self.picture.borrow();
            let Some((picture, at)) = picture.as_ref().zip(self.at.get()) else {
                return;
            };
            let across = if picture.is_upright {
                0.0
            } else {
                at.x() - picture.from.x()
            };
            let (place, down) = (&picture.place, at.y() - picture.from.y());
            snapshot.save();
            snapshot.translate(&Point::new(place.x() + across, place.y() + down));
            snapshot.push_opacity(SOLID);
            let (width, height) = (place.width().into(), place.height().into());
            picture.image.snapshot(snapshot, width, height);
            snapshot.pop();
            snapshot.restore();
        }
    }
}
