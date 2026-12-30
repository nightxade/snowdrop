//! Text selected over more than one message. Within one text its label does that; once the pointer
//! leaves that text, it is done here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib, graphene};
use snowdrop_list::RowKey;
use snowdrop_view::{Line, Said, Shows, Transcript};

use super::Inner;
use crate::chat::lines::{Row, Selectable};
use crate::chat::text::{Spot, Stretch, unseen};
use crate::prose::{Prose, Shown};

/// From outside of a text it takes so many px until a press is a drag, as in GTK.
const DRAG: f64 = 8.0;
/// How fast the list goes for each px the pointer is outside of it, in px a second, and how fast at
/// the most.
const PULL: f64 = 12.0;
const FASTEST: f64 = 2400.0;

/// A place in what the messages say.
#[derive(Clone)]
struct Place {
    key: RowKey,
    spot: Spot,
    /// What that message said then: its row is let go of when it is far away.
    text: Rc<[Rc<Shown>]>,
}

struct Drag {
    /// Where it began. Not one place, but the two ends of a word after a double-click.
    anchor: (Place, Place),
    /// The text it began in.
    within: Option<Prose>,
    presses: i32,
    began: (f64, f64),
    pointer: (f64, f64),
    /// It is no longer the label that selects.
    is_wide: bool,
}

#[derive(Default)]
pub struct Choosing {
    drag: RefCell<Option<Drag>>,
    /// Where the last press was, from which Shift and a click select.
    anchor: RefCell<Option<Place>>,
    /// The first place and the last.
    span: RefCell<Option<(Place, Place)>>,
    is_pulled: Cell<bool>,
}

fn position(lines: &[Line], key: &RowKey) -> Option<usize> {
    lines.iter().position(|line| line.key == **key)
}

/// What a press there is for something else than selecting.
fn is_control(widget: &gtk::Widget) -> bool {
    widget.is::<gtk::Button>()
        || widget.is::<gtk::TextView>()
        || widget.is::<gtk::Editable>()
        || widget.is::<gtk::Range>()
}

impl Inner {
    pub(super) fn listen_for_selecting(self: &Rc<Self>) {
        let press = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let this = Rc::downgrade(self);
        press.connect_pressed(move |press, presses, x, y| {
            let Some(this) = this.upgrade() else { return };
            let held = press.current_event_state();
            let extends = held.contains(gdk::ModifierType::SHIFT_MASK);
            if extends && this.extend_to((x, y)) {
                // The label there would begin a selection of its own.
                press.set_state(gtk::EventSequenceState::Claimed);
            } else {
                this.press(presses, (x, y));
            }
        });
        self.list.add_controller(press);

        // A gesture would be over once the label takes the press for its own.
        let pointer = gtk::EventControllerLegacy::new();
        pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        pointer.connect_event(move |_, event| {
            let Some(this) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match event.event_type() {
                gdk::EventType::MotionNotify => {
                    let place = this.where_happened(event);
                    return place.is_some_and(|place| this.drag_to(place)).into();
                }
                gdk::EventType::ButtonRelease | gdk::EventType::GrabBroken => this.end_drag(),
                _ => {}
            }
            glib::Propagation::Proceed
        });
        self.list.add_controller(pointer);
    }

    /// Where in the list something happened.
    fn where_happened(&self, event: &gdk::Event) -> Option<(f64, f64)> {
        let (x, y) = event.position()?;
        let native = self.list.native()?;
        let (left, top) = native.surface_transform();
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        let place = graphene::Point::new((x - left) as f32, (y - top) as f32);
        let place = native.compute_point(&self.list, &place)?;
        Some((place.x().into(), place.y().into()))
    }

    fn press(&self, presses: i32, place: (f64, f64)) {
        self.select_nothing();
        let picked = self.list.pick(place.0, place.1, gtk::PickFlags::DEFAULT);
        let list: &gtk::Widget = self.list.upcast_ref();
        let over = std::iter::successors(picked, WidgetExt::parent);
        let over: Vec<_> = over.take_while(|widget| widget != list).collect();
        if over.iter().any(is_control) {
            return;
        }
        let Some(anchor) = self.nearest(place) else {
            return;
        };
        let within = over.into_iter().find_map(|w| w.downcast::<Prose>().ok());
        self.choosing.anchor.replace(Some(anchor.clone()));
        self.choosing.drag.replace(Some(Drag {
            anchor: (anchor.clone(), anchor),
            within,
            presses,
            began: place,
            pointer: place,
            is_wide: false,
        }));
    }

    /// Selects from the last press to here. Whether there was one.
    fn extend_to(self: &Rc<Self>, place: (f64, f64)) -> bool {
        let anchor = self.choosing.anchor.borrow().clone();
        let picked = self.list.pick(place.0, place.1, gtk::PickFlags::DEFAULT);
        let within = picked.and_then(|w| w.ancestor(Prose::static_type()));
        let (Some(anchor), Some(_)) = (anchor, within) else {
            return false;
        };
        self.select_nothing();
        self.choosing.anchor.replace(Some(anchor.clone()));
        self.choosing.drag.replace(Some(Drag {
            anchor: (anchor.clone(), anchor),
            within: None,
            presses: 1,
            began: place,
            pointer: place,
            is_wide: true,
        }));
        self.follow_pointer();
        true
    }

    /// Whether the label the drag began in is to hear nothing of it.
    fn drag_to(self: &Rc<Self>, place: (f64, f64)) -> bool {
        {
            let mut drag = self.choosing.drag.borrow_mut();
            let Some(drag) = &mut *drag else { return false };
            drag.pointer = place;
            if !drag.is_wide {
                let is_in = |prose: &Prose| {
                    prose.compute_bounds(&self.list).is_some_and(|bounds| {
                        let top = f64::from(bounds.y());
                        (top..=top + f64::from(bounds.height())).contains(&place.1)
                    })
                };
                let (x, y) = (place.0 - drag.began.0, place.1 - drag.began.1);
                let stays = drag
                    .within
                    .as_ref()
                    .map_or_else(|| x.abs().max(y.abs()) < DRAG, is_in);
                if stays {
                    return false;
                }
                drag.is_wide = true;
                if let Some(prose) = drag.within.as_ref().filter(|_| drag.presses > 1)
                    && let Some(word) = prose.selection()
                {
                    drag.anchor.0.spot.1 = word.start;
                    drag.anchor.1.spot.1 = word.end;
                }
            }
        }
        for row in self.rows.borrow().values() {
            row.deselect();
        }
        self.follow_pointer();
        self.pull();
        true
    }

    /// Selects as far as the pointer is.
    pub(super) fn follow_pointer(&self) {
        let (anchor, pointer) = match &*self.choosing.drag.borrow() {
            Some(drag) if drag.is_wide => (drag.anchor.clone(), drag.pointer),
            _ => return,
        };
        let Some(here) = self.nearest(pointer) else {
            return;
        };
        let lines = self.chat.lines.get();
        let order = |place: &Place| Some((position(&lines, &place.key)?, place.spot));
        let (Some(first), Some(last), Some(at)) =
            (order(&anchor.0), order(&anchor.1), order(&here))
        else {
            return;
        };
        drop(lines);
        let (from, to) = anchor;
        let span = if at < first {
            (here, to)
        } else if at > last {
            (from, here)
        } else {
            (from, to)
        };
        self.choosing.span.replace(Some(span));
        self.show_chosen();
    }

    /// The list goes on while the pointer is above or below it.
    fn pull(self: &Rc<Self>) {
        if self.pull_of().is_none() || self.choosing.is_pulled.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        let before = Cell::new(None);
        self.list.add_tick_callback(move |list, clock| {
            let Some(this) = this.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let Some(speed) = this.pull_of() else {
                this.choosing.is_pulled.set(false);
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let passed = before.replace(Some(now)).map_or(0, |before| now - before);
            #[allow(clippy::cast_precision_loss, reason = "a moment, in µs")]
            let passed = passed as f64 / 1_000_000.0;
            list.scroll_by(speed * passed);
            glib::ControlFlow::Continue
        });
    }

    /// How fast the pointer has the list go, down if it is more than 0.
    fn pull_of(&self) -> Option<f64> {
        let drag = self.choosing.drag.borrow();
        let y = drag.as_ref().filter(|drag| drag.is_wide)?.pointer.1;
        let outside = y - y.clamp(0.0, f64::from(self.list.height()));
        (outside != 0.0).then(|| (outside * PULL).clamp(-FASTEST, FASTEST))
    }

    fn end_drag(&self) {
        let drag = self.choosing.drag.take();
        // As a label does: it can be pasted with the middle button.
        if drag.is_some_and(|drag| drag.is_wide)
            && let Some(text) = self.chosen()
        {
            self.list.primary_clipboard().set_text(&text);
        }
    }

    fn select_nothing(&self) {
        self.choosing.drag.take();
        self.choosing.anchor.take();
        self.choosing.span.take();
        self.show_chosen();
        for row in self.rows.borrow().values() {
            row.deselect();
        }
    }

    /// The place in a text nearest to one in the list: the end of the last text above it, if it is
    /// in none.
    fn nearest(&self, (x, y): (f64, f64)) -> Option<Place> {
        let lines = self.chat.lines.get();
        let rows = self.rows.borrow();
        let mut nearest = None;
        for line in lines.iter() {
            let key = RowKey::from(line.key.as_str());
            let Some(row) = rows.get(&key) else { continue };
            let place = |spot| Place {
                key: key.clone(),
                spot,
                text: parts_of(row),
            };
            for (which, text) in row.texts().iter().enumerate() {
                let widget = text.widget();
                let bounds = widget.compute_bounds(&self.list);
                let Some(bounds) = bounds.filter(|_| widget.is_mapped()) else {
                    continue;
                };
                let (left, top) = (f64::from(bounds.x()), f64::from(bounds.y()));
                if y < top {
                    return nearest.or_else(|| Some(place((which, 0))));
                }
                let at = match text {
                    Selectable::Whole(_) => 0,
                    Selectable::Part(prose) if y > top + f64::from(bounds.height()) => {
                        prose.shown().text.len()
                    }
                    Selectable::Part(prose) => prose.index_at(x - left, y - top),
                };
                nearest = Some(place((which, at)));
            }
        }
        nearest
    }

    /// What of a row is selected.
    pub(super) fn stretch_of(&self, lines: &[Line], key: &RowKey) -> Option<Stretch> {
        let span = self.choosing.span.borrow();
        let (from, to) = span.as_ref()?;
        let at = position(lines, key)?;
        let is_in = (position(lines, &from.key)?..=position(lines, &to.key)?).contains(&at);
        let end = |place: &Place, else_at| {
            if place.key == *key {
                place.spot
            } else {
                else_at
            }
        };
        is_in.then(|| Stretch {
            from: end(from, Stretch::ALL.from),
            to: end(to, Stretch::ALL.to),
        })
    }

    pub(super) fn show_chosen(&self) {
        let lines = self.chat.lines.get();
        for (key, row) in &*self.rows.borrow() {
            row.choose(self.stretch_of(&lines, key));
        }
    }

    /// Without the message it begins or ends in there is no selection any more.
    pub(super) fn keep_chosen(&self) {
        let is_there = {
            let lines = self.chat.lines.get();
            let is_there = |place: &Place| position(&lines, &place.key).is_some();
            let span = self.choosing.span.borrow();
            span.as_ref()
                .is_none_or(|(from, to)| is_there(from) && is_there(to))
        };
        if is_there {
            self.show_chosen();
        } else {
            self.select_nothing();
        }
    }

    /// A copy of what is selected over more than one text.
    pub(super) fn chosen(&self) -> Option<String> {
        let span = self.choosing.span.borrow();
        let (from, to) = span.as_ref()?;
        let lines = self.chat.lines.get();
        let rows = self.rows.borrow();
        let mut transcript = Transcript::default();
        for line in lines.iter() {
            let key = RowKey::from(line.key.as_str());
            let Some(stretch) = self.stretch_of(&lines, &key) else {
                continue;
            };
            match &line.shows {
                Shows::Message { id, opens } => {
                    let Some(message) = self.chat.message(id, *opens) else {
                        continue;
                    };
                    let known = [from, to].into_iter().find(|place| place.key == key);
                    let text = match (known, rows.get(&key), &message.said) {
                        (Some(place), ..) => Rc::clone(&place.text),
                        (None, Some(row), Said::Text(_)) => parts_of(row),
                        (None, None, Said::Text(written)) => unseen(written).into(),
                        _ => Rc::default(),
                    };
                    transcript.message((&message).into(), &stretch.copied(&text));
                }
                Shows::System(id) => {
                    if let Some(row) = self.chat.system(id) {
                        transcript.event(&row.text);
                    }
                }
                _ => {}
            }
        }
        Some(transcript.into_text()).filter(|text| !text.is_empty())
    }
}

/// What a row says now.
fn parts_of(row: &Row) -> Rc<[Rc<Shown>]> {
    let texts = row.texts().into_iter();
    let parts = texts.filter_map(|text| match text {
        Selectable::Part(prose) => Some(prose.shown()),
        Selectable::Whole(_) => None,
    });
    parts.collect()
}
