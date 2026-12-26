//! Lays children beside each other, on as many lines as that takes. The space between them is
//! their own margin.

use gtk::prelude::*;
use gtk::{gdk, glib};

glib::wrapper! {
    pub struct Wrap(ObjectSubclass<imp::Wrap>) @extends gtk::LayoutManager;
}

/// A box whose children wrap.
pub fn wrapping(class: &str) -> gtk::Box {
    let parent = gtk::Box::builder().css_classes([class]).build();
    parent.set_layout_manager(Some(glib::Object::new::<Wrap>()));
    parent
}

/// Where children of these sizes go in `width`, and how high that is.
fn places(sizes: &[(i32, i32)], width: i32) -> (Vec<gdk::Rectangle>, i32) {
    let (mut x, mut y, mut line) = (0, 0, 0);
    let mut places = Vec::with_capacity(sizes.len());
    for &(wide, high) in sizes {
        if x > 0 && x + wide > width {
            (x, y, line) = (0, y + line, 0);
        }
        places.push(gdk::Rectangle::new(x, y, wide.min(width), high));
        x += wide;
        line = line.max(high);
    }
    (places, y + line)
}

mod imp {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, gsk};

    use super::places;

    #[derive(Debug, Default)]
    pub struct Wrap;

    #[glib::object_subclass]
    impl ObjectSubclass for Wrap {
        const NAME: &'static str = "SnowdropWrap";
        type Type = super::Wrap;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Wrap {}

    fn children(parent: &gtk::Widget) -> Vec<gtk::Widget> {
        let first = parent.first_child();
        std::iter::successors(first, WidgetExt::next_sibling)
            .filter(WidgetExt::should_layout)
            .collect()
    }

    fn sizes(children: &[gtk::Widget]) -> Vec<(i32, i32)> {
        let size = |child: &gtk::Widget| {
            let (_, wide, ..) = child.measure(gtk::Orientation::Horizontal, -1);
            let (_, high, ..) = child.measure(gtk::Orientation::Vertical, wide);
            (wide, high)
        };
        children.iter().map(size).collect()
    }

    impl LayoutManagerImpl for Wrap {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            parent: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let children = children(parent);
            if orientation == gtk::Orientation::Horizontal {
                let widths = children.iter().map(|c| c.measure(orientation, -1));
                let (least, natural) = widths.fold((0, 0), |(least, natural), (min, nat, ..)| {
                    (least.max(min), natural + nat)
                });
                return (least, natural, -1, -1);
            }
            let width = if for_size < 0 { i32::MAX } else { for_size };
            let (_, height) = places(&sizes(&children), width);
            (height, height, -1, -1)
        }

        fn allocate(&self, parent: &gtk::Widget, width: i32, _: i32, _: i32) {
            let children = children(parent);
            let (places, _) = places(&sizes(&children), width);
            for (child, place) in children.iter().zip(places) {
                // Never less than it can be, however narrow the line.
                let (least, ..) = child.measure(gtk::Orientation::Horizontal, -1);
                #[allow(clippy::cast_precision_loss, reason = "a place on a screen")]
                let at = gtk::graphene::Point::new(place.x() as f32, place.y() as f32);
                let to = gsk::Transform::new().translate(&at);
                child.allocate(place.width().max(least), place.height(), -1, Some(to));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_full_before_the_next_begins() {
        let (places, height) = places(&[(40, 10), (60, 20), (30, 10), (200, 5)], 100);
        let at: Vec<_> = places.iter().map(|p| (p.x(), p.y(), p.width())).collect();
        assert_eq!(at, [(0, 0, 40), (40, 0, 60), (0, 20, 30), (0, 30, 100)]);
        assert_eq!(height, 35);
    }
}
