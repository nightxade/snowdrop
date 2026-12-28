//! How the window is laid out: where there is no room for everything beside the chat, the panels
//! open over it.

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::stores::ui::Ui;
use snowdrop_theme::gtk_css::attribute_class;

use crate::chat::Side;
use crate::context::Context;
use crate::parts::holds_focus;
use crate::popover;
use crate::room::Room;
use crate::sheet::{Edge, Sheet};
use crate::style::Mark;

/// Below so many px of the design the look changes: it says so with `data-below-…` on the window.
const LIMITS: [(f64, &str); 7] = [
    (380.0, "below-380"),
    (479.98, "below-480"),
    (520.0, "below-520"),
    (600.0, "below-600"),
    (639.98, "below-640"),
    (DRAWER, "below-760"),
    (NARROW, "below-1100"),
];
const DRAWER: f64 = 759.98;
const NARROW: f64 = 1099.98;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// The members, the search and the gallery open over the chat.
    pub narrow: bool,
    /// So do the spaces and the chats.
    pub drawer: bool,
}

impl Layout {
    fn of(width: f64) -> Self {
        Self {
            narrow: width <= NARROW,
            drawer: width <= DRAWER,
        }
    }
}

/// The spaces and the chats, where they are not beside the chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Navigation {
    #[default]
    Away,
    Open,
    /// It went away because a chat was picked there.
    Picked,
}

struct Inner {
    context: Context,
    window: gtk::Window,
    panes: gtk::Box,
    navigation: gtk::Box,
    drawer: Sheet,
    /// The body of the chat, and what is beside the messages there.
    body: gtk::Box,
    side: gtk::Box,
    over: Sheet,
    width: Cell<i32>,
    is_known: Cell<bool>,
    /// Whether the members showed while there was room for them.
    members: Cell<Option<bool>>,
}

pub struct Shell {
    /// The panes and what opens over them.
    pub root: gtk::Overlay,
    inner: Rc<Inner>,
    _watching: Vec<Subscription>,
}

impl Shell {
    /// Of `navigation` and the chat; `side` is in the chat's `body`.
    pub fn new(
        context: &Context,
        window: &gtk::Window,
        navigation: &gtk::Box,
        chat: &gtk::Box,
        (body, side): (&gtk::Box, &gtk::Box),
    ) -> Self {
        let panes = gtk::Box::builder().vexpand(true).build();
        panes.hook("pane-area");
        panes.append(navigation);
        panes.append(chat);
        let nav = context.navigation.clone();
        let drawer = Sheet::new(context, &panes, Edge::Left, move || {
            nav.update(|nav| *nav = Navigation::Away);
        });
        drawer.say("Navigation");
        let with = context.clone();
        let over = Sheet::new(context, &panes, Edge::Right, move || with.close_side());
        context.behind_side.0.replace(Rc::downgrade(&over.behind));
        let root = gtk::Overlay::builder().child(&panes).build();
        root.add_overlay(&over.root);
        root.add_overlay(&drawer.root);
        let inner = Rc::new(Inner {
            context: context.clone(),
            window: window.clone(),
            panes,
            navigation: navigation.clone(),
            drawer,
            body: body.clone(),
            side: side.clone(),
            over,
            width: Cell::default(),
            is_known: Cell::default(),
            members: Cell::default(),
        });
        let watching = inner.watch();
        Self {
            root,
            inner,
            _watching: watching,
        }
    }

    /// Follows the width of the room the window has.
    pub fn follow(&self, room: &Room) {
        let of = Rc::downgrade(&self.inner);
        room.on_width(move |width| {
            if let Some(inner) = of.upgrade() {
                inner.width.set(width);
                inner.look();
            }
        });
    }
}

impl Inner {
    fn watch(self: &Rc<Self>) -> Vec<Subscription> {
        let of = Rc::downgrade(self);
        let zoom = self.context.app.stores.settings.watch(
            |settings: &Settings| settings.appearance.zoom,
            move |_| {
                if let Some(inner) = of.upgrade().filter(|inner| inner.width.get() > 0) {
                    inner.look();
                }
            },
        );
        let of = Rc::downgrade(self);
        let navigation = self.context.navigation.watch(
            |navigation| *navigation,
            move |navigation| {
                let Some(inner) = of.upgrade() else { return };
                match navigation {
                    Navigation::Open if inner.context.layout.get().drawer => inner.drawer.open(),
                    Navigation::Open | Navigation::Away => inner.drawer.close(),
                    Navigation::Picked if inner.drawer.is_open() => {
                        inner.drawer.close_for(|| inner.context.go_on_in_chat());
                    }
                    Navigation::Picked => {}
                }
            },
        );
        let with = self.context.clone();
        let picked = self.context.app.stores.ui.watch(
            |ui: &Ui| ui.selected().cloned(),
            move |chat| {
                if chat.is_some() {
                    // It may still be on its way to the screen.
                    let with = with.clone();
                    glib::idle_add_local_full(glib::Priority::HIGH, move || {
                        with.picked();
                        glib::ControlFlow::Break
                    });
                }
            },
        );
        let mut child = self.side.first_child();
        while let Some(panel) = child {
            let of = Rc::downgrade(self);
            panel.connect_visible_notify(move |_| {
                if let Some(inner) = of.upgrade() {
                    inner.show_side();
                }
            });
            child = panel.next_sibling();
        }
        vec![zoom, navigation, picked]
    }

    /// The window has another width, or shows everything at another size.
    fn look(&self) {
        let width = f64::from(self.width.get()) / self.context.scale();
        for (limit, name) in LIMITS {
            self.window.mark(name, width <= limit);
        }
        let now = Layout::of(width);
        let before = *self.context.layout.get();
        let is_first = !self.is_known.replace(true);
        if now == before {
            return;
        }
        popover::close_all(&self.window);
        self.context.layout.update(|layout| *layout = now);
        if now.narrow != before.narrow {
            self.move_side(now.narrow);
        }
        if now.drawer != before.drawer {
            self.move_navigation(now.drawer, is_first);
        }
    }

    fn move_navigation(&self, away: bool, is_first: bool) {
        let focus = focus_in(&self.window, &self.navigation);
        if !away {
            self.drawer.close_for(|| {});
            self.drawer.release();
            self.panes.prepend(&self.navigation);
            self.context.navigation.update(|n| *n = Navigation::Away);
            if let Some(focus) = focus {
                focus.grab_focus();
            }
            return;
        }
        self.panes.remove(&self.navigation);
        self.drawer.hold(&self.navigation);
        let has_chat = self.context.app.stores.ui.get().selected().is_some();
        if is_first && !has_chat {
            self.context.navigation.update(|n| *n = Navigation::Open);
        } else if focus.is_some() {
            if has_chat {
                self.context.go_on_writing();
            } else {
                self.panes.child_focus(gtk::DirectionType::TabForward);
            }
        }
    }

    fn move_side(&self, away: bool) {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let ui = &self.context.app.stores.ui;
        if away {
            self.body.remove(&self.side);
            self.over.hold(&self.side);
            // Over the chat they are open only when the user asks for them.
            self.members.set(Some(ui.get().member_list_open()));
            ui.update(|ui| ui.set_member_list_open(false));
            self.show_side();
        } else {
            self.over.close_for(|| {});
            self.over.release();
            self.body.append(&self.side);
            if let Some(open) = self.members.take() {
                ui.update(|ui| ui.set_member_list_open(open));
            }
        }
        if let Some(focus) = focus.filter(WidgetExt::is_mapped) {
            if !focus.is_ancestor(&self.side) {
                // The user goes on in the chat: the panel is over it, and not in the way.
                self.over.behind.let_in();
            }
            focus.grab_focus();
        }
    }

    /// Something beside the chat came or went.
    fn show_side(&self) {
        if !self.context.layout.get().narrow {
            return;
        }
        let first = self.side.first_child();
        let mut panels = std::iter::successors(first, WidgetExt::next_sibling);
        // Whatever they are in.
        if !panels.any(|panel| panel.get_visible()) {
            self.over.close_for(|| {});
            return;
        }
        self.over.say(match *self.context.side.get() {
            Side::Nothing => "Members",
            Side::Search => "Search",
            Side::Gallery => "Media, files and links",
        });
        self.over.open();
    }
}

/// Shows `widget` only where the window is not below one of the [`LIMITS`], now and later.
pub fn hide(below: &'static str, widget: &impl IsA<gtk::Widget>) {
    let class = attribute_class(&format!("data-{below}"), None);
    follow_class(widget, class, |widget, is_below| {
        widget.set_visible(!is_below);
    });
}

/// Tells whether the window has `class`, once `widget` is in it and whenever that changes.
pub fn follow_class(
    widget: &impl IsA<gtk::Widget>,
    class: String,
    act: impl Fn(&gtk::Widget, bool) + 'static,
) {
    let act = Rc::new(act);
    // Not held: the window holds the widget, and would hold itself through this.
    let following: Cell<Option<(glib::WeakRef<gtk::Root>, glib::SignalHandlerId)>> =
        Cell::default();
    widget.as_ref().connect_root_notify(move |widget| {
        if let Some((root, following)) = following.take()
            && let Some(root) = root.upgrade()
        {
            root.disconnect(following);
        }
        let Some(root) = widget.root() else { return };
        let known = Cell::new(root.has_css_class(&class));
        act(widget, known.get());
        let (of, class, act) = (widget.downgrade(), class.clone(), Rc::clone(&act));
        let follows = root.connect_css_classes_notify(move |root| {
            let has = root.has_css_class(&class);
            if let Some(widget) = of.upgrade()
                && known.replace(has) != has
            {
                act(&widget, has);
            }
        });
        following.set(Some((root.downgrade(), follows)));
    });
}

/// What in `part` has the focus of the window.
fn focus_in(window: &gtk::Window, part: &gtk::Box) -> Option<gtk::Widget> {
    let focus = gtk::prelude::GtkWindowExt::focus(window);
    focus.filter(|_| holds_focus(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panels_leave_the_chat_one_after_the_other() {
        let (wide, narrow, drawer) = (
            Layout::default(),
            Layout {
                narrow: true,
                drawer: false,
            },
            Layout {
                narrow: true,
                drawer: true,
            },
        );
        for (width, layout) in [
            (1100.0, wide),
            (1099.0, narrow),
            (760.0, narrow),
            (759.0, drawer),
            (360.0, drawer),
        ] {
            assert_eq!(Layout::of(width), layout, "{width}");
        }
    }
}
