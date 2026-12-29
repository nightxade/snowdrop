//! Where files go: the pictures of a message in a grid whose size is known before they are there,
//! cards that are as wide as they may be, and a picture in the middle of a place of its own.

use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{gdk, glib};

/// How wide a grid is, if there is room, in px of the design.
const WIDTH: f64 = 400.0;
const TWO: f64 = 200.0;
const MORE: f64 = 300.0;
const GAP: f64 = 4.0;
/// The least a square is wide, and what is between two.
const SQUARE: f64 = 96.0;
const BETWEEN: f64 = 2.0;
/// In the boxed layout nothing in a message is wider than so many zeros.
const LINE: i32 = 48;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Plan {
    #[default]
    Nothing,
    /// One child, as large as it wants to be.
    Own,
    /// One child, up to this wide and as high as it wants to be.
    Card(u32),
    /// A picture of this size, alone.
    Alone(u32, u32),
    /// Up to four pictures.
    Grid(usize),
    /// This many small squares, as many beside each other as there is room for.
    Squares(usize),
    /// A picture of this size in the middle of whatever place there is.
    Within(u32, u32),
    /// The same, but as large as there is place for.
    Filling(u32, u32),
}

impl Plan {
    fn width(self) -> f64 {
        match self {
            Self::Alone(width, _) | Self::Card(width) => f64::from(width),
            Self::Grid(_) => WIDTH,
            Self::Squares(_) => SQUARE,
            Self::Nothing | Self::Own | Self::Within(..) | Self::Filling(..) => 0.0,
        }
    }

    /// How many squares are beside each other, and how wide each is.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few"
    )]
    fn squares(width: f64, scale: f64) -> (usize, f64) {
        let gap = BETWEEN * scale;
        let beside = ((width + gap) / (SQUARE * scale + gap)).floor().max(1.0);
        (
            beside as usize,
            ((width - gap * (beside - 1.0)) / beside).max(0.0),
        )
    }

    /// The height at this width, where the plan decides it.
    fn height(self, width: f64, scale: f64) -> Option<f64> {
        match self {
            Self::Nothing | Self::Own | Self::Card(_) => None,
            Self::Alone(wide, high) => Some(width * f64::from(high) / f64::from(wide)),
            Self::Within(..) | Self::Filling(..) => Some(0.0),
            Self::Squares(count) => {
                let (beside, side) = Self::squares(width, scale);
                #[allow(clippy::cast_precision_loss, reason = "a few rows")]
                let rows = count.div_ceil(beside) as f64;
                Some((rows * (side + BETWEEN * scale) - BETWEEN * scale).max(0.0))
            }
            Self::Grid(2) => Some(TWO * scale),
            Self::Grid(_) => Some(MORE * scale),
        }
    }

    /// The place of each picture.
    fn places(self, width: f64, height: f64, scale: f64) -> Vec<gdk::Rectangle> {
        let gap = GAP * scale;
        // Rounded at their edges, so that every gap is as wide as the others.
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        let place = |x: f64, y: f64, w: f64, h: f64| {
            let [left, top, right, bottom] = [x, y, x + w, y + h].map(|at| at.round() as i32);
            gdk::Rectangle::new(left, top, right - left, bottom - top)
        };
        let half = |all: f64| (all - gap) / 2.0;
        let (w, h) = (half(width), half(height));
        match self {
            Self::Within(wide, high) | Self::Filling(wide, high) => {
                let (wide, high) = (f64::from(wide.max(1)), f64::from(high.max(1)));
                let most = (width / wide).min(height / high);
                let is_capped = matches!(self, Self::Within(..));
                let scale = if is_capped { scale.min(most) } else { most };
                let (w, h) = (wide * scale, high * scale);
                vec![place((width - w) / 2.0, (height - h) / 2.0, w, h)]
            }
            Self::Nothing | Self::Own | Self::Card(_) | Self::Alone(..) | Self::Grid(0 | 1) => {
                vec![place(0.0, 0.0, width, height)]
            }
            Self::Squares(count) => {
                let (beside, side) = Self::squares(width, scale);
                let step = side + BETWEEN * scale;
                #[allow(clippy::cast_precision_loss, reason = "a few rows")]
                let at = |at: usize| (step * (at % beside) as f64, step * (at / beside) as f64);
                let places = (0..count).map(at);
                places.map(|(x, y)| place(x, y, side, side)).collect()
            }
            Self::Grid(2) => [0.0, w + gap].map(|x| place(x, 0.0, w, height)).to_vec(),
            Self::Grid(3) => {
                let part = (width - gap) / 3.0;
                let beside = 2.0 * part + gap;
                vec![
                    place(0.0, 0.0, 2.0 * part, height),
                    place(beside, 0.0, part, h),
                    place(beside, h + gap, part, h),
                ]
            }
            Self::Grid(_) => [0.0, h + gap]
                .iter()
                .flat_map(|y| [0.0, w + gap].map(|x| place(x, *y, w, h)))
                .collect(),
        }
    }
}

glib::wrapper! {
    pub struct Planned(ObjectSubclass<imp::Planned>) @extends gtk::LayoutManager;
}

impl Planned {
    /// A box whose children go where the plan says.
    pub fn parent(class: &str) -> (gtk::Box, Self) {
        let plan: Self = glib::Object::new();
        let parent = gtk::Box::builder()
            .css_classes([class])
            .halign(gtk::Align::Start)
            // Its size is the plan's, whatever is in it.
            .hexpand(false)
            .vexpand(false)
            .build();
        parent.set_layout_manager(Some(plan.clone()));
        (parent, plan)
    }

    pub fn set_plan(&self, plan: Plan, scale: f64) {
        if self.imp().plan.replace((plan, scale)) != (plan, scale) {
            self.layout_changed();
        }
    }

    /// Whether it is in a message of the boxed layout, where everything is narrower.
    pub fn set_in_line(&self, is_line: bool) {
        if self.imp().is_line.replace(is_line) != is_line {
            self.layout_changed();
        }
    }
}

mod imp {
    use std::cell::Cell;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, gsk};

    use super::{LINE, Plan};
    use crate::line_length::zeros_wide;

    #[derive(Debug, Default)]
    pub struct Planned {
        /// And what a px of it comes to.
        pub(super) plan: Cell<(Plan, f64)>,
        pub(super) is_line: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Planned {
        const NAME: &'static str = "SnowdropPlanned";
        type Type = super::Planned;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Planned {}

    fn children(parent: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> {
        std::iter::successors(parent.first_child(), WidgetExt::next_sibling)
            .filter(WidgetExt::should_layout)
    }

    #[allow(clippy::cast_possible_truncation, reason = "a size on a screen")]
    fn px(size: f64) -> i32 {
        size.round() as i32
    }

    impl LayoutManagerImpl for Planned {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            parent: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let (plan, scale) = self.plan.get();
            let natural = if plan == Plan::Own {
                let wide = children(parent).map(|c| c.measure(gtk::Orientation::Horizontal, -1).1);
                wide.max().unwrap_or(0)
            } else {
                px(plan.width() * scale)
            };
            let natural = if self.is_line.get() {
                natural.min(zeros_wide(LINE, parent))
            } else {
                natural
            };
            if orientation == gtk::Orientation::Horizontal {
                let least = match plan {
                    Plan::Own | Plan::Card(_) => {
                        children(parent).map(|c| c.measure(orientation, -1).0).max()
                    }
                    // A picture gets by with any place.
                    _ => None,
                };
                let least = least.unwrap_or(0);
                return (least, natural.max(least), -1, -1);
            }
            // There may be more room than it takes.
            let width = if matches!(plan, Plan::Squares(_)) && for_size >= 0 {
                for_size
            } else if for_size < 0 {
                natural
            } else {
                for_size.min(natural)
            };
            let height = plan.height(f64::from(width), scale).map(px);
            let height = height.or_else(|| {
                children(parent)
                    .map(|c| c.measure(orientation, width).1)
                    .max()
            });
            let height = height.unwrap_or(0);
            // A picture is as low as its place is narrow, and that is not said here.
            let any = for_size < 0 && matches!(plan, Plan::Alone(..) | Plan::Squares(_));
            (if any { 0 } else { height }, height, -1, -1)
        }

        fn allocate(&self, parent: &gtk::Widget, width: i32, height: i32, _: i32) {
            let (plan, scale) = self.plan.get();
            let places = plan.places(f64::from(width), f64::from(height), scale);
            for (child, place) in children(parent).zip(places) {
                // What does not fit into its place is cut off there.
                let (least_wide, ..) = child.measure(gtk::Orientation::Horizontal, -1);
                let wide = place.width().max(least_wide);
                let (least_high, ..) = child.measure(gtk::Orientation::Vertical, wide);
                let high = place.height().max(least_high);
                #[allow(clippy::cast_precision_loss, reason = "a place on a screen")]
                let at = gtk::graphene::Point::new(
                    (place.x() - (wide - place.width()) / 2) as f32,
                    (place.y() - (high - place.height()) / 2) as f32,
                );
                child.allocate(wide, high, -1, Some(gsk::Transform::new().translate(&at)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(plan: Plan, width: f64, scale: f64) -> Vec<(i32, i32, i32, i32)> {
        let height = plan.height(width, scale).expect("a grid has one");
        let places = plan.places(width, height, scale);
        let place = |p: &gdk::Rectangle| (p.x(), p.y(), p.width(), p.height());
        places.iter().map(place).collect()
    }

    #[test]
    fn a_picture_alone_keeps_its_shape_where_there_is_less_room() {
        assert_eq!(
            placed(Plan::Alone(400, 200), 400.0, 1.0),
            [(0, 0, 400, 200)]
        );
        assert_eq!(placed(Plan::Alone(400, 200), 100.0, 1.0), [(0, 0, 100, 50)]);
    }

    #[test]
    fn squares_fill_the_width() {
        let shown = placed(Plan::Squares(5), 340.0, 1.0);
        assert_eq!(shown[..2], [(0, 0, 112, 112), (114, 0, 112, 112)]);
        assert_eq!(shown[3], (0, 114, 112, 112));
        assert_eq!(Plan::Squares(5).height(340.0, 1.0), Some(226.0));
        assert_eq!(Plan::Squares(0).height(340.0, 1.0), Some(0.0));
        assert_eq!(placed(Plan::Squares(2), 50.0, 1.0)[1], (0, 52, 50, 50));
    }

    #[test]
    fn one_in_the_middle_is_made_smaller_but_never_larger() {
        let placed = |width, height, scale| {
            let places = Plan::Within(400, 200).places(width, height, scale);
            let place = &places[0];
            (place.x(), place.y(), place.width(), place.height())
        };
        assert_eq!(placed(1000.0, 800.0, 1.0), (300, 300, 400, 200));
        assert_eq!(placed(1000.0, 800.0, 0.5), (400, 350, 200, 100));
        assert_eq!(placed(200.0, 800.0, 1.0), (0, 350, 200, 100));
        assert_eq!(placed(1000.0, 100.0, 1.0), (400, 0, 200, 100));
    }

    #[test]
    fn more_of_them_share_the_place() {
        assert_eq!(
            placed(Plan::Grid(2), 400.0, 1.0),
            [(0, 0, 198, 200), (202, 0, 198, 200)]
        );
        assert_eq!(
            placed(Plan::Grid(3), 400.0, 1.0),
            [(0, 0, 264, 300), (268, 0, 132, 148), (268, 152, 132, 148)]
        );
        assert_eq!(
            placed(Plan::Grid(4), 200.0, 0.5),
            [
                (0, 0, 99, 74),
                (101, 0, 99, 74),
                (0, 76, 99, 74),
                (101, 76, 99, 74)
            ]
        );
    }
}
