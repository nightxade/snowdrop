//! The keyboard among the messages. Tab comes to one of them, the arrows go on from there.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{gdk, glib};
use snowdrop_app::actions::Action;
use snowdrop_app::messages::OnMessage;
use snowdrop_core::stores::ui::DeleteFor;
use snowdrop_domain::MessageId;
use snowdrop_list::{Align, RowKey};
use snowdrop_view::{Line, Shows};

use super::{Inner, TOP};
use crate::chat::{By, OPENS, Rows, To};
use crate::keys;
use crate::parts::with_class;

/// How far up goes on the oldest message, in px, which asks for older ones.
const FURTHER_UP: f64 = 200.0;
/// About a line of a message, in px of the design.
const LINE: f64 = 40.0;

fn is_message(line: &Line) -> bool {
    matches!(line.shows, Shows::Message { .. })
}

fn newest(lines: &[Line]) -> Option<RowKey> {
    let last = lines.iter().rfind(|line| is_message(line));
    last.map(|line| line.key.as_str().into())
}

/// The message after one that is no longer there, else the one before it.
fn heir(before: &[Line], now: &[Line], gone: &str) -> Option<RowKey> {
    let at = before.iter().position(|line| line.key == gone)?;
    let there: HashSet<&str> = now.iter().map(|line| line.key.as_str()).collect();
    let (earlier, later) = before.split_at(at);
    let around = later[1..].iter().chain(earlier.iter().rev());
    let mut around = around.filter(|line| is_message(line));
    let heir = around.find(|line| there.contains(line.key.as_str()))?;
    Some(heir.key.as_str().into())
}

impl Inner {
    /// Which message Tab comes to. It is the newest until the user went to another one.
    pub(super) fn settle(self: &Rc<Self>, before: &[Line], now: &[Line]) {
        let current = self.current.borrow().clone();
        let focused = self.focused().is_some();
        let kept = current
            .as_ref()
            .filter(|current| now.iter().any(|line| line.key == ***current));
        match (current.as_ref(), kept) {
            (Some(_), Some(kept)) => {
                let follows = newest(before).as_ref() == Some(kept);
                if follows && !focused {
                    self.set_current(newest(now));
                }
            }
            // The one that has the focus went.
            (Some(gone), None) if focused => {
                if let Some(heir) = heir(before, now, gone) {
                    self.go_to(&heir, false);
                } else {
                    self.set_current(newest(now));
                    self.list.set_focusable(true);
                    self.list.grab_focus();
                }
            }
            // The focus was waiting here for the first of them.
            (None, _) if self.list.is_focus() => {
                if let Some(newest) = newest(now) {
                    self.go_to(&newest, false);
                }
            }
            _ => self.set_current(newest(now)),
        }
    }

    pub(super) fn set_current(&self, key: Option<RowKey>) {
        let before = self.current.replace(key);
        self.mark_current();
        if let Some(before) = before.filter(|before| self.current.borrow().as_ref() != Some(before))
            && let Some(row) = self.rows.borrow().get(&before)
        {
            row.set_current(false);
        }
    }

    /// Without the row of the current message there is still something for Tab to come to.
    pub(super) fn mark_current(&self) {
        let current = self.current.borrow();
        let rows = self.rows.borrow();
        let row = current.as_ref().and_then(|key| rows.get(key));
        if let Some(row) = row {
            row.set_current(true);
        }
        let is_there = row.is_some();
        // The one that has the focus keeps it.
        if !is_there || !self.list.is_focus() {
            self.list.set_focusable(!is_there);
        }
    }

    /// The message that has the focus, or something in it.
    fn focused(&self) -> Option<RowKey> {
        let window = self.list.root().and_downcast::<gtk::Window>()?;
        let focus = gtk::prelude::GtkWindowExt::focus(&window)?;
        let rows = self.rows.borrow();
        let has = |root: gtk::Widget| focus == root || focus.is_ancestor(&root);
        let row = rows.iter().find(|(_, row)| has(row.root()))?;
        Some(row.0.clone())
    }

    fn has_focus(&self) -> bool {
        let window = self.list.root().and_downcast::<gtk::Window>();
        let focus = window.and_then(|window| gtk::prelude::GtkWindowExt::focus(&window));
        focus.is_some_and(|focus| {
            let is_in =
                focus.is_ancestor(&self.list) || focus == *self.list.upcast_ref::<gtk::Widget>();
            // A popover of a message belongs to it, and has keys of its own.
            is_in && focus.native() == self.list.native()
        })
    }

    /// Gives a message the focus, once it is there to have it.
    fn go_to(self: &Rc<Self>, key: &RowKey, show: bool) {
        self.set_current(Some(key.clone()));
        if show {
            self.list.go_to(key, Align::Nearest);
        }
        self.wanted.replace(Some(key.clone()));
        self.give_focus();
    }

    pub(super) fn give_focus(&self) {
        let wanted = self.wanted.borrow().clone();
        let Some(key) = wanted else { return };
        let row = self.rows.borrow().get(&key).cloned();
        if let Some(row) = row {
            self.wanted.take();
            row.set_current(true);
            row.grab_focus();
        }
    }

    fn step(self: &Rc<Self>, up: bool) {
        let lines = self.chat.lines.get();
        let keys: Vec<RowKey> = lines
            .iter()
            .filter(|line| is_message(line))
            .map(|line| line.key.as_str().into())
            .collect();
        drop(lines);
        let shown = self.list.rows_in_view();
        let current = self.current.borrow().clone();
        // Not from one that was left behind by scrolling. Keys can come faster than the list is
        // drawn, though: one that the focus is on its way to is not left behind.
        let on_its_way = |key: &RowKey| self.wanted.borrow().as_ref() == Some(key);
        let from = current
            .filter(|key| on_its_way(key) || self.list.is_near_view(key))
            .and_then(|key| keys.iter().position(|k| *k == key));
        let to = match from {
            Some(at) if up => at.checked_sub(1),
            Some(at) => Some(at + 1),
            None => shown.and_then(|(first, last)| {
                let index = |key: &RowKey| self.list.index_of(key);
                let (first, last) = (index(&first)?, index(&last)?);
                let seen =
                    |key: &&RowKey| index(key).is_some_and(|at| (first..=last).contains(&at));
                let key = if up {
                    keys.iter().rfind(seen)
                } else {
                    keys.iter().find(seen)
                };
                keys.iter().position(|k| Some(k) == key)
            }),
        };
        match to.and_then(|to| keys.get(to)) {
            Some(key) => self.go_to(key, true),
            None if up => self.list.scroll_by(-FURTHER_UP),
            None => {}
        }
    }

    pub(super) fn listen(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, code, held| {
            let Some(this) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let plain = (held & gtk::accelerator_get_default_mod_mask()).is_empty();
            match key {
                gdk::Key::Up | gdk::Key::KP_Up if plain => this.step(true),
                gdk::Key::Down | gdk::Key::KP_Down if plain => this.step(false),
                gdk::Key::Escape if plain && this.drop_answer() => {}
                _ => return keys::run(&this.list, &this.here.context, (key, code, held)).into(),
            }
            glib::Propagation::Stop
        });
        self.list.add_controller(keys);
    }

    fn key_of(&self, id: &MessageId) -> Option<RowKey> {
        let lines = self.chat.lines.get();
        let is_it =
            |line: &&Line| matches!(&line.shows, Shows::Message { id: own, .. } if own == id);
        lines
            .iter()
            .find(is_it)
            .map(|line| line.key.as_str().into())
    }

    /// The message to go to when `id` is deleted: the next one, else the one before it.
    fn around(&self, id: &MessageId) -> Option<RowKey> {
        let gone = self.key_of(id)?;
        let lines = self.chat.lines.get();
        heir(&lines, &lines, &gone)
    }
}

impl Rows for Weak<Inner> {
    fn reveal(&self, id: &MessageId) {
        if let Some(this) = self.upgrade() {
            this.reveal(id);
        }
    }

    fn focus(&self, id: &MessageId) {
        if let Some(this) = self.upgrade()
            && let Some(key) = this.key_of(id)
        {
            this.go_to(&key, false);
        }
    }

    fn delete(&self, id: &MessageId, whom: DeleteFor) {
        let Some(this) = self.upgrade() else { return };
        let settle = self.after_deleting(id);
        let context = &this.here.context;
        let chat = this.here.chat.clone();
        let delete = Action::Message(chat, id.clone(), OnMessage::Delete(whom));
        context.app.act(delete);
        settle();
    }

    fn after_deleting(&self, id: &MessageId) -> Box<dyn FnOnce()> {
        let this = self.clone();
        let next = self.upgrade().and_then(|this| this.around(id));
        Box::new(move || {
            let Some(this) = this.upgrade() else { return };
            match next {
                Some(next) => this.go_to(&next, true),
                None => this.focus_list(),
            }
        })
    }

    fn focus_list(&self) {
        if let Some(this) = self.upgrade() {
            this.focus_list();
        }
    }

    fn return_to(&self, id: &MessageId) {
        let Some(this) = self.upgrade() else { return };
        match this.key_of(id) {
            Some(key) => this.go_to(&key, true),
            None => this.reveal(id),
        }
        this.hold_focus();
    }

    fn let_go(&self) {
        if let Some(this) = self.upgrade() {
            this.wanted.take();
        }
    }

    fn has_focus(&self) -> bool {
        self.upgrade().is_some_and(|this| this.has_focus())
    }

    fn go_to_latest(&self) {
        if let Some(this) = self.upgrade() {
            this.go_to_latest(false);
        }
    }

    fn show(&self, id: &MessageId) {
        if let Some(this) = self.upgrade() {
            this.show(id);
        }
    }

    fn load_older(&self) {
        if let Some(this) = self.upgrade() {
            this.load_older();
        }
    }

    fn step_to(&self, to: To) {
        if let Some(this) = self.upgrade() {
            this.step_to(to);
        }
    }

    fn scroll(&self, by: By, down: bool) {
        if let Some(this) = self.upgrade() {
            this.scroll(by, down);
        }
    }

    fn center(&self) {
        let Some(this) = self.upgrade() else { return };
        if let Some(key) = this.take_in_hand() {
            this.list.glide_to(&key, Align::Center);
        }
    }

    fn at_hand(&self) -> Option<MessageId> {
        let this = self.upgrade()?;
        let key = this.take_in_hand()?;
        this.id_of(&key)
    }

    fn open(&self, id: &MessageId) {
        let Some(this) = self.upgrade() else { return };
        let row = this
            .key_of(id)
            .and_then(|key| this.rows.borrow().get(&key).cloned());
        let opens = row.and_then(|row| with_class(&row.root(), OPENS));
        if let Some(opens) = opens.and_downcast::<gtk::Button>() {
            opens.emit_clicked();
            return;
        }
        let message = this.here.context.app.message(&this.here.chat, id);
        let quote = message
            .filter(|message| !message.deleted)
            .and_then(|message| message.quote.clone());
        if let Some(quote) = quote {
            this.reveal(&MessageId::new(&quote.author_id, quote.sent_at));
        }
    }

    fn is_editing(&self) -> bool {
        self.upgrade().is_some_and(|this| this.is_editing())
    }

    fn pick_reaction(&self, id: &MessageId) {
        let Some(this) = self.upgrade() else { return };
        let row = this
            .key_of(id)
            .and_then(|key| this.rows.borrow().get(&key).cloned());
        if let Some(row) = row {
            Rows::focus(self, id);
            row.pick_reaction();
        }
    }
}

impl Inner {
    fn is_editing(&self) -> bool {
        let window = self.list.root().and_downcast::<gtk::Window>();
        let focus = window.and_then(|window| gtk::prelude::GtkWindowExt::focus(&window));
        let field = focus.filter(ObjectExt::is::<gtk::TextView>);
        field.is_some_and(|field| field.is_ancestor(&self.list))
    }

    fn id_of(&self, key: &RowKey) -> Option<MessageId> {
        let lines = self.chat.lines.get();
        let line = lines.iter().find(|line| line.key == **key)?;
        match &line.shows {
            Shows::Message { id, .. } => Some(id.clone()),
            _ => None,
        }
    }

    /// Nothing of it is hidden, or it fills the view.
    fn is_in_view(&self, key: &RowKey) -> bool {
        let Some((top, bottom)) = self.place_of(key) else {
            return false;
        };
        let view = f64::from(self.list.height());
        let whole = top >= 0.0 && bottom <= view;
        whole || (bottom - top > view && top < view && bottom > 0.0)
    }

    /// The top and the bottom of a row that is there, from the top of the view.
    fn place_of(&self, key: &RowKey) -> Option<(f64, f64)> {
        let row = self.list.row(key).filter(WidgetExt::is_mapped)?;
        let place = row.compute_bounds(&self.list)?;
        let top = f64::from(place.y());
        Some((top, top + f64::from(place.height())))
    }

    fn show(self: &Rc<Self>, id: &MessageId) {
        if self.key_of(id).is_some_and(|key| self.is_in_view(&key)) {
            return;
        }
        self.target.replace(Some((id.clone(), false)));
        self.go_to_target(&self.chat.lines.get());
    }

    fn load_older(&self) {
        if self.window().more_before {
            let app = &self.here.context.app;
            let load = app.history.load_older(&self.here.chat);
            app.app().runtime.spawn(load).detach();
        }
    }

    /// The message something is to be done with, which gets the focus.
    fn take_in_hand(self: &Rc<Self>) -> Option<RowKey> {
        let current = self.current.borrow().clone();
        let is_there = |key: &RowKey| self.rows.borrow().contains_key(key);
        let key = self.focused().or(current.filter(is_there))?;
        if self.focused().is_none() {
            self.go_to(&key, true);
        }
        Some(key)
    }

    pub(super) fn focus_newest(self: &Rc<Self>) {
        let newest = newest(&self.chat.lines.get());
        if let Some(newest) = newest {
            self.go_to(&newest, false);
            self.moved_soon();
        }
    }

    fn step_to(self: &Rc<Self>, to: To) {
        match to {
            To::Last => {
                self.go_to_latest(true);
                self.hold_focus();
            }
            To::First => {
                let first = {
                    let lines = self.chat.lines.get();
                    let first = lines.iter().find(|line| is_message(line));
                    first.map(|line| RowKey::from(line.key.as_str()))
                };
                let Some(first) = first else { return };
                // What comes above it leaves it where it is.
                let top = if self.window().more_before {
                    first.clone()
                } else {
                    TOP.into()
                };
                self.list.go_to(&top, Align::Start(0.0));
                self.go_to(&first, false);
                self.moved_soon();
                self.load_older();
            }
            To::Next | To::Previous => {
                if self.focused().is_some() {
                    self.step(to == To::Previous);
                } else {
                    self.focus_list();
                }
            }
        }
    }

    fn scroll(self: &Rc<Self>, by: By, down: bool) {
        let height = f64::from(self.list.height());
        let current = self.focused();
        let place = current.as_ref().and_then(|key| self.place_of(key));
        let from = place.map_or(height / 2.0, |(top, _)| top);
        let distance = match by {
            By::HalfPage => height / 2.0,
            By::Line => LINE * self.here.context.scale(),
        };
        self.list.scroll_by(if down { distance } else { -distance });
        let this = Rc::downgrade(self);
        once_laid_out(&self.list, move || {
            if let Some(this) = this.upgrade() {
                this.follow_scroll(by, down, current.as_ref(), from);
            }
        });
    }

    /// Gives the focus to what is now where it was.
    fn follow_scroll(self: &Rc<Self>, by: By, down: bool, current: Option<&RowKey>, from: f64) {
        let view = f64::from(self.list.height());
        let mut seen: Vec<(f64, f64, RowKey)> = {
            let lines = self.chat.lines.get();
            let keys = lines.iter().filter(|line| is_message(line));
            let keys = keys.map(|line| RowKey::from(line.key.as_str()));
            keys.filter_map(|key| {
                let (top, bottom) = self.place_of(&key)?;
                (bottom > 0.0 && top < view).then_some((top, bottom, key))
            })
            .collect()
        };
        // Down it is the first that is still there, up the last one.
        if !down {
            seen.reverse();
        }
        let edge = match by {
            By::Line => {
                let left =
                    current.filter(|current| !seen.iter().any(|(_, _, key)| key == *current));
                left.and_then(|_| seen.first())
            }
            By::HalfPage => {
                let y = from.clamp(0.0, (view - 1.0).max(0.0));
                let at = seen
                    .iter()
                    .find(|(top, bottom, _)| *top <= y && y < *bottom);
                at.or(seen.last())
            }
        };
        if let Some((_, _, key)) = edge {
            self.go_to(key, by == By::HalfPage);
        }
    }

    /// The list has the focus until the message that is to have it is there: the next key is for
    /// the messages.
    fn hold_focus(&self) {
        if !self.has_focus() {
            self.list.set_focusable(true);
            self.list.grab_focus();
        }
    }

    /// Where Tab would come to.
    fn focus_list(self: &Rc<Self>) {
        let current = self.current.borrow().clone();
        match current {
            Some(current) if self.rows.borrow().contains_key(&current) => {
                self.go_to(&current, false);
            }
            current => {
                // Nothing is drawn yet: the list only holds the focus until the message is.
                if self.rows.borrow().is_empty() {
                    self.wanted.replace(current);
                }
                self.hold_focus();
            }
        }
    }

    /// Whether there was one that waits in the composer.
    fn drop_answer(&self) -> bool {
        let (ui, chat) = (&self.here.context.app.stores.ui, &self.here.chat);
        let waits = ui.get().reply(chat).is_some();
        if waits {
            ui.update(|ui| ui.set_reply(chat, None, None));
        }
        waits
    }
}

/// Runs it when what was asked of the layout has been done.
fn once_laid_out(widget: &impl IsA<gtk::Widget>, run: impl FnOnce() + 'static) {
    let run = Cell::new(Some(run));
    let frames = Cell::new(0);
    // They are counted before the layout of each frame.
    widget.add_tick_callback(move |_, _| {
        if frames.replace(frames.get() + 1) == 0 {
            return glib::ControlFlow::Continue;
        }
        if let Some(run) = run.take() {
            run();
        }
        glib::ControlFlow::Break
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(of: &str) -> Vec<Line> {
        let line = |key: char| Line {
            key: key.to_string(),
            shows: match key {
                '-' => Shows::New,
                key => Shows::Message {
                    id: MessageId::pending(&key.to_string()),
                    opens: false,
                },
            },
        };
        of.chars().map(line).collect()
    }

    fn after(before: &str, now: &str, gone: &str) -> Option<String> {
        heir(&lines(before), &lines(now), gone).map(|key| key.to_string())
    }

    #[test]
    fn the_message_after_one_that_went_takes_its_place() {
        assert_eq!(after("abc", "ac", "b").as_deref(), Some("c"));
        assert_eq!(after("ab-c", "a-c", "b").as_deref(), Some("c"));
        // More than one went at once.
        assert_eq!(after("abcd", "ad", "b").as_deref(), Some("d"));
    }

    #[test]
    fn after_the_last_one_it_is_the_one_before() {
        assert_eq!(after("abc", "ab", "c").as_deref(), Some("b"));
        assert_eq!(after("ab-c", "ab", "c").as_deref(), Some("b"));
        assert_eq!(after("a", "", "a"), None);
    }
}
