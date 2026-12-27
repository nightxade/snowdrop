//! Holds what the window shows, and says how wide it is. It asks for no width itself: a layout for
//! a wide window would else keep the window from becoming narrow.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

glib::wrapper! {
    pub struct Room(ObjectSubclass<imp::Room>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Room {
    pub fn around(child: &impl IsA<gtk::Widget>) -> Self {
        let room: Self = glib::Object::builder()
            .property("overflow", gtk::Overflow::Hidden)
            .property("vexpand", true)
            .build();
        child.set_parent(&room);
        room
    }

    /// Calls `then` with each new width. It may change what is in here.
    pub fn on_width(&self, then: impl Fn(i32) + 'static) {
        self.imp().then.replace(Some(std::rc::Rc::new(then)));
    }
}

mod imp {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    type Then = Rc<dyn Fn(i32)>;

    #[derive(Default)]
    pub struct Room {
        pub then: RefCell<Option<Then>>,
        width: Cell<i32>,
    }

    impl std::fmt::Debug for Room {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Room").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Room {
        const NAME: &'static str = "SnowdropRoom";
        type Type = super::Room;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Room {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Room {
        fn measure(&self, way: gtk::Orientation, other: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            if way == gtk::Orientation::Horizontal {
                let (_, natural, ..) = child.measure(way, other);
                return (0, natural, -1, -1);
            }
            let least = child.measure(gtk::Orientation::Horizontal, -1).0;
            let width = if other < 0 { other } else { other.max(least) };
            let (least, natural, ..) = child.measure(way, width);
            (least, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            if let Some(child) = self.obj().first_child() {
                let least = child.measure(gtk::Orientation::Horizontal, -1).0;
                child.allocate(width.max(least), height, -1, None);
            }
            if self.width.replace(width) == width {
                return;
            }
            // Nothing may change while sizes are given out.
            let of = self.obj().downgrade();
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                if let Some(room) = of.upgrade() {
                    let imp = room.imp();
                    let then = imp.then.borrow().clone();
                    if let Some(then) = then {
                        then(imp.width.get());
                    }
                }
                glib::ControlFlow::Break
            });
        }
    }
}
