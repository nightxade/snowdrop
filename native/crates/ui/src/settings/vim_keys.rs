//! The keys of Vim mode. They can be read here, not changed.

use gtk::prelude::*;
use snowdrop_view::vim_keys;

use super::rows::Content;
use crate::context::Context;
use crate::dialogs::shortcuts::group;

pub fn page(context: &Context) -> Content {
    let mut page = Content::new();
    page.remark(
        "Vim keys work when you aren’t typing, and in the composer’s Normal mode. They can’t be \
         rebound one by one; the leader key is a plugin setting.",
    );
    let groups = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["shortcut-groups"])
        .build();
    for (title, keys) in vim_keys(&context.app) {
        groups.append(&group(&title, &keys));
    }
    page.around(&groups);
    page
}
