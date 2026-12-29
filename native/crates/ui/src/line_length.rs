//! Text that breaks after so many zeros' width, as `ch` has it on the web. GTK can only be told a
//! number of letters, and takes them to be wider or narrower than a zero is.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

glib::wrapper! {
    pub struct LineLength(ObjectSubclass<imp::LineLength>) @extends gtk::LayoutManager;
}

/// `text` in a box of its own, with lines no longer than `zeros`. The box shows when the text does.
pub fn in_lines_of(zeros: i32, text: &gtk::Label) -> gtk::Box {
    let layout: LineLength = glib::Object::new();
    layout.imp().zeros.set(zeros);
    let around = gtk::Box::builder().layout_manager(&layout).build();
    text.bind_property("visible", &around, "visible")
        .sync_create()
        .build();
    around.append(text);
    around
}

/// How wide so many zeros are, in the font `widget` has now.
pub fn zeros_wide(zeros: i32, widget: &impl IsA<gtk::Widget>) -> i32 {
    let zeros = "0".repeat(usize::try_from(zeros).unwrap_or_default());
    widget.create_pango_layout(Some(&zeros)).pixel_size().0
}

mod imp {
    use std::cell::Cell;

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[derive(Debug, Default)]
    pub struct LineLength {
        pub(super) zeros: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LineLength {
        const NAME: &'static str = "SnowdropLineLength";
        type Type = super::LineLength;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for LineLength {}

    impl LineLength {
        /// The longest line there may be, in the font the text has now.
        fn longest(&self, text: &gtk::Widget) -> i32 {
            super::zeros_wide(self.zeros.get(), text)
        }
    }

    impl LayoutManagerImpl for LineLength {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            around: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let Some(text) = around.first_child() else {
                return (0, 0, -1, -1);
            };
            let longest = self.longest(&text);
            if orientation == gtk::Orientation::Horizontal {
                let (least, natural, ..) = text.measure(orientation, -1);
                return (least, natural.min(longest).max(least), -1, -1);
            }
            let width = if for_size < 0 {
                longest
            } else {
                for_size.min(longest)
            };
            text.measure(orientation, width)
        }

        fn allocate(&self, around: &gtk::Widget, width: i32, height: i32, baseline: i32) {
            if let Some(text) = around.first_child() {
                text.allocate(width.min(self.longest(&text)), height, baseline, None);
            }
        }
    }
}
