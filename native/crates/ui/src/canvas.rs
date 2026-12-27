//! A small picture that is drawn, in colours that are not those of the window's own look.

use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{gdk, glib, graphene, gsk};

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    /// `draw` is told how wide and high it is. The stylesheet says how large it wants to be.
    pub fn new(class: &str, draw: impl Fn(&Pen<'_>, f32, f32) + 'static) -> Self {
        let canvas: Self = glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .build();
        canvas.add_css_class(class);
        canvas.set_overflow(gtk::Overflow::Hidden);
        canvas.draw(draw);
        canvas
    }

    pub fn draw(&self, draw: impl Fn(&Pen<'_>, f32, f32) + 'static) {
        self.imp().draw.replace(Some(Box::new(draw)));
        self.queue_draw();
    }
}

/// Draws boxes.
#[allow(missing_debug_implementations, reason = "it only lives while drawing")]
pub struct Pen<'a>(&'a gtk::Snapshot);

impl Pen<'_> {
    pub fn fill(&self, [x, y, width, height]: [f32; 4], round: f32, colour: &gdk::RGBA) {
        let rect = graphene::Rect::new(x, y, width, height);
        let clip = gsk::RoundedRect::from_rect(rect, round);
        self.0.push_rounded_clip(&clip);
        self.0.append_color(colour, &rect);
        self.0.pop();
    }
}

/// `#rrggbb` as GTK has it.
pub fn colour(hex: &str) -> gdk::RGBA {
    gdk::RGBA::parse(hex).unwrap_or(gdk::RGBA::BLACK)
}

mod imp {
    use std::cell::RefCell;

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    use super::Pen;

    type Draw = Box<dyn Fn(&Pen<'_>, f32, f32)>;

    #[derive(Default)]
    pub struct Canvas {
        pub(super) draw: RefCell<Option<Draw>>,
    }

    impl std::fmt::Debug for Canvas {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Canvas").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "SnowdropCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let canvas = self.obj();
            #[allow(clippy::cast_precision_loss, reason = "a size on a screen")]
            let (width, height) = (canvas.width() as f32, canvas.height() as f32);
            if let Some(draw) = &*self.draw.borrow() {
                draw(&Pen(snapshot), width, height);
            }
        }
    }
}
