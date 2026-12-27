//! The emoji picker: all there are, by kind, to search with the keyboard or to point at.

mod card;
pub mod own;

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib, pango};
use snowdrop_list::{Align, List, RowKey};
use snowdrop_view::emoji::{Cell as Place, EmojiPicker, Way};

use crate::context::Context;
use crate::parts::name;
use crate::popover::{self, At};
use crate::style::Mark;

pub use card::{Card, open as open_card};
use own::Own;

const COLUMNS: usize = 9;
/// Of all of it at 100%, in px, where the window has the room.
const SIZE: (f64, f64) = (352.0, 380.0);

/// Between the two of the picker, at 100%, in px.
const MODES: f64 = 45.0;

/// Opens the picker at `from`. It closes with the first pick; `closed` is called whenever it does,
/// before `picked`.
pub fn open(
    context: &Context,
    from: &gtk::Widget,
    at: At,
    picked: impl Fn(&str) + 'static,
    closed: impl FnOnce() + 'static,
) -> Option<gtk::Popover> {
    let window = from.root().and_downcast::<gtk::Window>()?;
    let popover = popover::picker(context, from, "Emoji picker", "emoji-picker", SIZE)?;
    let panel = Panel::new(&window, closes_first(&popover, picked));
    popover.set_child(Some(&panel.root));
    let search = panel.search.clone();
    show(&popover, context, from, at, &search, move || {
        closed();
        drop(panel);
    })
}

/// The same for writing, with the user's own emoji on a second page. `picked` gets what goes into
/// the text.
pub fn open_with_own(
    context: &Context,
    from: &gtk::Widget,
    at: At,
    picked: impl Fn(&str) + 'static,
    closed: impl FnOnce() + 'static,
) -> Option<gtk::Popover> {
    let window = from.root().and_downcast::<gtk::Window>()?;
    let size = (SIZE.0, SIZE.1 + MODES);
    let popover = popover::picker(context, from, "Emoji picker", "emoji-picker", size)?;
    let picked = Rc::new(closes_first(&popover, picked));
    let own_picked = Rc::clone(&picked);
    let panel = Panel::new(&window, move |emoji| picked(emoji));
    let pages = gtk::Stack::builder().vexpand(true).build();
    pages.add_child(&panel.root);
    let own: Rc<OnceCell<Own>> = Rc::default();
    let modes = {
        let (context, pages, own) = (context.clone(), pages.clone(), Rc::clone(&own));
        let all = panel.root.clone();
        own::modes(move |is_own| {
            if is_own {
                let own = own.get_or_init(|| {
                    let picked = Rc::clone(&own_picked);
                    let own = Own::new(&context, move |text| picked(text));
                    pages.add_child(&own.root);
                    own
                });
                pages.set_visible_child(&own.root);
            } else {
                pages.set_visible_child(&all);
            }
        })
    };
    let both = gtk::Box::new(gtk::Orientation::Vertical, 0);
    both.append(&modes);
    both.append(&pages);
    popover.set_child(Some(&both));
    let search = panel.search.clone();
    show(&popover, context, from, at, &search, move || {
        closed();
        drop((panel, own));
    })
}

fn closes_first(
    popover: &gtk::Popover,
    picked: impl Fn(&str) + 'static,
) -> impl Fn(&str) + 'static {
    let closing = popover.downgrade();
    move |emoji: &str| {
        if let Some(popover) = closing.upgrade() {
            popover.popdown();
        }
        picked(emoji);
    }
}

fn show(
    popover: &gtk::Popover,
    context: &Context,
    from: &gtk::Widget,
    at: At,
    search: &gtk::Text,
    closed: impl FnOnce() + 'static,
) -> Option<gtk::Popover> {
    popover::open(popover, context, from, at, closed).then(|| {
        search.grab_focus();
        popover.clone()
    })
}

struct Panel {
    root: gtk::Box,
    search: gtk::Text,
    tone: gtk::Button,
    list: List,
    /// The heading of what is at the top. The list itself has it too, but that one scrolls away.
    heading: gtk::Label,
    /// How far the next heading has pushed it up.
    pushed: Cell<i32>,
    over: gtk::Overlay,
    nothing: gtk::Label,
    preview: Preview,
    picker: RefCell<EmojiPicker>,
    /// The one marked as in hand.
    marked: RefCell<Option<gtk::Widget>>,
    picked: Box<dyn Fn(&str)>,
}

/// The strip at the bottom that says which one is in hand.
struct Preview {
    root: gtk::Box,
    emoji: gtk::Label,
    label: gtk::Label,
    hint: gtk::Label,
}

/// What a row of the list is.
#[derive(Clone, Copy)]
enum Row {
    Heading(usize),
    Emoji(usize),
}

impl Row {
    fn key(self) -> RowKey {
        match self {
            Self::Heading(at) => format!("h{at}").into(),
            Self::Emoji(at) => format!("e{at}").into(),
        }
    }

    fn of(key: &str) -> Option<Self> {
        let (kind, at) = key.split_at_checked(1)?;
        let at = at.parse().ok()?;
        Some(match kind {
            "h" => Self::Heading(at),
            _ => Self::Emoji(at),
        })
    }
}

impl Panel {
    fn new(window: &gtk::Window, picked: impl Fn(&str) + 'static) -> Rc<Self> {
        let search = gtk::Text::builder()
            .css_classes(["emoji-search"])
            .placeholder_text("Find an emoji")
            .hexpand(true)
            .build();
        name(&search, "Find an emoji");
        let tone = gtk::Button::builder().css_classes(["emoji-tone"]).build();
        let header = gtk::Box::builder().css_classes(["emoji-header"]).build();
        header.append(&search);
        header.append(&tone);
        let preview = Preview::new();
        let nothing = label("emoji-nothing");
        nothing.set_xalign(0.5);
        nothing.set_wrap(true);
        nothing.set_wrap_mode(pango::WrapMode::WordChar);
        nothing.set_justify(gtk::Justification::Center);
        let heading = label("emoji-heading");
        heading.set_accessible_role(gtk::AccessibleRole::Presentation);
        let drawable = Drawable::new(window);
        let this = Rc::new_cyclic(|this: &Weak<Self>| {
            let rows = this.clone();
            let list = List::new(move |key| {
                let panel = rows.upgrade().expect("the list goes with the panel");
                panel.make_row(key)
            });
            list.set_follows(false);
            list.set_short_on_top(true);
            list.set_focusable(true);
            name(&list, "Emoji");
            let scroller = gtk::ScrolledWindow::builder()
                .child(&list)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .build();
            let over = gtk::Overlay::builder().child(&scroller).build();
            over.set_overflow(gtk::Overflow::Hidden);
            over.add_overlay(&heading);
            over.add_overlay(&nothing);
            Self {
                root: gtk::Box::new(gtk::Orientation::Vertical, 0),
                search,
                tone,
                list,
                heading,
                pushed: Cell::default(),
                over,
                nothing,
                preview,
                picker: RefCell::new(EmojiPicker::new(COLUMNS, |emoji| drawable.is(emoji))),
                marked: RefCell::default(),
                picked: Box::new(picked),
            }
        });
        this.root.append(&header);
        this.root.append(&this.over);
        this.root.append(&this.preview.root);
        this.place_heading();
        this.listen();
        this.fill();
        this.draw_tone();
        this.draw_in_hand();
        this
    }

    // What there is

    /// Shows what was found, from the top.
    fn fill(&self) {
        let mut keys = Vec::new();
        {
            let picker = self.picker.borrow();
            let groups = picker.groups();
            for (at, group) in groups.iter().enumerate() {
                let end = groups.get(at + 1).map(|next| next.first_row);
                let end = end.unwrap_or(picker.rows().len());
                keys.push(Row::Heading(at).key());
                keys.extend((group.first_row..end).map(|row| Row::Emoji(row).key()));
            }
            let nothing = picker.nothing();
            self.nothing.set_visible(nothing.is_some());
            self.nothing.set_text(&nothing.unwrap_or_default());
            self.heading.set_visible(!groups.is_empty());
        }
        self.list.set_rows(keys);
        self.remake();
        self.list.go_to(&Row::Heading(0).key(), Align::Start(0.0));
    }

    /// The same rows can hold other emoji now.
    fn remake(&self) {
        self.marked.take();
        let picker = self.picker.borrow();
        let headings = (0..picker.groups().len()).map(Row::Heading);
        let rows = (0..picker.rows().len()).map(Row::Emoji);
        for row in headings.chain(rows) {
            self.list.remake_row(&row.key());
        }
    }

    fn make_row(self: &Rc<Self>, key: &RowKey) -> gtk::Widget {
        let picker = self.picker.borrow();
        match Row::of(key) {
            Some(Row::Heading(at)) => {
                let heading = label("emoji-heading");
                heading.set_accessible_role(gtk::AccessibleRole::Heading);
                heading.set_text(picker.groups().get(at).map_or("", |group| group.label));
                heading.upcast()
            }
            Some(Row::Emoji(row)) => {
                let line = gtk::Box::builder().css_classes(["emoji-row"]).build();
                for (column, emoji) in picker.rows().get(row).into_iter().flatten().enumerate() {
                    let place = Place { row, column };
                    let button = self.button(place, emoji.text, emoji.label);
                    if picker.in_hand() == Some(place) {
                        self.mark(Some(button.clone().upcast()));
                    }
                    line.append(&button);
                }
                line.upcast()
            }
            None => gtk::Box::default().upcast(),
        }
    }

    fn button(self: &Rc<Self>, place: Place, emoji: &'static str, label: &str) -> gtk::Button {
        let button = gtk::Button::builder()
            .css_classes(["emoji-choice"])
            .label(emoji)
            // The focus stays where the keys are.
            .focusable(false)
            .build();
        name(&button, label);
        let this = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                (this.picked)(emoji);
            }
        });
        let motion = gtk::EventControllerMotion::new();
        let this = Rc::downgrade(self);
        motion.connect_enter(move |_, _, _| {
            if let Some(this) = this.upgrade() {
                this.picker.borrow_mut().take(place);
                this.draw_in_hand();
            }
        });
        let this = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(this) = this.upgrade() {
                this.let_go();
            }
        });
        button.add_controller(motion);
        button
    }

    // The heading that stays

    fn place_heading(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.over.connect_get_child_position(move |over, child| {
            let this = this.upgrade()?;
            if *child != this.heading {
                return None;
            }
            let height = child.preferred_size().1.height();
            Some(gdk::Rectangle::new(
                0,
                -this.pushed.get(),
                over.width(),
                height,
            ))
        });
        let this = Rc::downgrade(self);
        self.list.connect_moved(move |_| {
            let this = this.clone();
            // The list is being laid out, and this changes what is around it.
            glib::idle_add_local_once(move || {
                if let Some(this) = this.upgrade() {
                    this.draw_heading();
                }
            });
        });
    }

    fn draw_heading(&self) {
        let picker = self.picker.borrow();
        let first = self.list.rows_in_view().map(|(first, _)| first);
        let Some(first) = first.and_then(|key| Row::of(&key)) else {
            return;
        };
        let groups = picker.groups();
        let now = match first {
            Row::Heading(at) => at,
            Row::Emoji(row) => groups.partition_point(|g| g.first_row <= row).max(1) - 1,
        };
        let height = self.heading.preferred_size().1.height();
        self.list.set_covered(f64::from(height));
        // The next one comes up from below, and pushes it out.
        let next = self.list.row(&Row::Heading(now + 1).key());
        let top = next.and_then(|next| next.compute_bounds(&self.list));
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        let top = top.map_or(height, |bounds| bounds.y().round() as i32);
        self.pushed.set((height - top).clamp(0, height));
        self.heading
            .set_text(groups.get(now).map_or("", |group| group.label));
        self.over.queue_allocate();
    }

    // The one in hand

    fn mark(&self, button: Option<gtk::Widget>) {
        if let Some(before) = self.marked.take() {
            before.mark("active", false);
        }
        if let Some(button) = &button {
            button.mark("active", true);
        }
        self.marked.replace(button);
    }

    fn draw_in_hand(&self) {
        let picker = self.picker.borrow();
        let in_hand = picker.in_hand();
        let button = in_hand.and_then(|place| {
            let row = self.list.row(&Row::Emoji(place.row).key())?;
            row.observe_children()
                .item(u32::try_from(place.column).ok()?)
                .and_downcast::<gtk::Widget>()
        });
        self.mark(button);
        let emoji = in_hand.and_then(|place| picker.at(place));
        self.preview
            .draw(emoji.map(|emoji| (emoji.text, emoji.label)));
    }

    fn let_go(&self) {
        self.picker.borrow_mut().let_go();
        self.draw_in_hand();
    }

    /// Takes one with the keyboard, which is then in view.
    fn take(&self, take: impl FnOnce(&mut EmojiPicker)) {
        take(&mut self.picker.borrow_mut());
        self.draw_in_hand();
        let in_hand = self.picker.borrow().in_hand();
        match in_hand {
            // With its heading.
            Some(Place { row: 0, .. }) => {
                self.list.go_to(&Row::Heading(0).key(), Align::Start(0.0));
            }
            Some(place) => self
                .list
                .go_to(&Row::Emoji(place.row).key(), Align::Nearest),
            None => {}
        }
    }

    // The skin tone

    fn draw_tone(&self) {
        let picker = self.picker.borrow();
        self.tone.set_label(picker.tone());
        let label = match picker.next_tone() {
            Some(next) => format!("Change skin tone ({next})"),
            None => "Change skin tone".to_owned(),
        };
        name(&self.tone, &label);
    }

    // What the user does

    fn listen(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        self.search.connect_text_notify(move |text| {
            if let Some(this) = this.upgrade() {
                this.picker.borrow_mut().search(&text.text());
                this.fill();
                this.draw_in_hand();
            }
        });
        let this = Rc::downgrade(self);
        self.tone.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.picker.borrow_mut().change_tone();
                this.remake();
                this.draw_tone();
                this.draw_in_hand();
            }
        });
        // The keys of the grid work from the search as well.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, held| {
            let taken = this.upgrade().is_some_and(|this| this.key(key, held));
            taken.into()
        });
        self.root.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            if let Some(this) = this.upgrade() {
                this.take(|picker| picker.take(Place::default()));
            }
        });
        let this = Rc::downgrade(self);
        focus.connect_leave(move |_| this.upgrade().iter().for_each(|this| this.let_go()));
        self.list.add_controller(focus);
        let focus = gtk::EventControllerFocus::new();
        let this = Rc::downgrade(self);
        focus.connect_leave(move |_| this.upgrade().iter().for_each(|this| this.let_go()));
        self.search.add_controller(focus);
    }

    fn key(&self, key: gdk::Key, held: gdk::ModifierType) -> bool {
        use gdk::Key;
        let held = held & gtk::accelerator_get_default_mod_mask();
        if self.tone.is_focus() || !held.difference(gdk::ModifierType::SHIFT_MASK).is_empty() {
            return false;
        }
        let way = match key {
            Key::Left | Key::KP_Left => Way::Left,
            Key::Right | Key::KP_Right => Way::Right,
            Key::Up | Key::KP_Up => Way::Up,
            Key::Down | Key::KP_Down => Way::Down,
            Key::Return | Key::KP_Enter => {
                let emoji = {
                    let picker = self.picker.borrow();
                    let emoji = picker.in_hand().and_then(|place| picker.at(place));
                    emoji.map(|emoji| emoji.text)
                };
                if let Some(emoji) = emoji {
                    (self.picked)(emoji);
                }
                return true;
            }
            _ => return false,
        };
        self.take(|picker| picker.go(way));
        true
    }
}

impl Preview {
    fn new() -> Self {
        let root = gtk::Box::builder()
            .css_classes(["emoji-preview"])
            // The emoji themselves say it.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let emoji = label("emoji-preview-emoji");
        let text = crate::parts::line("emoji-preview-label");
        let hint = label("emoji-preview-hint");
        hint.set_text("Pick an emoji");
        for part in [&emoji, &text, &hint] {
            part.set_accessible_role(gtk::AccessibleRole::Presentation);
            root.append(part);
        }
        Self {
            root,
            emoji,
            label: text,
            hint,
        }
    }

    fn draw(&self, in_hand: Option<(&str, &str)>) {
        let (emoji, label) = in_hand.unwrap_or_default();
        self.emoji.set_text(emoji);
        self.label.set_text(label);
        self.emoji.set_visible(in_hand.is_some());
        self.label.set_visible(in_hand.is_some());
        self.hint.set_visible(in_hand.is_none());
    }
}

fn label(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .xalign(0.0)
        .build()
}

/// Which emoji the fonts here have a picture for.
struct Drawable {
    layout: pango::Layout,
    /// How wide one is.
    one: i32,
}

impl Drawable {
    fn new(window: &gtk::Window) -> Self {
        let layout = window.create_pango_layout(Some("😀"));
        let one = layout.size().0;
        Self { layout, one }
    }

    fn is(&self, emoji: &str) -> bool {
        self.layout.set_text(emoji);
        // One made of several is drawn as all of them where it is not known.
        self.layout.unknown_glyphs_count() == 0 && self.layout.size().0 < 2 * self.one
    }
}
