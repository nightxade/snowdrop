//! A field to write code in, with the numbers of its lines. Tab indents.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

use crate::parts::name;

const INDENT: &str = "  ";

pub struct CodeEditor {
    pub root: gtk::Box,
    view: gtk::TextView,
    /// The app changes the text, not the user.
    is_quiet: Rc<Cell<bool>>,
}

glib::wrapper! {
    /// The numbers beside the lines that are in sight.
    pub struct Lines(ObjectSubclass<imp::Lines>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Lines {
    fn beside(view: &gtk::TextView) -> Self {
        let lines: Self = glib::Object::builder()
            .property("css-classes", ["code-lines"].as_slice())
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .property("overflow", gtk::Overflow::Hidden)
            .build();
        lines.set_view(view);
        lines
    }
}

impl CodeEditor {
    pub fn new(label: &str, example: &str) -> Self {
        let view = gtk::TextView::builder()
            .css_classes(["code-text"])
            .monospace(true)
            .wrap_mode(gtk::WrapMode::None)
            .input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::NO_EMOJI)
            .build();
        name(&view, label);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&view)
            .hexpand(true)
            .vexpand(true)
            .build();
        let shown = gtk::Label::builder()
            .css_classes(["code-example"])
            .label(example)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .can_target(false)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let over = gtk::Overlay::builder().child(&scroller).build();
        over.add_overlay(&shown);
        view.buffer()
            .connect_changed(move |text| shown.set_visible(text.char_count() == 0));
        let root = gtk::Box::builder()
            .css_classes(["code-editor"])
            .overflow(gtk::Overflow::Hidden)
            .build();
        root.append(&Lines::beside(&view));
        root.append(&over);
        listen(&view);
        Self {
            root,
            view,
            is_quiet: Rc::default(),
        }
    }

    pub fn text(&self) -> String {
        text_of(&self.view.buffer())
    }

    /// Changes only what differs, so that the user can undo it, and the caret stays where it can.
    pub fn put(&self, text: &str) {
        let buffer = self.view.buffer();
        let now = text_of(&buffer);
        let Some((from, to, instead)) = difference(&now, text) else {
            return;
        };
        self.is_quiet.set(true);
        buffer.begin_user_action();
        let mut start = buffer.iter_at_offset(from);
        let mut end = buffer.iter_at_offset(to);
        buffer.delete(&mut start, &mut end);
        buffer.insert(&mut start, instead);
        buffer.end_user_action();
        self.is_quiet.set(false);
    }

    /// `changed` hears what the user makes of it.
    pub fn on_change(&self, changed: impl Fn(&str) + 'static) {
        let is_quiet = Rc::clone(&self.is_quiet);
        self.view.buffer().connect_changed(move |buffer| {
            if !is_quiet.get() {
                changed(&text_of(buffer));
            }
        });
    }

    pub fn field(&self) -> &gtk::Widget {
        self.view.upcast_ref()
    }
}

fn text_of(buffer: &gtk::TextBuffer) -> String {
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, true).into()
}

/// What has to go from `now`, as offsets in characters, and what comes there, to make it `then`.
fn difference<'a>(now: &str, then: &'a str) -> Option<(i32, i32, &'a str)> {
    if now == then {
        return None;
    }
    let same = |(a, b): &(char, char)| a == b;
    let before: Vec<char> = now
        .chars()
        .zip(then.chars())
        .take_while(same)
        .unzip::<_, _, Vec<_>, Vec<_>>()
        .0;
    let start: usize = before.iter().map(|c| c.len_utf8()).sum();
    let (now_rest, then_rest) = (&now[start..], &then[start..]);
    let after = now_rest.chars().rev().zip(then_rest.chars().rev());
    let end: usize = after.take_while(same).map(|(c, _)| c.len_utf8()).sum();
    let gone = now_rest[..now_rest.len() - end].chars().count();
    let from = i32::try_from(before.len()).unwrap_or(i32::MAX);
    let to = i32::try_from(before.len() + gone).unwrap_or(i32::MAX);
    Some((from, to, &then_rest[..then_rest.len() - end]))
}

/// Tab indents, and Shift+Tab takes that back. After Escape they go on to what is next, so that
/// the keyboard can always leave.
fn listen(view: &gtk::TextView) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|keys, key, _, held| {
        let Some(view) = keys.widget().and_downcast::<gtk::TextView>() else {
            return glib::Propagation::Proceed;
        };
        let others = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK
            | gdk::ModifierType::META_MASK;
        match key {
            gdk::Key::Escape if view.accepts_tab() => {
                view.set_accepts_tab(false);
                return glib::Propagation::Stop;
            }
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab
                if view.accepts_tab() && !held.intersects(others) =>
            {
                if held.contains(gdk::ModifierType::SHIFT_MASK) {
                    outdent(&view.buffer());
                } else {
                    indent(&view.buffer());
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::Escape
            | gdk::Key::Tab
            | gdk::Key::ISO_Left_Tab
            | gdk::Key::Shift_L
            | gdk::Key::Shift_R => {}
            _ => view.set_accepts_tab(true),
        }
        glib::Propagation::Proceed
    });
    view.add_controller(keys);
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave(|focus| {
        if let Some(view) = focus.widget().and_downcast::<gtk::TextView>() {
            view.set_accepts_tab(true);
        }
    });
    view.add_controller(focus);
}

fn indent(buffer: &gtk::TextBuffer) {
    buffer.begin_user_action();
    buffer.delete_selection(true, true);
    buffer.insert_at_cursor(INDENT);
    buffer.end_user_action();
}

fn outdent(buffer: &gtk::TextBuffer) {
    let (first, _) = buffer.selection_bounds().unwrap_or_else(|| {
        let caret = buffer.iter_at_mark(&buffer.get_insert());
        (caret, caret)
    });
    let mut start = first;
    start.set_line_offset(0);
    let mut end = start;
    end.forward_chars(2);
    if buffer.text(&start, &end, true) == INDENT {
        buffer.begin_user_action();
        buffer.delete(&mut start, &mut end);
        buffer.end_user_action();
    }
}

mod imp {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene};

    #[derive(Debug, Default)]
    pub struct Lines {
        view: glib::WeakRef<gtk::TextView>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Lines {
        const NAME: &'static str = "SnowdropLines";
        type Type = super::Lines;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Lines {}

    impl super::Lines {
        pub(super) fn set_view(&self, view: &gtk::TextView) {
            self.imp().view.set(Some(view));
            let lines = self.downgrade();
            view.buffer().connect_changed(move |_| {
                let Some(line) = lines.upgrade() else { return };
                line.queue_resize();
                // The view measures new lines when it is idle, before this.
                let lines = lines.clone();
                glib::idle_add_local_full(glib::Priority::LOW, move || {
                    if let Some(lines) = lines.upgrade() {
                        lines.queue_draw();
                    }
                    glib::ControlFlow::Break
                });
            });
            let lines = self.downgrade();
            view.connect_vadjustment_notify(move |view| {
                let Some(at) = view.vadjustment() else { return };
                for signal in ["value-changed", "changed"] {
                    let lines = lines.clone();
                    at.connect_local(signal, false, move |_| {
                        if let Some(lines) = lines.upgrade() {
                            lines.queue_draw();
                        }
                        None
                    });
                }
            });
        }
    }

    impl WidgetImpl for Lines {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Vertical {
                return (0, 0, -1, -1);
            }
            let count = self
                .view
                .upgrade()
                .map_or(1, |view| view.buffer().line_count());
            // All digits are as wide as each other.
            let widest = "0".repeat(count.to_string().len());
            let (width, _) = self.obj().create_pango_layout(Some(&widest)).pixel_size();
            (width, width, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(view) = self.view.upgrade() else {
                return;
            };
            let lines = self.obj();
            let (seen, colour) = (view.visible_rect(), lines.color());
            let (mut at, _) = view.line_at_y(seen.y());
            loop {
                let (top, _) = view.line_yrange(&at);
                if top > seen.y() + seen.height() {
                    return;
                }
                let (_, y) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, top);
                let line = at.line();
                let number = lines.create_pango_layout(Some(&(line + 1).to_string()));
                let x = lines.width() - number.pixel_size().0;
                #[allow(clippy::cast_precision_loss, reason = "a place on a screen")]
                let (x, y) = (x as f32, y as f32);
                // The text begins below the padding of the view.
                let there = view.compute_point(&*lines, &graphene::Point::new(0.0, y));
                let place = graphene::Point::new(x, there.map_or(y, |there| there.y()));
                snapshot.save();
                snapshot.translate(&place);
                snapshot.append_layout(&number, &colour);
                snapshot.restore();
                // It says no at an empty last line, which still has its number.
                at.forward_line();
                if at.line() == line {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn only_what_differs_is_changed() {
        assert_eq!(difference("a {}", "a {}"), None);
        assert_eq!(difference("", "é"), Some((0, 0, "é")));
        assert_eq!(difference("é b c", "é c"), Some((2, 4, "")));
        assert_eq!(difference("aa", "aaa"), Some((2, 2, "a")));
        assert_eq!(difference("aaa", "aa"), Some((2, 3, "")));
        assert_eq!(difference("one two", "one 2 two"), Some((4, 4, "2 ")));
    }
}
