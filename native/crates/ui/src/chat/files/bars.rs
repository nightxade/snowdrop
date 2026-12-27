//! The bars of a waveform, or a stretch of them, in the colour of the text.

use std::ops::Range;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

glib::wrapper! {
    pub struct Bars(ObjectSubclass<imp::Bars>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Bars {
    pub fn new(class: &str) -> Self {
        glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .property("css-classes", [class].to_value())
            .property("can-target", false)
            .build()
    }

    /// Draws `shown` of `bars`, each from 0 to 1, with what a px of the design comes to.
    pub fn draw(&self, bars: &[f64], shown: Range<usize>, scale: f64) {
        let next = imp::Drawing {
            bars: bars.to_vec(),
            shown,
            scale,
        };
        let same = *self.imp().drawing.borrow() == next;
        if !same {
            self.imp().drawing.replace(next);
            self.queue_draw();
        }
    }
}

mod imp {
    use std::cell::RefCell;
    use std::ops::Range;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene, gsk};

    const GAP: f64 = 2.0;
    const WIDEST: f64 = 4.0;
    const LOWEST: f64 = 3.0;
    const HIGHEST: f64 = 24.0;

    #[derive(Debug, Default, PartialEq)]
    pub struct Drawing {
        pub bars: Vec<f64>,
        pub shown: Range<usize>,
        pub scale: f64,
    }

    #[derive(Debug, Default)]
    pub struct Bars {
        pub(super) drawing: RefCell<Drawing>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Bars {
        const NAME: &'static str = "SnowdropBars";
        type Type = super::Bars;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("bars");
        }
    }

    impl ObjectImpl for Bars {}

    impl WidgetImpl for Bars {
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "a place on a screen"
        )]
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Drawing { bars, shown, scale } = &*self.drawing.borrow();
            let (width, height) = (
                f64::from(self.obj().width()),
                f64::from(self.obj().height()),
            );
            let gap = GAP * scale;
            let each = (width + gap) / bars.len() as f64;
            let wide = (each - gap).clamp(1.0, WIDEST * scale);
            let color = self.obj().color();
            for at in shown.clone() {
                let high = (LOWEST + bars[at] * (HIGHEST - LOWEST)) * scale;
                let bar = graphene::Rect::new(
                    (at as f64 * each.min(wide + gap)) as f32,
                    ((height - high) / 2.0) as f32,
                    wide as f32,
                    high as f32,
                );
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bar, *scale as f32));
                snapshot.append_color(&color, &bar);
                snapshot.pop();
            }
        }
    }
}
