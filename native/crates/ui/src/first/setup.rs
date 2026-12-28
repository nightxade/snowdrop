//! What the window shows in place of the chats while there is something to do first.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_view::setup::{Download, Setup, go_back};

use super::ask::Ask;
use super::download::GetSignalCli;
use super::link::Link;
use super::welcome::Welcome;
use super::{Ground, Shown, back};
use crate::context::Context;
use crate::popover;

pub struct Layer {
    pub root: gtk::Box,
    _inner: Rc<Inner>,
    _watching: [Subscription; 3],
}

struct Inner {
    context: Context,
    root: gtk::Box,
    chats: gtk::Widget,
    now: RefCell<Option<(Setup, Rc<dyn Shown>)>>,
}

impl Layer {
    /// `chats` is hidden while something is shown here.
    pub fn new(context: &Context, chats: &impl IsA<gtk::Widget>) -> Self {
        let root = gtk::Box::builder().visible(false).build();
        let inner = Rc::new(Inner {
            context: context.clone(),
            root: root.clone(),
            chats: chats.clone().upcast(),
            now: RefCell::default(),
        });
        inner.look();
        let with = Rc::downgrade(&inner);
        let watching = Setup::on_change(&context.app, move || {
            if let Some(inner) = with.upgrade() {
                inner.look();
            }
        });
        Self {
            root,
            _inner: inner,
            _watching: watching,
        }
    }
}

impl Inner {
    fn look(self: &Rc<Self>) {
        let next = Setup::of(&self.context.app);
        if self.now.borrow().as_ref().map(|(setup, _)| setup) == next.as_ref() {
            return;
        }
        if let Some(window) = self.root.root().and_downcast::<gtk::Window>() {
            popover::close_all(&window);
            GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
        }
        drop(self.now.take());
        while let Some(before) = self.root.first_child() {
            self.root.remove(&before);
        }
        self.root.set_visible(next.is_some());
        self.chats.set_visible(next.is_none());
        let Some(next) = next else { return };
        let shown = self.build(&next);
        self.now.replace(Some((next, shown)));
        // It is not on the screen yet.
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let first = this.upgrade().and_then(|this| {
                let now = this.now.borrow();
                now.as_ref().and_then(|(_, shown)| shown.first())
            });
            if let Some(first) = first {
                first.grab_focus();
            }
        });
    }

    fn build(&self, setup: &Setup) -> Rc<dyn Shown> {
        let context = &self.context;
        let shown: Rc<dyn Shown> = match setup {
            Setup::Welcome => Rc::new(Welcome::new(context)),
            Setup::Link => Rc::new(Link::new(context, false)),
            Setup::Relink => Rc::new(Link::new(context, true)),
            Setup::Account => Ask::for_account(context),
            Setup::Missing(why) => Ask::for_path(context, why.as_deref()),
            Setup::Download => match Download::of(&context.app) {
                Some(download) => Rc::new(GetSignalCli::new(download)),
                None => Ask::for_path(context, None),
            },
        };
        let with = context.clone();
        let scale = Rc::new(move || with.scale());
        let ground = if *setup == Setup::Welcome {
            Ground::welcome(scale)
        } else {
            Ground::new(scale)
        };
        ground.column.append(shown.root());
        if !matches!(setup, Setup::Welcome | Setup::Relink) {
            ground.column.append(&self.way_back());
        }
        self.root.append(&ground.root);
        shown
    }

    fn way_back(&self) -> gtk::Button {
        let back = back("Use the demo or another daemon");
        let context = self.context.clone();
        back.connect_clicked(move |_| {
            // The choice is shown at once, whether or not it could be saved.
            let saved = go_back(&context.app);
            context.spawn(async move {
                if saved.await.is_err() {
                    log::error!("going back to the choice was not saved");
                }
            });
        });
        back
    }
}
