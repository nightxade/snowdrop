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

/// How large a child likes to be, and whether it takes what is left of its line.
#[derive(Clone, Copy, Debug, Default)]
struct Size {
    width: i32,
    height: i32,
    fills: bool,
}

/// Where children of these sizes go in `width`, each in the middle of its line, and how high that
/// is.
fn places(sizes: &[Size], width: i32) -> (Vec<gdk::Rectangle>, i32) {
    let mut places = Vec::with_capacity(sizes.len());
    let (mut y, mut rest) = (0, sizes);
    while !rest.is_empty() {
        let (mut count, mut full) = (0, 0);
        for size in rest {
            if count > 0 && full + size.width > width {
                break;
            }
            full += size.width;
            count += 1;
        }
        let (line, next) = rest.split_at(count);
        let high = line.iter().map(|size| size.height).max();
        let high = high.unwrap_or_default();
        let mut left = (width - full).max(0);
        let mut x = 0;
        for size in line {
            let more = if size.fills {
                std::mem::take(&mut left)
            } else {
                0
            };
            let wide = (size.width + more).min(width);
            let down = (high - size.height) / 2;
            places.push(gdk::Rectangle::new(x, y + down, wide, size.height));
            x += wide;
        }
        y += high;
        rest = next;
    }
    (places, y)
}

mod imp {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, gsk};

    use super::{Size, places};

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

    fn sizes(children: &[gtk::Widget]) -> Vec<Size> {
        let size = |child: &gtk::Widget| {
            let (_, wide, ..) = child.measure(gtk::Orientation::Horizontal, -1);
            let (_, high, ..) = child.measure(gtk::Orientation::Vertical, wide);
            Size {
                width: wide,
                height: high,
                // Only if it was asked for itself, and not for what is in it.
                fills: child.is_hexpand_set() && child.hexpands(),
            }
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

    fn sizes(sizes: &[(i32, i32)]) -> Vec<Size> {
        let size = |&(width, height)| Size {
            width,
            height,
            fills: false,
        };
        sizes.iter().map(size).collect()
    }

    fn at(places: &[gdk::Rectangle]) -> Vec<(i32, i32, i32)> {
        places.iter().map(|p| (p.x(), p.y(), p.width())).collect()
    }

    #[test]
    fn a_line_is_full_before_the_next_begins() {
        let (places, height) = places(&sizes(&[(40, 10), (60, 20), (30, 10), (200, 5)]), 100);
        assert_eq!(
            at(&places),
            [(0, 5, 40), (40, 0, 60), (0, 20, 30), (0, 30, 100)]
        );
        assert_eq!(height, 35);
    }

    #[test]
    fn what_is_left_of_a_line_goes_to_the_child_that_fills() {
        let mut sizes = sizes(&[(40, 10), (30, 10), (90, 10)]);
        sizes[0].fills = true;
        let (places, _) = places(&sizes, 100);
        assert_eq!(at(&places), [(0, 0, 70), (70, 0, 30), (0, 10, 90)]);
    }
}
