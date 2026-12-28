//! Keeps the keyboard on the page when what had it goes: a "Reset" with nothing left to reset, a
//! card that was filtered away. It goes to the nearest control that stays.

use std::cell::RefCell;

use gtk::glib;
use gtk::prelude::*;

/// The class of a control that gets it before others in the same row.
pub const ANCHOR: &str = "data-focus-anchor";

/// What had the focus, and what was around it then.
struct Before {
    control: gtk::Widget,
    /// What it was in, the nearest first.
    around: Vec<gtk::Widget>,
    /// All controls of the page, in their order.
    controls: Vec<gtk::Widget>,
}

fn is_control(widget: &gtk::Widget) -> bool {
    widget.is_focusable() && widget.is_sensitive()
}

fn controls(root: &gtk::Widget, all: &mut Vec<gtk::Widget>) {
    let children = std::iter::successors(root.first_child(), WidgetExt::next_sibling);
    for child in children.filter(WidgetExt::get_visible) {
        if is_control(&child) {
            all.push(child);
        } else {
            controls(&child, all);
        }
    }
}

/// The first thing in `root` that takes the keyboard.
pub fn first(root: &gtk::Widget) -> Option<gtk::Widget> {
    if is_control(root) {
        return Some(root.clone());
    }
    let mut all = Vec::new();
    controls(root, &mut all);
    all.into_iter().next()
}

/// What is closest to `control`, which can not take the keyboard now, and comes first there.
pub fn beside(control: &gtk::Widget) -> Option<gtk::Widget> {
    let mut around = std::iter::successors(control.parent(), WidgetExt::parent);
    around.find_map(|around| {
        let mut all = Vec::new();
        controls(&around, &mut all);
        let anchored = all.iter().position(|one| one.has_css_class(ANCHOR));
        (!all.is_empty()).then(|| all.swap_remove(anchored.unwrap_or(0)))
    })
}

impl Before {
    fn new(page: &gtk::Widget, control: &gtk::Widget) -> Option<Self> {
        if !control.is_ancestor(page) {
            return None;
        }
        let around = std::iter::successors(control.parent(), WidgetExt::parent);
        let mut all = Vec::new();
        controls(page, &mut all);
        Some(Self {
            around: around.take_while(|one| one != page).collect(),
            control: control.clone(),
            controls: all,
        })
    }

    /// In the closest thing around it that still has a control: the row's anchor, then one of the
    /// same kind, then the closest, the one before on a tie.
    fn nearest(&self, page: &gtk::Widget) -> Option<&gtk::Widget> {
        let at = self.controls.iter().position(|one| *one == self.control)?;
        let around = self.around.iter().chain([page]);
        for around in around.filter(|one| one.is_mapped()) {
            let there: Vec<_> = self
                .controls
                .iter()
                .enumerate()
                .filter(|(_, one)| **one != self.control && one.is_mapped() && is_control(one))
                .filter(|(_, one)| one.is_ancestor(around))
                .collect();
            let anchored = |one: &gtk::Widget| one.has_css_class(ANCHOR);
            let same = |one: &gtk::Widget| one.type_() == self.control.type_();
            let kinds: [&dyn Fn(&gtk::Widget) -> bool; 3] = [&anchored, &same, &|_| true];
            let nearest = kinds.iter().find_map(|kind| {
                let those = there.iter().filter(|(_, one)| kind(one));
                those.min_by_key(|(place, _)| (place.abs_diff(at), *place))
            });
            if let Some((_, one)) = nearest {
                return Some(one);
            }
        }
        None
    }
}

/// From now on, for as long as `page` is there.
pub fn keep(page: &gtk::Widget) {
    let before: RefCell<Option<Before>> = RefCell::default();
    let watching: RefCell<Option<(gtk::Window, glib::SignalHandlerId)>> = RefCell::default();
    let before = std::rc::Rc::new(before);
    let watching = std::rc::Rc::new(watching);
    let watches = std::rc::Rc::clone(&watching);
    page.connect_map(move |page| {
        let Some(window) = page.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let (weak, before) = (page.downgrade(), std::rc::Rc::clone(&before));
        let id = window.connect_focus_widget_notify(move |window| {
            let Some(page) = weak.upgrade() else { return };
            let focus = GtkWindowExt::focus(window);
            let gone = before.take();
            let next = gone.filter(|gone| !gone.control.is_mapped());
            if let Some(next) = next.as_ref().and_then(|gone| gone.nearest(&page)) {
                // The window is still at moving it.
                let next = next.clone();
                glib::idle_add_local_once(move || {
                    next.grab_focus();
                });
                return;
            }
            before.replace(focus.and_then(|focus| Before::new(&page, &focus)));
        });
        if let Some((window, old)) = watching.replace(Some((window, id))) {
            window.disconnect(old);
        }
    });
    page.connect_unmap(move |_| {
        if let Some((window, id)) = watches.take() {
            window.disconnect(id);
        }
    });
}
