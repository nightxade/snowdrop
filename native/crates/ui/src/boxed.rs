//! The boxed layout, which looks like a program in a terminal: each part has a border with its
//! title in it. Most of that is in `boxed.css`; here is what no style can do.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use snowdrop_core::Subscription;
use snowdrop_core::commands::core_ids;
use snowdrop_view::StatusLine;

use crate::arrange::{Place, Plan, arranged};
use crate::context::Context;
use crate::layout::follow_class;
use crate::parts::name;
use crate::style::Mark;
use crate::vim;

/// What the window has in this layout.
const BOXED: &str = "data-shell-tui";

/// Tells whether the window has this layout, once `widget` is in it and whenever that changes.
pub fn follow(widget: &impl IsA<gtk::Widget>, act: impl Fn(&gtk::Widget, bool) + 'static) {
    follow_class(widget, BOXED.to_owned(), act);
}

/// Shows `widget` in this layout only.
pub fn only(widget: &impl IsA<gtk::Widget>) {
    widget.as_ref().set_visible(false);
    follow(widget, WidgetExt::set_visible);
}

/// Text that is there in this layout only, and says nothing that is not said otherwise.
pub fn sign(class: &str, says: &str) -> gtk::Label {
    let sign = gtk::Label::builder()
        .css_classes([class])
        .label(says)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    only(&sign);
    sign
}

/// Shows it in the other one only.
pub fn never(widget: &impl IsA<gtk::Widget>) {
    follow(widget, |widget, is_boxed| widget.set_visible(!is_boxed));
}

/// Something that comes and goes, but is never there in this layout.
pub struct Unboxed {
    widget: gtk::Widget,
    is_wanted: Rc<Cell<bool>>,
    is_boxed: Rc<Cell<bool>>,
}

impl Unboxed {
    pub fn new(widget: &impl IsA<gtk::Widget>) -> Self {
        let widget = widget.as_ref().clone();
        let is_wanted = Rc::new(Cell::new(widget.get_visible()));
        let is_boxed = Rc::new(Cell::new(false));
        let (wanted, boxed) = (Rc::clone(&is_wanted), Rc::clone(&is_boxed));
        follow(&widget, move |widget, is_boxed| {
            boxed.set(is_boxed);
            widget.set_visible(wanted.get() && !is_boxed);
        });
        Self {
            widget,
            is_wanted,
            is_boxed,
        }
    }

    pub fn set_visible(&self, is_wanted: bool) {
        self.is_wanted.set(is_wanted);
        self.widget.set_visible(is_wanted && !self.is_boxed.get());
    }
}

/// Lies above the line it is on, and takes no room there.
struct Above {
    /// No wider than there is room for.
    is_cut: bool,
}

impl Plan for Above {
    fn widths(&self, _: &[gtk::Widget]) -> (i32, i32) {
        (0, 0)
    }

    fn places(&self, children: &[gtk::Widget], room: i32, _: Option<i32>) -> Vec<Place> {
        let place = |child: &gtk::Widget| {
            let (_, natural, ..) = child.measure(gtk::Orientation::Horizontal, -1);
            let width = if self.is_cut {
                natural.min(room)
            } else {
                natural
            };
            let (_, height, ..) = child.measure(gtk::Orientation::Vertical, width);
            Place {
                x: 0,
                y: -height,
                width,
                height,
            }
        };
        children.iter().map(place).collect()
    }
}

fn above(label: &gtk::Label, is_cut: bool) -> gtk::Box {
    let place = arranged("pane-title-place", Above { is_cut });
    place.set_can_target(false);
    place.append(label);
    only(&place);
    place
}

/// The title in the border of a part, to be the first thing in that. The part is named so already.
pub fn title(says: &str) -> gtk::Box {
    let label = gtk::Label::builder()
        .css_classes(["pane-title"])
        .label(says)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    above(&label, false)
}

/// One that changes, and may be long.
pub fn changing_title() -> (gtk::Box, gtk::Label) {
    let label = cut("pane-title");
    (above(&label, true), label)
}

/// The line at the bottom of the window.
pub struct Status {
    pub root: gtk::Box,
    _line: StatusLine,
    _watching: Subscription,
    _vim: vim::Following,
}

/// As wide as what it says where there is room for that.
fn cut(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

fn separator() -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["status-separator"])
        .label("│")
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

impl Status {
    pub fn new(context: &Context) -> Self {
        let root = gtk::Box::builder()
            .accessible_role(gtk::AccessibleRole::Region)
            .build();
        root.hook("status-line");
        name(&root, "Status");
        let mode = gtk::Label::builder()
            .css_classes(["vim-pill"])
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        mode.hook("vim-mode");
        let after_mode = separator();
        after_mode.set_visible(false);
        let [chat, unread, link] = std::array::from_fn(|_| cut("status-item"));
        let parts: [&gtk::Label; 7] = [
            &mode,
            &after_mode,
            &chat,
            &separator(),
            &unread,
            &separator(),
            &link,
        ];
        for part in parts {
            root.append(part);
        }
        let rest = gtk::Box::builder().hexpand(true).build();
        root.append(&rest);
        let help = gtk::Button::builder()
            .css_classes(["status-help"])
            .label("? for keys")
            .build();
        let with = context.clone();
        help.connect_clicked(move |_| with.execute(core_ids::SHORTCUT_HELP));
        root.append(&help);
        only(&root);

        let status = StatusLine::new(&context.app);
        let watching = status.says.watch(Clone::clone, move |says| {
            chat.set_text(&says.chat);
            unread.set_text(&says.unread);
            link.set_text(says.link);
        });
        Self {
            root,
            _line: status,
            _watching: watching,
            _vim: show_mode(context, &mode, &after_mode),
        }
    }
}

/// The mode of the open chat's composer, also while that is not in view.
fn show_mode(context: &Context, pill: &gtk::Label, after: &gtk::Label) -> vim::Following {
    let (context, pill, after) = (context.clone(), pill.downgrade(), after.downgrade());
    let with = context.clone();
    let draw = Rc::new(move || {
        let Some((pill, after)) = pill.upgrade().zip(after.upgrade()) else {
            return;
        };
        let ui = context.app.stores.ui.get();
        let shown = ui.selected().and_then(|chat| {
            let vim = vim::mode(&context)?;
            vim.shown(chat.as_str())
        });
        pill.set_visible(shown.is_some());
        after.set_visible(shown.is_some());
        if let Some(shown) = shown {
            pill.set_text(shown.mode.label());
            vim::mark(&pill, shown.mode);
        }
    });
    let ui = with.app.stores.ui.clone();
    vim::follow(&with, move |vim| {
        draw();
        let (on_change, on_chat) = (Rc::clone(&draw), Rc::clone(&draw));
        let Some(vim) = vim else { return Vec::new() };
        vec![
            vim.changed().subscribe(move |()| on_change()),
            ui.watch(|ui| ui.selected().cloned(), move |_| on_chat()),
        ]
    })
}
