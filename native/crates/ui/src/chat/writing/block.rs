//! Vim's block, drawn over the character the cursor is on: GTK's own caret is a line, and what is
//! selected can't be seen where there is no character.

use std::cell::Cell;

use gtk::gdk;
use gtk::prelude::*;
use snowdrop_vim::Mode;

use crate::style::Mark;

/// A narrow character gets a block of at least this part of a digit's width.
const NARROW: f64 = 0.6;

pub struct Block {
    pub root: gtk::Label,
    view: gtk::TextView,
    /// The character it is on, counted in the text.
    at: Cell<i32>,
    /// It blinks anew each time it moves, so that it is seen while it does.
    again: Cell<bool>,
}

impl Block {
    pub fn new(view: &gtk::TextView) -> Self {
        let root = gtk::Label::builder()
            .css_classes(["vim-block"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .can_target(false)
            .visible(false)
            .build();
        Self {
            root,
            view: view.clone(),
            at: Cell::new(-1),
            again: Cell::default(),
        }
    }

    /// `at` is where the cursor is in the text, in characters. `None`: GTK's caret does.
    pub fn draw(&self, block: Option<(Mode, i32)>) {
        let is_shown = block.is_some();
        self.view.set_cursor_visible(!is_shown);
        let mode = block.map(|(mode, _)| mode);
        self.view.mark("vim-normal", mode == Some(Mode::Normal));
        self.root.set_visible(is_shown);
        let Some((_, at)) = block else { return };
        let has_focus = self.view.has_focus();
        self.root.mark("focused", has_focus);
        let (start, end) = self.cell(at);
        let character = self.view.buffer().text(&start, &end, false);
        let shown = if has_focus { character.trim() } else { "" };
        if self.at.replace(at) != at || self.root.text() != shown {
            self.again.set(!self.again.get());
            self.root.mark("again", self.again.get());
        }
        self.root.set_text(shown);
        self.root.queue_resize();
    }

    /// The character there: nothing where a line ends.
    fn cell(&self, at: i32) -> (gtk::TextIter, gtk::TextIter) {
        let start = self.view.buffer().iter_at_offset(at);
        let mut end = start;
        if !start.ends_line() {
            end.forward_cursor_position();
        }
        (start, end)
    }

    /// Where it is over `above`, which has the field in it.
    pub fn place(&self, above: &impl IsA<gtk::Widget>) -> Option<gdk::Rectangle> {
        let (start, end) = self.cell(self.at.get().max(0));
        let first = self.view.iter_location(&start);
        let next = self.view.iter_location(&end);
        let digit = f64::from(self.view.create_pango_layout(Some("0")).pixel_size().0);
        let own = if start == end {
            0
        } else if next.y() == first.y() && next.x() > first.x() {
            next.x() - first.x()
        } else {
            first.width()
        };
        #[allow(clippy::cast_possible_truncation, reason = "a character's width")]
        let width = match own {
            0..2 => digit.ceil() as i32,
            _ => own.max((digit * NARROW).ceil() as i32),
        };
        let inset = if own < 2 { 0 } else { (width - own) / 2 };
        let window = gtk::TextWindowType::Widget;
        let (x, y) = self
            .view
            .buffer_to_window_coords(window, first.x(), first.y());
        #[allow(clippy::cast_precision_loss, reason = "a place on a screen")]
        let point = gtk::graphene::Point::new((x - inset) as f32, y as f32);
        let point = self.view.compute_point(above, &point)?;
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        let (x, y) = (point.x().round() as i32, point.y().round() as i32);
        Some(gdk::Rectangle::new(x, y, width, first.height()))
    }
}
