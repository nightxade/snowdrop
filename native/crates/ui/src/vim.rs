//! What Vim mode does to the window, while it is on.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_plugins::VimMode;
use snowdrop_vim::Mode;

use crate::context::Context;
use crate::style::Mark;

/// Holds on to a [`follow`].
pub struct Following {
    _switched: Subscription,
    _to_it: Rc<RefCell<Vec<Subscription>>>,
}

/// The mode, if it is on.
pub fn mode(context: &Context) -> Option<VimMode> {
    let all = context.app.plugins.slots.vim.all();
    all.last().map(|vim| (**vim).clone())
}

/// Gives what shows the mode the look for it.
pub fn mark(shown: &impl IsA<gtk::Widget>, mode: Mode) {
    shown.mark("normal", mode == Mode::Normal);
    let is_visual = matches!(mode, Mode::Visual | Mode::VisualLine);
    shown.mark("visual", is_visual);
}

/// Calls `meet` now and whenever Vim mode is switched on or off. What it answers is kept until
/// then.
pub fn follow(
    context: &Context,
    meet: impl Fn(Option<&VimMode>) -> Vec<Subscription> + 'static,
) -> Following {
    let to_it = Rc::new(RefCell::new(meet(mode(context).as_ref())));
    let (with, kept) = (context.clone(), Rc::clone(&to_it));
    let switched = context.app.plugins.slots.vim.subscribe(move || {
        kept.take();
        let next = meet(mode(&with).as_ref());
        kept.replace(next);
    });
    Following {
        _switched: switched,
        _to_it: to_it,
    }
}

/// Takes the focus from everything when Vim mode asks for that.
pub fn let_go(context: &Context, window: &gtk::Window) -> Following {
    let window = window.downgrade();
    follow(context, move |vim| {
        let window = window.clone();
        let lets_go = vim.map(|vim| {
            vim.lets_go().subscribe(move |()| {
                if let Some(window) = window.upgrade() {
                    gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
                }
            })
        });
        lets_go.into_iter().collect()
    })
}
