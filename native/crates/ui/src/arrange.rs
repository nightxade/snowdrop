//! Arranges children in ways no layout of GTK does.

use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

/// Where children go, for a parent that is so wide.
pub trait Plan {
    /// The least width, and the one it likes best.
    fn widths(&self, children: &[gtk::Widget]) -> (i32, i32);
    /// A place for each child, in their order. `height` is what there is, once that is known.
    fn places(&self, children: &[gtk::Widget], width: i32, height: Option<i32>) -> Vec<Place>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The size of things on screen, 1 for as they are drawn.
pub type Scale = Rc<dyn Fn() -> f64>;

glib::wrapper! {
    pub struct Arrange(ObjectSubclass<imp::Arrange>) @extends gtk::LayoutManager;
}

/// A box whose children go where `plan` says.
pub fn arranged(class: &str, plan: impl Plan + 'static) -> gtk::Box {
    let parent = gtk::Box::builder().css_classes([class]).build();
    let layout: Arrange = glib::Object::new();
    layout.imp().plan.replace(Some(Rc::new(plan)));
    parent.set_layout_manager(Some(layout));
    parent
}

pub fn px(size: f64) -> i32 {
    #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
    let size = size.round() as i32;
    size
}

fn natural(widget: &gtk::Widget) -> i32 {
    widget.measure(gtk::Orientation::Horizontal, -1).1
}

fn height(widget: &gtk::Widget, width: i32) -> i32 {
    widget.measure(gtk::Orientation::Vertical, width).1
}

/// As wide as there is room for, up to a limit.
pub struct AtMost {
    pub width: f64,
    pub scale: Scale,
}

impl AtMost {
    fn limit(&self) -> i32 {
        px(self.width * (self.scale)())
    }
}

impl Plan for AtMost {
    fn widths(&self, children: &[gtk::Widget]) -> (i32, i32) {
        let widths = children
            .iter()
            .map(|child| child.measure(gtk::Orientation::Horizontal, -1));
        let (least, best) = widths.fold((0, 0), |(least, best), (min, nat, ..)| {
            (least.max(min), best.max(nat))
        });
        (least, best.min(self.limit()).max(least))
    }

    fn places(&self, children: &[gtk::Widget], width: i32, _: Option<i32>) -> Vec<Place> {
        let width = width.min(self.limit());
        let place = |child: &gtk::Widget| Place {
            width,
            height: height(child, width),
            ..Place::default()
        };
        children.iter().map(place).collect()
    }
}

/// Equal columns, as many as there is room for.
pub struct Tiles {
    pub narrowest: f64,
    pub gap: f64,
    pub scale: Scale,
}

/// How many columns fit, and how wide each is.
fn columns(width: i32, narrowest: i32, gap: i32) -> (i32, i32) {
    let count = ((width + gap) / (narrowest + gap)).max(1);
    (count, (width - gap * (count - 1)) / count)
}

impl Plan for Tiles {
    fn widths(&self, _: &[gtk::Widget]) -> (i32, i32) {
        let one = px(self.narrowest * (self.scale)());
        (one, one * 4)
    }

    fn places(&self, children: &[gtk::Widget], width: i32, _: Option<i32>) -> Vec<Place> {
        let scale = (self.scale)();
        let gap = px(self.gap * scale);
        let (count, wide) = columns(width, px(self.narrowest * scale), gap);
        let mut places = Vec::with_capacity(children.len());
        let mut y = 0;
        for line in children.chunks(usize::try_from(count).unwrap_or(1)) {
            let high = line.iter().map(|child| height(child, wide)).max();
            let high = high.unwrap_or_default();
            for (at, _) in (0..).zip(line) {
                places.push(Place {
                    x: at * (wide + gap),
                    y,
                    width: wide,
                    height: high,
                });
            }
            y += high + gap;
        }
        places
    }
}

/// Side by side, each with its share of the width. Lines with the same shares are in line.
pub struct Shares(pub &'static [i32]);

/// Where each share begins, and how wide it is. Together they are as wide as there is room for.
fn shares(width: i32, shares: &[i32]) -> Vec<(i32, i32)> {
    let all = shares.iter().sum::<i32>().max(1);
    let mut sum = 0;
    let mut start = 0;
    let parts = shares.iter().map(|share| {
        sum += share;
        let (x, end) = (start, width * sum / all);
        start = end;
        (x, end - x)
    });
    parts.collect()
}

impl Plan for Shares {
    /// So wide that each has room in its share.
    fn widths(&self, children: &[gtk::Widget]) -> (i32, i32) {
        let all = self.0.iter().sum::<i32>();
        let whole = |width: i32, share: i32| (width * all + share - 1) / share;
        let widths = children.iter().zip(self.0).map(|(child, &share)| {
            let (min, nat, ..) = child.measure(gtk::Orientation::Horizontal, -1);
            (whole(min, share), whole(nat, share))
        });
        widths.fold((0, 0), |(least, best), (min, nat)| {
            (least.max(min), best.max(nat))
        })
    }

    fn places(&self, children: &[gtk::Widget], width: i32, _: Option<i32>) -> Vec<Place> {
        let shares = shares(width, self.0);
        let places = children.iter().zip(shares);
        let mut places: Vec<_> = places
            .map(|(child, (x, width))| Place {
                x,
                width,
                height: height(child, width),
                ..Place::default()
            })
            .collect();
        let highest = places.iter().map(|place| place.height).max();
        for place in &mut places {
            place.height = highest.unwrap_or_default();
        }
        places
    }
}

mod imp {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, gsk};

    use super::Plan;

    #[derive(Default)]
    pub struct Arrange {
        pub(super) plan: RefCell<Option<Rc<dyn Plan>>>,
    }

    impl std::fmt::Debug for Arrange {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Arrange").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Arrange {
        const NAME: &'static str = "SnowdropArrange";
        type Type = super::Arrange;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Arrange {}

    fn children(parent: &gtk::Widget) -> Vec<gtk::Widget> {
        let first = parent.first_child();
        std::iter::successors(first, WidgetExt::next_sibling)
            .filter(WidgetExt::should_layout)
            .collect()
    }

    impl LayoutManagerImpl for Arrange {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            parent: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let plan = self.plan.borrow().clone();
            let Some(plan) = plan else {
                return (0, 0, -1, -1);
            };
            let children = children(parent);
            let (least, best) = plan.widths(&children);
            if orientation == gtk::Orientation::Horizontal {
                return (least, best.max(least), -1, -1);
            }
            let width = if for_size < 0 { best } else { for_size };
            let places = plan.places(&children, width.max(least), None);
            let height = places.iter().map(|place| place.y + place.height).max();
            let height = height.unwrap_or_default();
            (height, height, -1, -1)
        }

        fn allocate(&self, parent: &gtk::Widget, width: i32, height: i32, _: i32) {
            let plan = self.plan.borrow().clone();
            let Some(plan) = plan else { return };
            let children = children(parent);
            let places = plan.places(&children, width, Some(height));
            for (child, place) in children.iter().zip(places) {
                // Never less than it can be.
                let (least, ..) = child.measure(gtk::Orientation::Horizontal, -1);
                let wide = place.width.max(least);
                let (lowest, ..) = child.measure(gtk::Orientation::Vertical, wide);
                #[allow(clippy::cast_precision_loss, reason = "a place on a screen")]
                let at = gtk::graphene::Point::new(place.x as f32, place.y as f32);
                let to = gsk::Transform::new().translate(&at);
                child.allocate(wide, place.height.max(lowest), -1, Some(to));
            }
        }
    }
}

/// What is said on the left with its control beside it, or below where there is no room, and
/// under both whatever else there is.
pub struct Beside {
    /// The control is always below.
    pub stacked: bool,
    /// The control stays at the top: what is said changes with it.
    pub top: bool,
    pub scale: Scale,
}

/// The least that is left for what is said, and the space between.
const SAID: f64 = 160.0;
const ACROSS: f64 = 24.0;
const DOWN: f64 = 8.0;
/// The class of the control.
pub const CONTROL: &str = "setting-control";

impl Plan for Beside {
    fn widths(&self, children: &[gtk::Widget]) -> (i32, i32) {
        let widths = children
            .iter()
            .map(|child| child.measure(gtk::Orientation::Horizontal, -1));
        widths.fold((0, 0), |(least, best), (min, nat, ..)| {
            (least.max(min), best + nat)
        })
    }

    fn places(&self, children: &[gtk::Widget], width: i32, _: Option<i32>) -> Vec<Place> {
        let scale = (self.scale)();
        let [said, across, down] = [SAID, ACROSS, DOWN].map(|size| px(size * scale));
        let mut places = Vec::with_capacity(children.len());
        let mut rest = children;
        let mut y = 0;
        if let [text, control, more @ ..] = children
            && control.has_css_class(CONTROL)
            && !self.stacked
            && natural(control) + across + said <= width
        {
            let wide = natural(control);
            let beside = width - across - wide;
            let (one, other) = (height(text, beside), height(control, wide));
            y = one.max(other);
            let from_top = |high: i32| if self.top { 0 } else { (y - high) / 2 };
            places.push(Place {
                x: 0,
                y: from_top(one),
                width: beside,
                height: one,
            });
            places.push(Place {
                x: width - wide,
                y: from_top(other),
                width: wide,
                height: other,
            });
            rest = more;
        }
        for child in rest {
            if !places.is_empty() {
                y += down;
            }
            // A small control stays small.
            let is_small = child.has_css_class(CONTROL) && !self.stacked;
            let wide = if is_small {
                natural(child).min(width)
            } else {
                width
            };
            let high = height(child, wide);
            places.push(Place {
                x: 0,
                y,
                width: wide,
                height: high,
            });
            y += high;
        }
        places
    }
}

#[cfg(test)]
mod tests {
    use super::{columns, shares};

    #[test]
    fn shares_fill_the_width() {
        assert_eq!(shares(100, &[1, 1, 1]), [(0, 33), (33, 33), (66, 34)]);
        assert_eq!(shares(600, &[3, 1, 2]), [(0, 300), (300, 100), (400, 200)]);
    }

    #[test]
    fn columns_share_the_width() {
        assert_eq!(columns(100, 148, 12), (1, 100));
        assert_eq!(columns(307, 148, 12), (1, 307));
        assert_eq!(columns(308, 148, 12), (2, 148));
        assert_eq!(columns(680, 148, 12), (4, 161));
    }
}
