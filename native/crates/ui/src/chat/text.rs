//! The text of a message. Code of several lines is a block of its own in it.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_view::body::{Body, Code, Piece};

use super::Here;
use crate::icon::{Icon, Shape};
use crate::parts::name;
use crate::popover::{At, GAP};
use crate::prose::{Pressed, Prose};
use crate::style::Mark;

/// What follows the text, on its last line.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct After {
    /// When it was edited, for a tooltip.
    pub edited: Option<String>,
    pub pending: bool,
}

impl After {
    fn widgets(&self) -> Vec<gtk::Widget> {
        let mut widgets = Vec::new();
        if let Some(when) = &self.edited {
            widgets.push(edited_tag(when).upcast());
        }
        if self.pending {
            widgets.push(pending_mark().upcast());
        }
        widgets
    }
}

pub fn edited_tag(when: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["edited"])
        .label("(edited)")
        .tooltip_text(when)
        .build()
}

/// It has not left yet.
pub fn pending_mark() -> Icon {
    let mark = Icon::new(Shape::Clock, 12);
    mark.add_css_class("pending-mark");
    name(&mark, "Sending");
    mark
}

pub struct Text {
    pub root: gtk::Box,
    inner: Rc<Inner>,
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Text").finish_non_exhaustive()
    }
}

struct Inner {
    here: Here,
    root: gtk::Box,
    shown: RefCell<Option<(Body, After)>>,
    /// The spoilers the user uncovered.
    open: RefCell<BTreeSet<usize>>,
    parts: RefCell<Vec<Prose>>,
}

impl Text {
    pub fn new(here: &Here) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["body"])
            .build();
        root.hook("message-body");
        let inner = Rc::new(Inner {
            here: here.clone(),
            root: root.clone(),
            shown: RefCell::default(),
            open: RefCell::default(),
            parts: RefCell::default(),
        });
        Self { root, inner }
    }

    pub fn show(&self, body: &Body, after: After) {
        let inner = &self.inner;
        let now = (body.clone(), after);
        if inner.shown.borrow().as_ref() == Some(&now) {
            return;
        }
        // What was uncovered in other words is not what is hidden in these.
        if inner
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|(b, _)| b != body)
        {
            inner.open.take();
        }
        inner.shown.replace(Some(now));
        inner.draw();
    }

    pub fn selected(&self) -> Option<String> {
        self.inner.parts.borrow().iter().find_map(Prose::selected)
    }

    pub fn deselect(&self) {
        self.inner
            .parts
            .borrow()
            .iter()
            .for_each(Prose::select_nothing);
    }
}

impl Inner {
    fn draw(self: &Rc<Self>) {
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        let shown = self.shown.borrow();
        let Some((body, after)) = &*shown else { return };
        self.root.mark("jumbo", body.jumbo);
        let mut after = after.widgets();
        let mut parts = Vec::new();
        let paragraphs = paragraphs(&body.pieces, !after.is_empty());
        let last = paragraphs.len().saturating_sub(1);
        for (at, (is_block, pieces)) in paragraphs.into_iter().enumerate() {
            let prose = Prose::new(!is_block, pressed(self));
            let after = if at == last && !is_block {
                std::mem::take(&mut after)
            } else {
                Vec::new()
            };
            prose.show(&pieces, &self.open.borrow(), after);
            if is_block {
                let block = gtk::ScrolledWindow::builder()
                    .child(&prose)
                    .css_classes(["code-block"])
                    .vscrollbar_policy(gtk::PolicyType::Never)
                    .propagate_natural_width(true)
                    .propagate_natural_height(true)
                    .halign(gtk::Align::Start)
                    .build();
                self.root.append(&block);
            } else {
                self.root.append(&prose);
            }
            parts.push(prose);
        }
        // They follow a block on a line of their own.
        for widget in after {
            widget.set_halign(gtk::Align::Start);
            self.root.append(&widget);
        }
        self.parts.replace(parts);
    }

    fn press(self: &Rc<Self>, pressed: Pressed, from: &gtk::Button) {
        match pressed {
            Pressed::Link(href) => (self.here.context.open_link)(&href),
            Pressed::Spoiler(which) => {
                self.open.borrow_mut().insert(which);
                self.draw();
            }
            Pressed::Mention(who) => {
                super::message::show_author(&self.here, &who, from, At::Above(GAP));
            }
        }
    }
}

fn pressed(inner: &Rc<Inner>) -> impl Fn(Pressed, &gtk::Button) + use<> {
    let inner: Weak<Inner> = Rc::downgrade(inner);
    move |pressed, from| {
        if let Some(inner) = inner.upgrade() {
            inner.press(pressed, from);
        }
    }
}

/// The text cut where a block of code begins and ends, and whether each part is one.
fn paragraphs(pieces: &[Piece], goes_on: bool) -> Vec<(bool, Vec<Piece>)> {
    let mut paragraphs: Vec<(bool, Vec<Piece>)> = Vec::new();
    for piece in pieces {
        let is_block = piece.look.code == Code::Block;
        match paragraphs.last_mut() {
            Some((block, pieces)) if *block == is_block => pieces.push(piece.clone()),
            _ => paragraphs.push((is_block, vec![piece.clone()])),
        }
    }
    let count = paragraphs.len();
    for (at, (is_block, pieces)) in paragraphs.iter_mut().enumerate() {
        // The line break at the end of a paragraph ends its last line: it begins no new one.
        let ends = at + 1 < count || !goes_on;
        if let Some(last) = pieces.last_mut()
            && !*is_block
            && ends
            && last.text.ends_with('\n')
        {
            last.text.pop();
        }
    }
    paragraphs
}

#[cfg(test)]
mod tests {
    use snowdrop_view::body::{Kind, Look};

    use super::*;

    fn piece(text: &str, code: Code) -> Piece {
        let look = Look {
            code,
            ..Look::default()
        };
        Piece {
            text: text.to_owned(),
            look,
            kind: Kind::Text,
        }
    }

    fn cut(pieces: &[Piece], goes_on: bool) -> Vec<String> {
        let text = |(is_block, pieces): (bool, Vec<Piece>)| {
            let text: String = pieces.iter().map(|p| p.text.as_str()).collect();
            format!("{}{text}", if is_block { "code: " } else { "" })
        };
        paragraphs(pieces, goes_on).into_iter().map(text).collect()
    }

    #[test]
    fn a_line_break_before_a_block_is_the_end_of_its_line() {
        let pieces = [
            piece("like this:\n", Code::No),
            piece("a\nb", Code::Block),
            piece("\nok", Code::No),
        ];
        assert_eq!(cut(&pieces, false), ["like this:", "code: a\nb", "\nok"]);
    }

    #[test]
    fn a_text_that_ends_with_a_line_break_has_no_empty_line() {
        let pieces = [piece("bye\n", Code::No)];
        assert_eq!(cut(&pieces, false), ["bye"]);
        // With a mark after it there is a line for that.
        assert_eq!(cut(&pieces, true), ["bye\n"]);
    }
}
