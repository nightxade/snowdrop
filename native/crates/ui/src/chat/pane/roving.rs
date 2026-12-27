//! The keyboard among the messages. Tab comes to one of them, the arrows go on from there.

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

use super::Inner;
use crate::chat::Rows;

/// How far up goes on the oldest message, in px, which asks for older ones.
const FURTHER_UP: f64 = 200.0;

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
        keys.connect_key_pressed(move |_, key, _, held| {
            let held = held & gtk::accelerator_get_default_mod_mask();
            let up = match key {
                gdk::Key::Up | gdk::Key::KP_Up => true,
                gdk::Key::Down | gdk::Key::KP_Down => false,
                _ => return glib::Propagation::Proceed,
            };
            match this.upgrade() {
                Some(this) if held.is_empty() => {
                    this.step(up);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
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

    fn has_focus(&self) -> bool {
        self.upgrade().is_some_and(|this| this.has_focus())
    }

    fn go_to_latest(&self) {
        if let Some(this) = self.upgrade() {
            this.go_to_latest();
        }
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
    /// Where Tab would come to.
    fn focus_list(self: &Rc<Self>) {
        let current = self.current.borrow().clone();
        match current {
            Some(current) if self.rows.borrow().contains_key(&current) => {
                self.go_to(&current, false);
            }
            _ => {
                self.list.set_focusable(true);
                self.list.grab_focus();
            }
        }
    }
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
