//! How loud it was lately, with the last moment at the end.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

glib::wrapper! {
    pub struct LevelBars(ObjectSubclass<imp::LevelBars>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for LevelBars {
    fn default() -> Self {
        glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .property("css-classes", ["recorder-levels"].to_value())
            .property("overflow", gtk::Overflow::Hidden)
            .property("hexpand", true)
            .property("valign", gtk::Align::Center)
            .build()
    }
}

impl LevelBars {
    /// Each from 0 to 255, with what a px of the design comes to.
    pub fn draw(&self, levels: &[u8], scale: f64) {
        self.imp().levels.replace(levels.to_vec());
        self.imp().scale.set(scale);
        self.queue_draw();
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene, gsk};

    const WIDE: f64 = 3.0;
    const GAP: f64 = 2.0;
    const LOWEST: f64 = 2.0;

    #[derive(Debug, Default)]
    pub struct LevelBars {
        pub(super) levels: RefCell<Vec<u8>>,
        pub(super) scale: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LevelBars {
        const NAME: &'static str = "SnowdropLevelBars";
        type Type = super::LevelBars;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("levels");
        }
    }

    impl ObjectImpl for LevelBars {}

    impl WidgetImpl for LevelBars {
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (scale, height) = (self.scale.get(), f64::from(widget.height()));
            let color = widget.color();
            let mut end = f64::from(widget.width());
            for level in self.levels.borrow().iter().rev() {
                if end <= 0.0 {
                    break;
                }
                let high = (f64::from(*level) / 255.0 * height).max(LOWEST * scale);
                let bar = graphene::Rect::new(
                    (end - WIDE * scale) as f32,
                    ((height - high) / 2.0) as f32,
                    (WIDE * scale) as f32,
                    high as f32,
                );
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bar, scale as f32));
                snapshot.append_color(&color, &bar);
                snapshot.pop();
                end -= (WIDE + GAP) * scale;
            }
        }
    }
}
