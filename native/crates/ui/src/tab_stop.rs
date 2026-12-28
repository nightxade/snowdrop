//! A box that Tab stops at, before what is in it. To GTK's own box the focus comes only when it is
//! put there: Tab passes it by, focusable or not.

use gtk::glib;
use gtk::prelude::*;

glib::wrapper! {
    pub struct TabStop(ObjectSubclass<imp::TabStop>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

pub fn tab_stop(class: &str, orientation: gtk::Orientation, role: gtk::AccessibleRole) -> gtk::Box {
    let stop: TabStop = glib::Object::builder()
        .property("orientation", orientation)
        .property("accessible-role", role)
        .property("focusable", true)
        .build();
    stop.add_css_class(class);
    stop.upcast()
}

mod imp {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[derive(Debug, Default)]
    pub struct TabStop;

    #[glib::object_subclass]
    impl ObjectSubclass for TabStop {
        const NAME: &'static str = "SnowdropTabStop";
        type Type = super::TabStop;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for TabStop {}
    impl BoxImpl for TabStop {}

    impl WidgetImpl for TabStop {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            use gtk::DirectionType::{TabBackward, TabForward};
            let stop = self.obj();
            let is_inside = stop.focus_child().is_some();
            match direction {
                TabForward if !stop.is_focus() && !is_inside => stop.grab_focus(),
                TabBackward if stop.is_focus() => false,
                TabBackward => self.parent_focus(direction) || stop.grab_focus(),
                _ => self.parent_focus(direction),
            }
        }
    }
}
