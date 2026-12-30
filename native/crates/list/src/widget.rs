//! The list as a widget, to put in a [`gtk::ScrolledWindow`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use snowdrop_working::Working;

use crate::place::{Anchor, Places, View};

/// What tells one row from every other, for as long as it is in the list.
pub type RowKey = Rc<str>;

/// Where a row goes in the view when the list is sent to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    /// This far below the top.
    Start(f64),
    Center,
    /// Its bottom at the bottom of the view.
    End,
    /// Where it is, or no further than it takes to see it whole. This is the reader moving: the
    /// row is not held there.
    Nearest,
}

/// A reader this close to the end, in heights of the view, is following what arrives (C1).
const FOLLOW_VIEWS: f64 = 0.5;
const FOLLOW_AT_LEAST: f64 = 120.0;

/// So much of the last row may be out of sight, in px, and it still counts as seen.
const ALL_BUT: f64 = 4.0;

/// How long the list glides to a row, in µs: as long as GTK takes for a page.
const GLIDE: i64 = 200_000;

/// Further than this many views in one go, and the rows in between are not even made.
const FAR_VIEWS: f64 = 3.0;

glib::wrapper! {
    /// A long list that keeps the reader's place. Give it row keys and a function that makes the
    /// widget for one; it makes them only near the view.
    pub struct List(ObjectSubclass<imp::List>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl List {
    pub fn new(make_row: impl Fn(&RowKey) -> gtk::Widget + 'static) -> Self {
        let list: Self = glib::Object::new();
        list.imp().make_row.replace(Some(Box::new(make_row)));
        list
    }

    /// Replaces the rows. The ones in both lists keep their widgets, and the reader their place,
    /// unless they were at the end, or near enough: then what is new comes into view.
    pub fn set_rows(&self, keys: Vec<RowKey>) {
        let imp = self.imp();
        let follows = imp.follows.get() && imp.is_near_end();
        let mut places = imp.places.borrow_mut();
        let grew = keys.last() != places.keys().last();
        if grew && !imp.follows.get() && *places.anchor() == Anchor::End {
            places.hold_reading_place();
        }
        places.set_keys(keys);
        if follows && grew {
            places.set_anchor(Anchor::End);
        }
        drop(places);
        self.queue_allocate();
    }

    pub fn go_to_end(&self) {
        self.stop_fling();
        let imp = self.imp();
        imp.held.set(false);
        imp.glide.take();
        imp.places.borrow_mut().set_anchor(Anchor::End);
        self.queue_allocate();
    }

    /// Shows a row and holds it there, whatever loads around it, until the reader moves (C5, C14).
    pub fn go_to(&self, key: &RowKey, align: Align) {
        let imp = self.imp();
        if imp.places.borrow().index_of(key).is_none() {
            return;
        }
        self.stop_fling();
        imp.glide.take();
        imp.held.set(align != Align::Nearest);
        imp.sent_to.replace(Some((key.clone(), align)));
        imp.moved_since.set(0.0);
        self.queue_allocate();
    }

    /// The same, but the rows are seen to move there, from no further than a few views away. With
    /// animations off the row is there at once.
    pub fn glide_to(&self, key: &RowKey, align: Align) {
        let moves = align != Align::Nearest && self.is_mapped();
        if !moves || !self.settings().is_gtk_enable_animations() {
            self.go_to(key, align);
            return;
        }
        let imp = self.imp();
        if imp.places.borrow().index_of(key).is_none() {
            return;
        }
        self.stop_fling();
        imp.sent_to.take();
        imp.held.set(true);
        let is_moving = imp.glide.replace(Some(Glide::new(key.clone(), align)));
        self.queue_allocate();
        if is_moving.is_none() {
            self.add_tick_callback(|list, _| {
                if list.imp().glide.borrow().is_none() {
                    return glib::ControlFlow::Break;
                }
                list.queue_allocate();
                glib::ControlFlow::Continue
            });
        }
    }

    /// What is left of the reader's last push would carry the list away from where it is sent.
    fn stop_fling(&self) {
        let scroller = self.ancestor(gtk::ScrolledWindow::static_type());
        let Some(scroller) = scroller.and_downcast::<gtk::ScrolledWindow>() else {
            return;
        };
        // The one way GTK has to stop it.
        if scroller.is_kinetic_scrolling() {
            scroller.set_kinetic_scrolling(false);
            scroller.set_kinetic_scrolling(true);
        }
    }

    /// Moves by so many px, as the reader does.
    pub fn scroll_by(&self, distance: f64) {
        if let Some(position) = self.vadjustment() {
            position.set_value(position.value() + distance);
        }
    }

    /// Makes a row again, because what it is made from changed.
    pub fn remake_row(&self, key: &RowKey) {
        if let Some(row) = self.imp().rows.borrow_mut().remove(key) {
            row.unparent();
        }
        self.queue_allocate();
    }

    /// The widget of a row, if it is near the view.
    pub fn row(&self, key: &RowKey) -> Option<gtk::Widget> {
        self.imp().rows.borrow().get(key).cloned()
    }

    pub fn index_of(&self, key: &RowKey) -> Option<usize> {
        self.imp().places.borrow().index_of(key)
    }

    /// Whether a row is in view, or would be after scrolling a little.
    pub fn is_near_view(&self, key: &RowKey) -> bool {
        let places = self.imp().places.borrow();
        let index = places.index_of(key);
        index.is_some_and(|index| places.rows().iter().any(|row| row.index == index))
    }

    /// Whether the reader is close enough to the end to be shown what arrives.
    pub fn is_near_end(&self) -> bool {
        self.imp().is_near_end()
    }

    /// Whether the last row is on screen, to its end or all but.
    pub fn is_at_end(&self) -> bool {
        let places = self.imp().places.borrow();
        let last = places.rows().last();
        let end = f64::from(self.height()) + ALL_BUT;
        last.is_some_and(|row| row.index + 1 == places.keys().len() && row.top + row.height <= end)
    }

    /// Whether the list was sent to a row and the reader has not moved since.
    pub fn is_held(&self) -> bool {
        self.imp().held.get()
    }

    /// The first and last row on screen.
    pub fn rows_in_view(&self) -> Option<(RowKey, RowKey)> {
        let places = self.imp().places.borrow();
        let height = f64::from(self.height());
        let mut seen = places
            .rows()
            .iter()
            .filter(|row| row.top + row.height > 0.0 && row.top < height);
        let first = seen.next()?;
        let last = seen.next_back().unwrap_or(first);
        Some((
            places.keys()[first.index].clone(),
            places.keys()[last.index].clone(),
        ))
    }

    /// Calls `f` whenever other rows, or other parts of them, came into view.
    pub fn connect_moved(&self, f: impl Fn(&Self) + 'static) {
        self.imp().moved.borrow_mut().push(Rc::new(f));
    }
}

/// On the way to a row.
struct Glide {
    key: RowKey,
    align: Align,
    /// When it began, and where the row was then, once that is known.
    began: Option<(i64, f64)>,
    _working: Working,
}

impl Glide {
    fn new(key: RowKey, align: Align) -> Self {
        Self {
            key,
            align,
            began: None,
            _working: Working::begin(),
        }
    }
}

/// How much of the way is done, slow at both ends, from 0 to 1.
fn part_of_the_way(time: i64) -> f64 {
    #[allow(clippy::cast_precision_loss, reason = "a moment")]
    let part = (time as f64 / GLIDE as f64).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

type MakeRow = Box<dyn Fn(&RowKey) -> gtk::Widget>;
type Moved = Rc<dyn Fn(&List)>;

#[allow(missing_debug_implementations, reason = "the wrapper type has one")]
mod imp {
    use super::{
        Align, Anchor, Cell, FAR_VIEWS, FOLLOW_AT_LEAST, FOLLOW_VIEWS, Glide, HashMap, MakeRow,
        Moved, Places, RefCell, RowKey, View, glib, part_of_the_way,
    };
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::List)]
    pub struct List {
        pub(super) places: RefCell<Places<RowKey>>,
        pub(super) rows: RefCell<HashMap<RowKey, gtk::Widget>>,
        pub(super) make_row: RefCell<Option<MakeRow>>,
        pub(super) moved: RefCell<Vec<Moved>>,
        /// Sent to a row and not moved by the reader since.
        pub(super) held: Cell<bool>,
        /// Where to go, once the height of the row is known.
        pub(super) sent_to: RefCell<Option<(RowKey, Align)>>,
        pub(super) glide: RefCell<Option<Glide>>,
        /// How far the reader moved since it was sent there.
        pub(super) moved_since: Cell<f64>,
        width: Cell<i32>,
        /// The scroll position last seen. The number means nothing by itself: only its changes
        /// count, and it is the scroll range that is moved around it. So nothing the list does can
        /// be mistaken for the reader, or disturb a fling.
        value: Cell<f64>,
        value_changed: RefCell<Option<glib::SignalHandlerId>>,

        #[property(get, set = Self::set_vadjustment, nullable, override_interface = gtk::Scrollable)]
        vadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set, nullable, override_interface = gtk::Scrollable)]
        hadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set, override_interface = gtk::Scrollable, builder(gtk::ScrollablePolicy::Minimum))]
        vscroll_policy: Cell<gtk::ScrollablePolicy>,
        #[property(get, set, override_interface = gtk::Scrollable, builder(gtk::ScrollablePolicy::Minimum))]
        hscroll_policy: Cell<gtk::ScrollablePolicy>,
        /// Whether rows that are new at the end are shown to a reader who is there.
        #[property(get, set)]
        pub(super) follows: Cell<bool>,
        /// Empty space above the first row.
        #[property(get, set)]
        space_before: Cell<f64>,
        /// Empty space below the last row.
        #[property(get, set)]
        space_after: Cell<f64>,
        /// So much of the top is covered by something else. A row that is brought into view is
        /// brought out from under it.
        #[property(get, set)]
        covered: Cell<f64>,
        /// Whether fewer rows than fit stand at the top, not at the bottom like a chat.
        #[property(get, set)]
        short_on_top: Cell<bool>,
    }

    impl Default for List {
        fn default() -> Self {
            Self {
                places: RefCell::default(),
                rows: RefCell::default(),
                make_row: RefCell::default(),
                moved: RefCell::default(),
                held: Cell::default(),
                sent_to: RefCell::default(),
                glide: RefCell::default(),
                moved_since: Cell::default(),
                width: Cell::default(),
                value: Cell::default(),
                value_changed: RefCell::default(),
                vadjustment: RefCell::default(),
                hadjustment: RefCell::default(),
                vscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                hscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                follows: Cell::new(true),
                space_before: Cell::default(),
                space_after: Cell::default(),
                covered: Cell::default(),
                short_on_top: Cell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for List {
        const NAME: &'static str = "SnowdropList";
        type Type = super::List;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("list");
            class.set_accessible_role(gtk::AccessibleRole::List);
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for List {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }

        fn dispose(&self) {
            self.set_vadjustment(None);
            for (_, row) in self.rows.take() {
                row.unparent();
            }
        }
    }

    impl ScrollableImpl for List {}

    impl WidgetImpl for List {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        /// Nobody sees it glide any further: it is there when it is shown again.
        fn unmap(&self) {
            if let Some(glide) = self.glide.take() {
                self.obj().go_to(&glide.key, glide.align);
            }
            self.parent_unmap();
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            if self.width.replace(width) != width {
                self.places.borrow_mut().forget_heights();
            }
            let view = self.view(height);
            self.glide_on(width, view);
            let sent_to = self.sent_to.take();
            if let Some((key, align)) = &sent_to {
                self.go_where_sent(key, *align, width, view);
                let moved = self.moved_since.take();
                // For `Nearest` the place is still the one the reader moved.
                if moved != 0.0 && *align != Align::Nearest {
                    self.place(width, view);
                    self.places.borrow_mut().scroll(moved);
                }
            }
            self.place(width, view);
            if let Some((key, Align::Nearest)) = &sent_to
                && self.bring_into_view(key, width, view)
            {
                self.place(width, view);
            }
            self.drop_far_rows();
            self.allocate_rows(width);
            self.update_scroll_range(view);
            for moved in self.moved.borrow().clone() {
                moved(&self.obj());
            }
        }
    }

    impl List {
        fn view(&self, height: i32) -> View {
            let height = f64::from(height);
            View {
                height,
                margin: height / 2.0,
                before: self.space_before.get(),
                after: self.space_after.get(),
                short_on_top: self.short_on_top.get(),
            }
        }

        /// Close enough to the end to be shown what arrives.
        pub(super) fn is_near_end(&self) -> bool {
            let places = self.places.borrow();
            if *places.anchor() == Anchor::End {
                return true;
            }
            let view = self.view(self.obj().height());
            let left = places.extent(view).1 - view.height;
            !self.held.get() && left <= (view.height * FOLLOW_VIEWS).max(FOLLOW_AT_LEAST)
        }

        fn place(&self, width: i32, view: View) {
            self.places
                .borrow_mut()
                .place(view, |key| height_of(&self.row(key), width));
        }

        /// One step further on the way to a row.
        fn glide_on(&self, width: i32, view: View) {
            let Some(mut glide) = self.glide.take() else {
                return;
            };
            let Some(index) = self.places.borrow().index_of(&glide.key) else {
                return;
            };
            let Some(now) = self.obj().frame_clock().map(|clock| clock.frame_time()) else {
                return self.go_where_sent(&glide.key, glide.align, width, view);
            };
            let (began, from) = glide.began.unwrap_or_else(|| {
                self.place(width, view);
                let far = view.height * FAR_VIEWS;
                (now, self.places.borrow().top_of(index).clamp(-far, far))
            });
            let part = part_of_the_way(now - began);
            // Worked out each time: what is loaded meanwhile can change it.
            let Some(to) = self.goal(&glide.key, glide.align, width, view) else {
                return;
            };
            self.anchor_at(&glide.key, from + (to - from) * part);
            if part < 1.0 {
                glide.began = Some((began, from));
                self.glide.replace(Some(glide));
            }
        }

        fn go_where_sent(&self, key: &RowKey, align: Align, width: i32, view: View) {
            if let Some(top) = self.goal(key, align, width, view) {
                self.anchor_at(key, top);
            }
        }

        /// Where the top of a row is to be.
        fn goal(&self, key: &RowKey, align: Align, width: i32, view: View) -> Option<f64> {
            match align {
                Align::Start(top) => Some(top),
                Align::Center => {
                    let row = height_of(&self.row(key), width);
                    // A row taller than the view shows its beginning.
                    Some(((view.height - row) / 2.0).max(0.0))
                }
                Align::End => Some(view.height - height_of(&self.row(key), width)),
                // It takes to know where the row is now.
                Align::Nearest => None,
            }
        }

        fn anchor_at(&self, key: &RowKey, top: f64) {
            let key = key.clone();
            let anchor = Anchor::Row { key, top };
            self.places.borrow_mut().set_anchor(anchor);
        }

        /// Whether that took to move.
        fn bring_into_view(&self, key: &RowKey, width: i32, view: View) -> bool {
            let height = height_of(&self.row(key), width);
            let top = {
                let places = self.places.borrow();
                let Some(index) = places.index_of(key) else {
                    return false;
                };
                places.top_of(index)
            };
            let covered = self.covered.get();
            // The last row has room below it, and so has any other.
            let bottom = view.height - view.after;
            let (above, below) = (top < covered, top + height > bottom);
            // One that fills the view is as much in it as it can be.
            if above == below {
                return false;
            }
            let end = (bottom - height).max(covered);
            self.anchor_at(key, if above { covered } else { end });
            true
        }

        /// The widget of a row, made if there is none.
        fn row(&self, key: &RowKey) -> gtk::Widget {
            if let Some(row) = self.rows.borrow().get(key) {
                return row.clone();
            }
            let make_row = self.make_row.borrow();
            let make_row = make_row.as_ref().expect("List::new always sets it");
            let row = make_row(key);
            row.set_parent(&*self.obj());
            self.rows.borrow_mut().insert(key.clone(), row.clone());
            row
        }

        /// Lets go of the rows far from the view, but never of one that has the focus.
        fn drop_far_rows(&self) {
            let places = self.places.borrow();
            let near = |key: &RowKey| {
                let rows = places.rows();
                places.index_of(key).is_some_and(|index| {
                    rows.first().is_some_and(|row| row.index <= index)
                        && rows.last().is_some_and(|row| index <= row.index)
                })
            };
            // The window's focus, whether or not the window itself is the one being used.
            let focus = self.obj().root().and_then(|root| root.focus());
            self.rows.borrow_mut().retain(|key, row| {
                let focused = || {
                    focus
                        .as_ref()
                        .is_some_and(|f| f == row || f.is_ancestor(row))
                };
                let keep = near(key) || (places.index_of(key).is_some() && focused());
                if !keep {
                    row.unparent();
                }
                keep
            });
        }

        fn allocate_rows(&self, width: i32) {
            let places = self.places.borrow();
            let rows = self.rows.borrow();
            let mut in_order: Vec<(usize, &gtk::Widget)> = rows
                .iter()
                .filter_map(|(key, row)| Some((places.index_of(key)?, row)))
                .collect();
            in_order.sort_unstable_by_key(|(index, _)| *index);
            let mut before: Option<&gtk::Widget> = None;
            for (index, row) in in_order {
                // Reading order is the order of the children, for the keyboard and screen readers.
                if row.prev_sibling().as_ref() != before {
                    row.insert_after(&*self.obj(), before);
                }
                before = Some(row);
                let (_, height, ..) = row.measure(gtk::Orientation::Vertical, width);
                #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
                let top = places.top_of(index).round() as i32;
                row.size_allocate(&gtk::Allocation::new(0, top, width, height), -1);
            }
        }

        fn update_scroll_range(&self, view: View) {
            let Some(adjustment) = self.vadjustment.borrow().clone() else {
                return;
            };
            let (above, below) = self.places.borrow().extent(view);
            let value = self.value.get();
            adjustment.configure(
                value,
                value - above,
                value + below,
                view.height * 0.1,
                view.height * 0.9,
                view.height,
            );
        }

        fn set_vadjustment(&self, adjustment: Option<gtk::Adjustment>) {
            if let Some(old) = self.vadjustment.take()
                && let Some(handler) = self.value_changed.take()
            {
                old.disconnect(handler);
            }
            if let Some(adjustment) = &adjustment {
                self.value.set(adjustment.value());
                let handler = adjustment.connect_value_changed(glib::clone!(
                    #[weak(rename_to = list)]
                    self,
                    move |adjustment| list.scrolled_to(adjustment.value())
                ));
                self.value_changed.replace(Some(handler));
            }
            self.vadjustment.replace(adjustment);
            self.obj().queue_allocate();
        }

        fn is_as_far_as_it_goes(&self, value: f64) -> bool {
            let adjustment = self.vadjustment.borrow();
            adjustment
                .as_ref()
                .is_some_and(|a| value >= a.upper() - a.page_size() - 0.01)
        }

        /// The reader moved: only they change the position.
        fn scrolled_to(&self, value: f64) {
            let distance = value - self.value.replace(value);
            if distance == 0.0 {
                return;
            }
            self.held.set(false);
            self.glide.take();
            self.moved_since.set(self.moved_since.get() + distance);
            let view = self.view(self.obj().height());
            let mut places = self.places.borrow_mut();
            // Where the end is is a guess until its rows are measured, but going as far as it goes
            // means the end.
            if distance > 0.0 && self.is_as_far_as_it_goes(value) {
                places.set_anchor(Anchor::End);
            } else if distance.abs() > view.height * FAR_VIEWS {
                let above = places.extent(view).0;
                places.go_to_distance(above + distance, view);
            } else {
                places.scroll(distance);
            }
            drop(places);
            self.obj().queue_allocate();
        }
    }

    fn height_of(row: &gtk::Widget, width: i32) -> f64 {
        f64::from(row.measure(gtk::Orientation::Vertical, width).1)
    }
}
