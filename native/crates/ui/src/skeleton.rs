//! What stands in for text that still loads.

use gtk::prelude::*;

/// A line that takes so many percent of the room there is.
pub fn bar(percent: i32) -> gtk::Grid {
    let grid = gtk::Grid::builder().column_homogeneous(true).build();
    let empty = || gtk::Box::builder().hexpand(true).build();
    let bar = empty();
    bar.add_css_class("skeleton");
    grid.attach(&bar, 0, 0, percent, 1);
    grid.attach(&empty(), percent, 0, 100 - percent, 1);
    grid
}

/// Where a face will be.
pub fn face() -> gtk::Box {
    gtk::Box::builder()
        .css_classes(["skeleton", "face"])
        .build()
}
