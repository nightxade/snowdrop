//! The text of a message, with the pictures of custom emoji. Code of several lines is a block of its
//! own in it.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::ops::Range;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use snowdrop_core::backend::Media;
use snowdrop_pictures::Room;
use snowdrop_view::body::{Code, Piece};
use snowdrop_view::{Attached, EmojiPictures, Written};

use super::Here;
use super::files::Settled;
use crate::emoji::open_card;
use crate::icon::{Icon, Shape};
use crate::parts::{name, scrolling};
use crate::picture::{Picture, SPARE};
use crate::popover::{At, GAP};
use crate::prose::{Pressed, Prose, Shown, emoji_place};
use crate::style::Mark;

/// A custom emoji at its largest, in px of the design: alone in a message.
const EMOJI: u32 = 48;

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

/// Which of the parts of a text, and which byte of that.
pub type Spot = (usize, usize);

/// The part of a text between two spots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub from: Spot,
    pub to: Spot,
}

impl Stretch {
    pub const ALL: Self = Self {
        from: (0, 0),
        to: (usize::MAX, usize::MAX),
    };

    /// What of the part of this number is in it. The text can be another one since.
    fn of(&self, part: usize, shown: &Shown) -> Range<usize> {
        let at = |(in_part, at): Spot| {
            let text = &shown.text;
            match in_part.cmp(&part) {
                Ordering::Less => 0,
                Ordering::Greater => text.len(),
                Ordering::Equal => {
                    let mut at = at.min(text.len());
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    at
                }
            }
        };
        let from = at(self.from);
        from..at(self.to).max(from)
    }

    /// A copy of it.
    pub fn copied(&self, parts: &[Rc<Shown>]) -> String {
        let parts = parts.iter().enumerate();
        let parts = parts.filter(|(which, _)| (self.from.0..=self.to.0).contains(which));
        let copied = parts.map(|(which, shown)| shown.copied(self.of(which, shown)));
        copied.collect::<Vec<_>>().join("\n")
    }
}

/// The text as it is drawn, with everything still hidden: for a message that has no row.
pub fn unseen(written: &Written) -> Vec<Rc<Shown>> {
    let paragraphs = paragraphs(&written.plain.pieces, false).into_iter();
    let shown = |(_, pieces): (bool, Vec<Piece>)| Shown::new(&pieces, &BTreeSet::new(), 0);
    paragraphs.map(shown).map(Rc::new).collect()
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
    settled: Settled,
    shown: RefCell<Option<(Written, After)>>,
    /// Of the emoji in it, if there are any.
    pictures: RefCell<Option<EmojiPictures>>,
    /// The first of each emoji. The others show what it does.
    emoji: RefCell<HashMap<String, (Media, Picture)>>,
    /// Those that have their place already.
    placed: RefCell<HashSet<String>>,
    /// The spoilers the user uncovered.
    open: RefCell<BTreeSet<usize>>,
    parts: RefCell<Vec<Prose>>,
    /// What of it is in a selection that goes over more than one text.
    chosen: Cell<Option<Stretch>>,
}

impl Text {
    pub fn new(here: &Here, settled: Settled) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["body"])
            .build();
        root.hook("message-body");
        let inner = Rc::new(Inner {
            here: here.clone(),
            root: root.clone(),
            settled,
            shown: RefCell::default(),
            pictures: RefCell::default(),
            emoji: RefCell::default(),
            placed: RefCell::default(),
            open: RefCell::default(),
            parts: RefCell::default(),
            chosen: Cell::default(),
        });
        Self { root, inner }
    }

    pub fn show(&self, written: &Written, after: After) {
        let inner = &self.inner;
        let now = (written.clone(), after);
        let before = inner.shown.take();
        if before.as_ref() == Some(&now) {
            inner.shown.replace(before);
            return;
        }
        let before = before.map(|(before, _)| before);
        // What was uncovered in other words is not what is hidden in these.
        if before.as_ref().is_some_and(|b| b.plain != written.plain) {
            inner.open.take();
        }
        if before.is_none_or(|b| b.emoji != written.emoji) {
            inner.fetch(written);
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

    /// Its parts, from the top down.
    pub fn parts(&self) -> Vec<Prose> {
        self.inner.parts.borrow().clone()
    }

    pub fn choose(&self, chosen: Option<Stretch>) {
        self.inner.chosen.set(chosen);
        self.inner.show_chosen();
    }
}

impl Inner {
    fn fetch(self: &Rc<Self>, written: &Written) {
        let pictures = written.emoji.as_ref().map(|emoji| {
            let this = Rc::downgrade(self);
            self.here.context.files.emoji(emoji, move || {
                if let Some(this) = this.upgrade() {
                    this.draw_again();
                }
            })
        });
        self.pictures.replace(pictures);
    }

    /// It changed by itself.
    fn draw_again(self: &Rc<Self>) {
        self.settled.around(&self.root, || self.draw());
    }

    fn draw(self: &Rc<Self>) {
        while let Some(child) = self.root.first_child() {
            self.root.remove(&child);
        }
        let shown = self.shown.borrow();
        let Some((written, after)) = &*shown else {
            return;
        };
        let pictures = self.pictures.borrow().as_ref().map(EmojiPictures::body);
        let body = pictures.as_ref().unwrap_or(&written.plain);
        self.placed.take();
        self.root.mark("jumbo", body.jumbo);
        let mut after = after.widgets();
        let mut parts = Vec::new();
        let paragraphs = paragraphs(&body.pieces, !after.is_empty());
        let last = paragraphs.len().saturating_sub(1);
        for (at, (is_block, pieces)) in paragraphs.into_iter().enumerate() {
            let prose = Prose::new(!is_block, pressed(self));
            let this = Rc::downgrade(self);
            prose.draw_emoji_with(move |name| {
                let place = emoji_place();
                match this.upgrade() {
                    Some(this) => this.put_emoji(name, place),
                    None => place.upcast(),
                }
            });
            let after = if at == last && !is_block {
                std::mem::take(&mut after)
            } else {
                Vec::new()
            };
            prose.show(&pieces, &self.open.borrow(), after);
            if let Some(word) = &written.found {
                prose.underline(word);
            }
            if is_block {
                let block = scrolling()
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
        self.show_chosen();
    }

    fn show_chosen(&self) {
        let chosen = self.chosen.get();
        for (which, part) in self.parts.borrow().iter().enumerate() {
            part.choose(chosen.map(|chosen| chosen.of(which, &part.shown())));
        }
    }

    fn put_emoji(self: &Rc<Self>, name: &str, place: gtk::Box) -> gtk::Widget {
        let pictures = self.pictures.borrow();
        let came = pictures.as_ref().and_then(|all| all.delivery(name));
        let Some(media) = pictures.as_ref().and_then(|all| all.picture(name)) else {
            return place.upcast();
        };
        place.set_accessible_role(gtk::AccessibleRole::Img);
        crate::parts::name(&place, &format!(":{name}:"));
        let mut emoji = self.emoji.borrow_mut();
        if emoji.get(name).is_none_or(|(of, _)| *of != media) {
            let picture = self.load(name, media.clone());
            emoji.insert(name.to_owned(), (media, picture));
        }
        let first = &emoji[name].1.root;
        if self.placed.borrow_mut().insert(name.to_owned()) {
            if let Some(before) = first.parent().and_downcast::<gtk::Box>() {
                before.remove(first);
            }
            place.append(first);
        } else {
            // Decoded once, and moving as one.
            let same = Picture::new(gtk::ContentFit::Contain);
            let follows = first.bind_property("paintable", &same.root, "paintable");
            follows.sync_create().build();
            place.append(&same.root);
        }
        // Someone else's can be taken into the collection.
        match came {
            Some(came) => self.opens_card(name, came, &place).upcast(),
            None => place.upcast(),
        }
    }

    fn opens_card(&self, emoji: &str, came: Attached, place: &gtk::Box) -> gtk::Button {
        let button = gtk::Button::builder()
            .css_classes(["custom-emoji-open"])
            .child(place)
            .focusable(false)
            .build();
        name(&button, &format!("Custom emoji :{emoji}:, add to my emoji"));
        let (context, emoji) = (self.here.context.clone(), emoji.to_owned());
        button.connect_clicked(move |button| {
            open_card(&context, button, &came.chat, &emoji, &came.files[0]);
        });
        button
    }

    fn load(self: &Rc<Self>, name: &str, media: Media) -> Picture {
        let picture = Picture::new(gtk::ContentFit::Contain);
        let screen = u32::try_from(self.root.scale_factor()).unwrap_or(1) * SPARE;
        let room = Room::Within(EMOJI * screen, EMOJI * screen);
        let (this, name) = (Rc::downgrade(self), name.to_owned());
        picture.show(media, room, move |size| {
            if size.is_none()
                && let Some(this) = this.upgrade()
                && let Some(pictures) = &*this.pictures.borrow()
            {
                pictures.is_unreadable(&name);
            }
        });
        picture
    }

    fn press(self: &Rc<Self>, pressed: Pressed, from: &gtk::Button) {
        match pressed {
            Pressed::Link(href) => (self.here.context.open_link)(&href),
            Pressed::Spoiler(which) => {
                self.open.borrow_mut().insert(which);
                self.draw_again();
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
