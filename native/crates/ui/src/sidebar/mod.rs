//! The chats of the place on show, and the account under them.

mod account;
mod anchor;
mod carried;
mod header;
mod list;
mod row;

use gtk::prelude::*;
use snowdrop_core::Subscription;

use crate::boxed;
use crate::context::Context;
use crate::style::Mark;

pub use header::{space_options, with_keys};
pub use list::Handle;

pub struct Sidebar {
    pub root: gtk::Box,
    _watching: Vec<Subscription>,
}

impl Sidebar {
    pub fn new(context: &Context) -> Self {
        let (header, titles) = header::header(context);
        let (list, chats) = list::list(context);
        let (account, about) = account::panel(context);
        let chats_pane = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .vexpand(true)
            .build();
        chats_pane.hook("sidebar");
        chats_pane.append(&boxed::title("chats"));
        chats_pane.append(&header);
        chats_pane.append(&list);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["sidebar-column"])
            // What is in it may grow, it does not.
            .hexpand(false)
            .build();
        root.append(&chats_pane);
        root.append(&account);
        let mut watching = vec![titles, chats];
        watching.extend(about);
        Self {
            root,
            _watching: watching,
        }
    }
}
