//! A panel that slides in over the window from one side of it, where there is no room beside the
//! chat. Escape and a click beside it close it.

use std::rc::Rc;

use gtk::accessible::Property;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{gdk, glib};

use crate::behind::Behind;
use crate::context::Context;
use crate::parts::holds_focus;

/// From which side it comes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    #[default]
    Left,
    Right,
}

#[derive(Clone)]
pub struct Sheet {
    pub root: gtk::Box,
    context: Context,
    slide: Slide,
    pub behind: Rc<Behind>,
}

impl Sheet {
    /// `closes` is called when the user turns away from it, and is to close it.
    pub fn new(
        context: &Context,
        behind: &impl IsA<gtk::Widget>,
        edge: Edge,
        closes: impl Fn() + 'static,
    ) -> Self {
        let slide: Slide = glib::Object::builder()
            .property("hexpand", true)
            .property("focusable", true)
            .property("accessible-role", gtk::AccessibleRole::Dialog)
            .build();
        slide.add_css_class("slide");
        slide.imp().edge.set(edge);
        slide.update_property(&[Property::Modal(true)]);
        let root = gtk::Box::builder()
            .css_classes(["modal-layer", "sheet-layer"])
            .visible(false)
            .build();
        root.append(&slide);
        let sheet = Self {
            root,
            context: context.clone(),
            slide,
            behind: Rc::new(Behind::new(&context.around(), behind)),
        };
        sheet.listen(Rc::new(closes));
        sheet
    }

    fn listen(&self, closes: Rc<dyn Fn()>) {
        let keys = gtk::EventControllerKey::new();
        let ends = Rc::clone(&closes);
        keys.connect_key_pressed(move |_, key, _, _| {
            let is_escape = key == gdk::Key::Escape;
            if is_escape {
                ends();
            }
            is_escape.into()
        });
        self.root.add_controller(keys);
        let click = gtk::GestureClick::new();
        let (slide, behind) = (self.slide.clone(), Rc::clone(&self.behind));
        click.connect_pressed(move |click, _, x, y| {
            let on = click
                .widget()
                .and_then(|layer| layer.pick(x, y, gtk::PickFlags::DEFAULT));
            let beside = on.is_none_or(|on| on == slide);
            if beside && !behind.is_stray() {
                closes();
            }
        });
        self.root.add_controller(click);
    }

    pub fn say(&self, label: &str) {
        self.slide.update_property(&[Property::Label(label)]);
    }

    /// Puts something in it, which had no other place. It keeps the focus it had.
    pub fn hold(&self, child: &impl IsA<gtk::Widget>) {
        child.set_parent(&self.slide);
    }

    /// Takes out what is in it.
    pub fn release(&self) {
        if let Some(child) = self.slide.first_child() {
            child.unparent();
        }
    }

    pub fn is_open(&self) -> bool {
        self.root.get_visible()
    }

    /// The keyboard goes to the sheet, and on from there.
    pub fn open(&self) {
        if !self.is_open() {
            self.behind.note_opener();
            // Over one that is open already.
            if let Some(parent) = self.root.parent() {
                self.root.insert_before(&parent, None::<&gtk::Widget>);
            }
            self.slide.imp().scale.set(self.context.scale());
            self.root.set_visible(true);
            self.slide.imp().slide_in();
        }
        if !holds_focus(&self.slide) {
            self.slide.grab_focus();
        }
        self.behind.cut_off();
    }

    /// The keyboard goes back to where it was.
    pub fn close(&self) {
        if self.is_open() {
            self.behind.give_back();
            self.root.set_visible(false);
        }
    }

    /// `hand_over` gives the keyboard to something else. Left nowhere it goes back, too.
    pub fn close_for(&self, hand_over: impl FnOnce()) {
        if !self.is_open() {
            return;
        }
        self.behind.let_in();
        hand_over();
        // Nobody took it: GTK would give it to the first thing it finds.
        if holds_focus(&self.root) {
            self.behind.give_back();
        }
        self.root.set_visible(false);
    }
}

glib::wrapper! {
    pub struct Slide(ObjectSubclass<imp::Slide>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

mod imp {
    use std::cell::Cell;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene, gsk};

    use super::Edge;
    use crate::frames::each_frame;

    /// Left free beside it.
    const BESIDE: f64 = 48.0;
    /// In microseconds.
    const TAKES: f64 = 200_000.0;

    #[derive(Debug, Default)]
    pub struct Slide {
        pub edge: Cell<Edge>,
        pub scale: Cell<f64>,
        /// How far out it still is, from 1 to 0.
        out: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Slide {
        const NAME: &'static str = "SnowdropSheet";
        type Type = super::Slide;
        type ParentType = gtk::Widget;
    }

    impl Slide {
        pub fn slide_in(&self) {
            let slide = self.obj();
            if !slide.settings().is_gtk_enable_animations() {
                self.out.set(0.0);
                return;
            }
            self.out.set(1.0);
            let begun = Cell::new(None);
            each_frame(&*slide, move |slide, clock| {
                let now = clock.frame_time();
                let from = begun.get().unwrap_or(now);
                begun.set(Some(from));
                #[allow(clippy::cast_precision_loss, reason = "a part of a second")]
                let left = 1.0 - ((now - from) as f64 / TAKES).min(1.0);
                slide.imp().out.set(left.powi(3));
                slide.queue_allocate();
                if left > 0.0 {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        }
    }

    impl ObjectImpl for Slide {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Slide {
        /// It takes what the window has, and asks for nothing.
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "places on a screen"
        )]
        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let Some(child) = self.obj().first_child() else {
                return;
            };
            let (least, natural, ..) = child.measure(gtk::Orientation::Horizontal, -1);
            let room = width - (BESIDE * self.scale.get()).round() as i32;
            let wide = natural.min(room).max(least);
            let out = (f64::from(wide) * self.out.get()).round() as i32;
            let left = match self.edge.get() {
                Edge::Left => -out,
                Edge::Right => width - wide + out,
            };
            let least = child.measure(gtk::Orientation::Vertical, wide).0;
            let at = graphene::Point::new(left as f32, 0.0);
            let there = gsk::Transform::new().translate(&at);
            child.allocate(wide, height.max(least), -1, Some(there));
        }
    }
}
