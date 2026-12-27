//! A list the keyboard enters once: Tab goes to one item of it and then on, the arrows go from
//! item to item.

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

/// The class of what the arrows stop at.
const ITEM: &str = "data-roving-item";

glib::wrapper! {
    pub struct Roving(ObjectSubclass<imp::Roving>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Roving {
    /// Around `child`, whose items [`make_item`] marked.
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let list: Self = glib::Object::new();
        child.set_parent(&list);
        list.listen();
        list
    }

    /// The same for items in rows: all four arrows go to the one beside the last.
    pub fn grid(child: &impl IsA<gtk::Widget>) -> Self {
        let list = Self::new(child);
        list.imp().is_grid.set(true);
        list
    }

    fn listen(&self) {
        let list = self;
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            list,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, held| {
                let held = held & gtk::accelerator_get_default_mod_mask();
                let shift = held == gdk::ModifierType::SHIFT_MASK;
                if (held.is_empty() || shift) && list.step(key) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        list.add_controller(keys);
    }

    /// What Tab goes to; the first item if there is none.
    pub fn set_tab_stop(&self, item: Option<&gtk::Widget>) {
        self.imp().tab_stop.set(item);
    }

    /// Gives the focus to what Tab goes to. False if there is nothing.
    pub fn focus_tab_stop(&self) -> bool {
        let stop = self.imp().tab_stop.upgrade();
        stop.filter(|stop| stop.is_mapped() && stop.is_ancestor(self))
            .or_else(|| self.items().into_iter().next())
            .is_some_and(|item| item.grab_focus())
    }

    fn items(&self) -> Vec<gtk::Widget> {
        fn collect(widget: &gtk::Widget, items: &mut Vec<gtk::Widget>) {
            if widget.has_css_class(ITEM) {
                items.push(widget.clone());
            }
            let mut child = widget.first_child();
            while let Some(widget) = child {
                if widget.is_visible() {
                    collect(&widget, items);
                }
                child = widget.next_sibling();
            }
        }
        let mut items = Vec::new();
        collect(self.upcast_ref(), &mut items);
        items
    }

    fn beyond(&self, items: &[gtk::Widget], from: usize, down: bool) -> usize {
        let places = items.iter().map(|item| item.compute_bounds(self));
        let places: Vec<_> = places.map(Option::unwrap_or_default).collect();
        beyond(&places, from, down)
    }

    fn step(&self, key: gdk::Key) -> bool {
        let items = self.items();
        let Some(last) = items.len().checked_sub(1) else {
            return false;
        };
        let current = items.iter().position(gtk::Widget::is_focus);
        let is_grid = self.imp().is_grid.get();
        let next = match (key, current) {
            (gdk::Key::Right | gdk::Key::KP_Right, Some(at)) if is_grid => last.min(at + 1),
            (gdk::Key::Left | gdk::Key::KP_Left, Some(at)) if is_grid => at.saturating_sub(1),
            (gdk::Key::Down | gdk::Key::KP_Down, Some(at)) if is_grid => {
                self.beyond(&items, at, true)
            }
            (gdk::Key::Up | gdk::Key::KP_Up, Some(at)) if is_grid => self.beyond(&items, at, false),
            (gdk::Key::End | gdk::Key::KP_End, _) => last,
            (gdk::Key::Down | gdk::Key::KP_Down, Some(at)) => last.min(at + 1),
            (gdk::Key::Up | gdk::Key::KP_Up, Some(at)) => at.saturating_sub(1),
            (
                gdk::Key::Home
                | gdk::Key::KP_Home
                | gdk::Key::Down
                | gdk::Key::KP_Down
                | gdk::Key::Up
                | gdk::Key::KP_Up,
                _,
            ) => 0,
            _ => return false,
        };
        // The scrolled window around it brings the focus into view.
        items[next].grab_focus();
        true
    }
}

/// The one below, or above: the nearest of the next row, whatever is between.
fn beyond(places: &[gtk::graphene::Rect], from: usize, down: bool) -> usize {
    let middle = |at: usize| places[at].x() + places[at].width() / 2.0;
    let is_beyond = |at: &usize| {
        let apart = places[*at].y() - places[from].y();
        if down { apart > 1.0 } else { apart < -1.0 }
    };
    let far = |at: usize| (places[at].y() - places[from].y()).abs();
    let there = (0..places.len()).filter(is_beyond);
    let Some(next) = there.clone().map(far).min_by(f32::total_cmp) else {
        return from;
    };
    let row = there.filter(|at| far(*at) - next <= 1.0);
    let aside = |at: &usize| (middle(*at) - middle(from)).abs();
    row.min_by(|a, b| aside(a).total_cmp(&aside(b)))
        .unwrap_or(from)
}

/// Makes the arrows stop at `widget`.
pub fn make_item(widget: &impl IsA<gtk::Widget>) {
    widget.add_css_class(ITEM);
}

mod imp {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use std::cell::Cell;

    #[derive(Debug, Default)]
    pub struct Roving {
        pub(super) tab_stop: glib::WeakRef<gtk::Widget>,
        pub(super) is_grid: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Roving {
        const NAME: &'static str = "SnowdropRoving";
        type Type = super::Roving;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for Roving {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Roving {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            use gtk::DirectionType::{TabBackward, TabForward};
            let list = self.obj();
            match direction {
                // Nothing for the arrows: Tab goes to everything in it.
                TabForward | TabBackward if list.items().is_empty() => self.parent_focus(direction),
                TabForward | TabBackward if list.focus_child().is_some() => false,
                TabForward | TabBackward => list.focus_tab_stop(),
                _ => self.parent_focus(direction),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gtk::graphene::Rect;

    use super::beyond;

    #[test]
    fn up_and_down_go_to_the_nearest_of_the_next_row() {
        // Three and two, then under another heading one more.
        let at = [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (0, 3)];
        let places = at.map(|(x, y): (u8, u8)| {
            Rect::new(f32::from(x) * 100.0, f32::from(y) * 100.0, 98.0, 98.0)
        });
        let goes = |from: usize, down: bool| beyond(&places, from, down);
        assert_eq!([goes(0, true), goes(1, true), goes(2, true)], [3, 4, 4]);
        assert_eq!([goes(3, true), goes(4, true), goes(5, true)], [5, 5, 5]);
        assert_eq!([goes(5, false), goes(4, false), goes(1, false)], [3, 1, 1]);
    }
}
