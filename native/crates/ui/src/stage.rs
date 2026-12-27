//! Puts a dialog in the middle of the window, as large as it wants to be and there is room for.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

/// Left free at both sides together, and above and below.
const BESIDE: i32 = 32;
const ABOVE: i32 = 48;
const TALLEST: i32 = 720;

glib::wrapper! {
    pub struct Stage(ObjectSubclass<imp::Stage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Stage {
    fn default() -> Self {
        glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .build()
    }
}

impl Stage {
    /// Shows `child`, at most `width` wide, in place of what was there.
    pub fn show(&self, child: Option<&gtk::Box>, width: i32) {
        let imp = self.imp();
        if let Some(before) = imp.child.take() {
            before.unparent();
        }
        if let Some(child) = child {
            child.set_parent(self);
        }
        imp.child.replace(child.cloned());
        imp.width.set(width);
        self.queue_resize();
    }

    /// The size of things on screen, 1 for as they are drawn.
    pub fn set_scale(&self, scale: f64) {
        self.imp().scale.set(scale);
        self.queue_resize();
    }
}

/// Where a dialog goes that can be `widest`, in a window of this size: its left edge and its width.
fn across(window: i32, widest: i32, beside: i32) -> (i32, i32) {
    let width = widest.min(window - beside).max(0);
    ((window - width) / 2, width)
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene, gsk};

    use super::{ABOVE, BESIDE, TALLEST, across};

    #[derive(Debug)]
    pub struct Stage {
        pub(super) child: RefCell<Option<gtk::Box>>,
        pub(super) width: Cell<i32>,
        pub(super) scale: Cell<f64>,
    }

    impl Default for Stage {
        fn default() -> Self {
            Self {
                child: RefCell::default(),
                width: Cell::default(),
                scale: Cell::new(1.0),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Stage {
        const NAME: &'static str = "SnowdropStage";
        type Type = super::Stage;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Stage {
        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Stage {
        /// It takes what the window has, and asks for nothing.
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let child = self.child.borrow();
            let Some(child) = &*child else { return };
            #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
            let scaled = |px: i32| (f64::from(px) * self.scale.get()).round() as i32;
            let (left, wide) = across(width, scaled(self.width.get()), scaled(BESIDE));
            let wide = wide.max(child.measure(gtk::Orientation::Horizontal, -1).0);
            let (least, natural, ..) = child.measure(gtk::Orientation::Vertical, wide);
            let room = scaled(TALLEST).min(height - scaled(ABOVE));
            let tall = natural.min(room).max(least);
            #[allow(clippy::cast_precision_loss, reason = "a place on a screen")]
            let at = graphene::Point::new(left as f32, ((height - tall) / 2) as f32);
            child.allocate(wide, tall, -1, Some(gsk::Transform::new().translate(&at)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_is_in_the_middle_and_leaves_room_beside_it() {
        assert_eq!(across(1000, 600, 32), (200, 600));
        assert_eq!(across(600, 600, 32), (16, 568));
        assert_eq!(across(20, 600, 32), (10, 0));
    }
}
