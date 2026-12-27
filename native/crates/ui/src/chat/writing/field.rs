//! The field a message is written in: grows with its text, offers people and emoji, and leaves
//! the rest of the keys to whoever has it.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::{Rc, Weak};

use gtk::accessible::Property;
use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_view::compose::{Edit, Mark, Writing};

use super::suggestions::{Suggestions, relate};
use crate::context::Context;
use crate::keys;
use crate::picking::may_have_files;

/// A key that is not about the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// The one that sends, by the settings.
    Send,
    /// Up, by itself.
    Up,
    Escape,
}

pub struct Field {
    pub root: gtk::Overlay,
    inner: Rc<Inner>,
    _watching: snowdrop_core::Subscription,
}

type Paste = Box<dyn Fn(&gdk::Clipboard)>;

struct Inner {
    context: Context,
    writing: Rc<Writing>,
    view: gtk::TextView,
    scroller: gtk::ScrolledWindow,
    placeholder: gtk::Label,
    suggestions: Suggestions,
    /// The text on screen is being made what it is elsewhere: nobody types.
    showing: Cell<bool>,
    /// An undo or a paste is on its way.
    brings_back: Cell<bool>,
    /// An input method is putting something together.
    composing: Cell<bool>,
    on_press: RefCell<Box<dyn Fn(Press) -> bool>>,
    on_paste: RefCell<Option<Paste>>,
}

/// The byte the `nth` letter begins at.
fn byte_of(text: &str, nth: i32) -> usize {
    let nth = usize::try_from(nth).unwrap_or(0);
    text.char_indices()
        .nth(nth)
        .map_or(text.len(), |(at, _)| at)
}

fn letter_of(text: &str, byte: usize) -> i32 {
    i32::try_from(text[..byte].chars().count()).unwrap_or(i32::MAX)
}

impl Field {
    /// `above` is what the suggestions open above. `tallest` is how much of the window's height
    /// the field takes before it scrolls.
    pub fn new(
        context: &Context,
        writing: &Rc<Writing>,
        above: &impl IsA<gtk::Widget>,
        tallest: f64,
    ) -> Self {
        let view = gtk::TextView::builder()
            .css_classes(["composer-text"])
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .hexpand(true)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .css_classes(["composer-scroller"])
            .child(&view)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .hexpand(true)
            .build();
        let placeholder = crate::parts::line("composer-placeholder");
        placeholder.set_can_target(false);
        placeholder.set_accessible_role(gtk::AccessibleRole::Presentation);
        let root = gtk::Overlay::builder()
            .child(&scroller)
            .hexpand(true)
            .build();
        root.add_overlay(&placeholder);
        let inner = Rc::new_cyclic(|this: &Weak<Inner>| {
            let this = Weak::clone(this);
            let pick = move |item| {
                if let Some(this) = this.upgrade() {
                    this.take(item);
                }
            };
            Inner {
                context: context.clone(),
                writing: Rc::clone(writing),
                suggestions: Suggestions::new(context, writing, above.upcast_ref(), pick),
                view,
                scroller,
                placeholder,
                showing: Cell::default(),
                brings_back: Cell::default(),
                composing: Cell::default(),
                on_press: RefCell::new(Box::new(|_| false)),
                on_paste: RefCell::default(),
            }
        });
        inner.show();
        inner.report_edits();
        inner.follow_caret();
        inner.listen();
        inner.limit_height(tallest);
        let this = Rc::downgrade(&inner);
        let replaced = writing.replaced.subscribe(move |()| {
            if let Some(this) = this.upgrade() {
                this.show();
            }
        });
        Self {
            root,
            inner,
            _watching: replaced,
        }
    }

    /// `press` says whether it had a use for the key.
    pub fn on_press(&self, press: impl Fn(Press) -> bool + 'static) {
        *self.inner.on_press.borrow_mut() = Box::new(press);
    }

    /// `paste` gets what may be more than text. What is only text after all goes to
    /// [`Self::paste_text`].
    pub fn on_paste(&self, paste: impl Fn(&gdk::Clipboard) + 'static) {
        self.inner.on_paste.replace(Some(Box::new(paste)));
    }

    pub fn paste_text(&self, clipboard: &gdk::Clipboard) {
        self.inner.brings_back.set(true);
        self.inner.buffer().paste_clipboard(clipboard, None, true);
    }

    /// What the field is for, read out and shown while it is empty.
    pub fn set_label(&self, label: &str, shown: bool) {
        self.inner.view.update_property(&[Property::Label(label)]);
        let placeholder = if shown { label } else { "" };
        self.inner.placeholder.set_text(placeholder);
    }

    pub fn focus(&self) -> bool {
        self.inner.view.grab_focus()
    }

    pub fn widget(&self) -> &gtk::Widget {
        self.inner.view.upcast_ref()
    }

    /// Puts `text` where the caret is, in place of what is selected.
    pub fn insert(&self, text: &str) {
        let selected = self.inner.selected();
        self.inner.replace(selected, text);
    }
}

impl Inner {
    fn buffer(&self) -> gtk::TextBuffer {
        self.view.buffer()
    }

    /// Shows the text as it is elsewhere, with the caret after it.
    fn show(&self) {
        let buffer = self.buffer();
        self.showing.set(true);
        buffer.begin_irreversible_action();
        buffer.set_text(&self.writing.text());
        buffer.end_irreversible_action();
        buffer.place_cursor(&buffer.end_iter());
        self.showing.set(false);
        self.show_placeholder();
        self.draw_suggestions();
    }

    fn draw_suggestions(&self) {
        self.suggestions.draw();
        relate(&self.view, &self.suggestions);
    }

    fn show_placeholder(&self) {
        let is_empty = self.writing.is_empty() && !self.composing.get();
        self.placeholder.set_visible(is_empty);
    }

    /// What is selected, or where the caret is, in bytes.
    fn selected(&self) -> Range<usize> {
        let buffer = self.buffer();
        let text = self.writing.text();
        let (start, end) = buffer.selection_bounds().unwrap_or_else(|| {
            let caret = buffer.iter_at_mark(&buffer.get_insert());
            (caret, caret)
        });
        byte_of(&text, start.offset())..byte_of(&text, end.offset())
    }

    /// As if the user had typed it: it can be undone.
    fn replace(&self, place: Range<usize>, with: &str) {
        let buffer = self.buffer();
        let text = self.writing.text();
        let at = |byte| buffer.iter_at_offset(letter_of(&text, byte));
        let (mut start, mut end) = (at(place.start), at(place.end));
        buffer.begin_user_action();
        buffer.delete(&mut start, &mut end);
        buffer.insert(&mut start, with);
        buffer.place_cursor(&start);
        buffer.end_user_action();
        self.view.scroll_mark_onscreen(&buffer.get_insert());
    }

    fn take(&self, item: usize) {
        let writing = Rc::clone(&self.writing);
        writing.take(item, |place, with| self.replace(place, with));
        self.caret_moved();
    }

    fn mark(&self, mark: Mark) {
        let text = self.writing.text();
        let change = mark.around(&text, self.selected());
        self.replace(change.place, &change.with);
        let text = self.writing.text();
        let buffer = self.buffer();
        let at = |byte| buffer.iter_at_offset(letter_of(&text, byte));
        buffer.select_range(&at(change.selected.end), &at(change.selected.start));
    }

    /// Tells what changes, as it changes: afterwards the place could only be guessed.
    fn report_edits(self: &Rc<Self>) {
        let buffer = self.buffer();
        let this = Rc::downgrade(self);
        buffer.connect_insert_text(move |_, at, inserted| {
            if let Some(this) = this.upgrade().filter(|this| !this.showing.get()) {
                let at = byte_of(&this.writing.text(), at.offset());
                this.edit(at, 0, inserted);
            }
        });
        let this = Rc::downgrade(self);
        buffer.connect_delete_range(move |_, start, end| {
            if let Some(this) = this.upgrade().filter(|this| !this.showing.get()) {
                let text = this.writing.text();
                let at = byte_of(&text, start.offset());
                let end = byte_of(&text, end.offset());
                if end > at {
                    this.edit(at, end - at, "");
                }
            }
        });
        for signal in ["undo", "redo"] {
            for after in [false, true] {
                let this = Rc::downgrade(self);
                buffer.connect_local(signal, after, move |_| {
                    if let Some(this) = this.upgrade() {
                        this.brings_back.set(!after);
                    }
                    None
                });
            }
        }
        let this = Rc::downgrade(self);
        self.view.connect_paste_clipboard(move |view| {
            let Some(this) = this.upgrade() else { return };
            let clipboard = view.clipboard();
            match &*this.on_paste.borrow() {
                Some(paste) if may_have_files(&clipboard) => {
                    view.stop_signal_emission_by_name("paste-clipboard");
                    paste(&clipboard);
                }
                _ => this.brings_back.set(true),
            }
        });
        let this = Rc::downgrade(self);
        buffer.connect_paste_done(move |_, _| {
            if let Some(this) = this.upgrade() {
                this.brings_back.set(false);
            }
        });
    }

    fn edit(&self, at: usize, removed: usize, inserted: &str) {
        self.writing.edit(Edit {
            at,
            removed,
            inserted,
            brings_back: self.brings_back.get(),
        });
    }

    /// Suggestions come from what the user types and where they go, never by themselves.
    fn follow_caret(self: &Rc<Self>) {
        let buffer = self.buffer();
        let moved = || {
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade().filter(|this| !this.showing.get()) {
                    this.show_placeholder();
                    this.caret_moved();
                }
            }
        };
        let changed = moved();
        buffer.connect_changed(move |_| changed());
        let went = moved();
        buffer.connect_cursor_position_notify(move |_| went());
        let focus = gtk::EventControllerFocus::new();
        let left = moved();
        focus.connect_leave(move |_| left());
        self.view.add_controller(focus);
        let this = Rc::downgrade(self);
        self.view.connect_preedit_changed(move |_, composed| {
            if let Some(this) = this.upgrade() {
                this.composing.set(!composed.is_empty());
                this.show_placeholder();
            }
        });
    }

    fn caret_moved(&self) {
        let caret = self.view.has_focus().then(|| self.selected().end);
        self.writing.caret_at(caret);
        self.draw_suggestions();
    }

    fn listen(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        // Before the field, which has a use for most of them.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, code, held| {
            let Some(this) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let taken = this.pressed(key, held)
                || (!this.composing.get()
                    && keys::run(&this.view, &this.context, (key, code, held)));
            taken.into()
        });
        self.view.add_controller(keys);
    }

    fn pressed(&self, key: gdk::Key, held: gdk::ModifierType) -> bool {
        use gdk::{Key, ModifierType as Held};
        if self.composing.get() {
            return false;
        }
        let held = held & gtk::accelerator_get_default_mod_mask();
        let (shift, plain) = (held == Held::SHIFT_MASK, held.is_empty());
        let main = held.intersects(Held::CONTROL_MASK | Held::META_MASK | Held::SUPER_MASK);
        if let Some(offered) = self.writing.offered() {
            match key {
                Key::Up | Key::KP_Up | Key::Down | Key::KP_Down => {
                    self.writing.go(matches!(key, Key::Down | Key::KP_Down));
                    self.draw_suggestions();
                    return true;
                }
                Key::Tab | Key::KP_Tab | Key::Return | Key::KP_Enter | Key::ISO_Enter if plain => {
                    self.take(offered.active);
                    return true;
                }
                Key::Escape => {
                    self.writing.dismiss();
                    self.draw_suggestions();
                    return true;
                }
                _ => {}
            }
        }
        if main && !held.contains(Held::ALT_MASK) {
            let with_shift = held.contains(Held::SHIFT_MASK);
            let mark = match (key.to_lower(), with_shift) {
                (Key::b, false) => Some(Mark::Bold),
                (Key::i, false) => Some(Mark::Italic),
                (Key::x, true) => Some(Mark::Struck),
                _ => None,
            };
            if let Some(mark) = mark {
                self.mark(mark);
                return true;
            }
        }
        let press = match key {
            Key::Return | Key::KP_Enter | Key::ISO_Enter => {
                let settings = self.context.app.stores.settings.get();
                let sends = if settings.behaviour.enter_to_send {
                    !held.contains(Held::SHIFT_MASK)
                } else {
                    shift || main
                };
                drop(settings);
                if !sends {
                    self.replace(self.selected(), "\n");
                    return true;
                }
                Press::Send
            }
            Key::Up | Key::KP_Up if plain => Press::Up,
            Key::Escape => Press::Escape,
            _ => return false,
        };
        (self.on_press.borrow())(press)
    }

    /// Follows the window's height while the field is in one.
    fn limit_height(self: &Rc<Self>, tallest: f64) {
        let watched: Rc<RefCell<Option<(gdk::Surface, glib::SignalHandlerId)>>> = Rc::default();
        let (this, watching) = (Rc::downgrade(self), Rc::clone(&watched));
        self.scroller.connect_realize(move |scroller| {
            let Some(surface) = scroller.native().and_then(|native| native.surface()) else {
                return;
            };
            let limit = {
                let this = Weak::clone(&this);
                move |surface: &gdk::Surface| {
                    #[allow(clippy::cast_possible_truncation, reason = "part of a window")]
                    let height = (f64::from(surface.height()) * tallest) as i32;
                    if let Some(this) = this.upgrade().filter(|_| height > 0) {
                        this.scroller.set_max_content_height(height);
                    }
                }
            };
            limit(&surface);
            let handler = surface.connect_height_notify(limit);
            watching.replace(Some((surface, handler)));
        });
        self.scroller.connect_unrealize(move |_| {
            if let Some((surface, handler)) = watched.take() {
                surface.disconnect(handler);
            }
        });
    }
}
