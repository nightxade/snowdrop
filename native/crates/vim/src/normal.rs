//! The commands of Normal mode.

use crate::edit::Edit;
use crate::keys::{Case, Count, Insert, Normal};
use crate::operators::in_case;
use crate::{Effect, Mode};

impl Edit<'_> {
    pub fn normal(&mut self, command: Normal, count: Count) {
        let times = count.times;
        let text = &self.vim.text;
        let from = self.vim.here();
        let line = text.line_of(from);
        let (start, end) = (text.line_start(line), text.line_end(line));
        // So many characters, in the line.
        let part = from..end.min(from + times).max(from);
        match command {
            Normal::Nothing => {}
            Normal::Escape => self.effects.push(Effect::Escape),
            Normal::Submit => self.effects.push(Effect::Submit),
            // The cursor stays on its character.
            Normal::NewLine => self.change(|edit| {
                edit.replace(from..from, "\n");
                edit.go_to(from + 1);
            }),
            Normal::Delete => self.delete(part),
            Normal::DeleteBefore => self.delete(from.saturating_sub(times).max(start)..from),
            Normal::Substitute => {
                let before = self.vim.before();
                if !part.is_empty() {
                    self.yank(self.vim.text.slice(part.clone()).to_owned(), false);
                }
                self.replace(part, "");
                self.insert_at(from, 1, before);
            }
            Normal::Replace(with) => {
                if from + times <= end {
                    self.change(|edit| edit.replace_with(from, times, with.as_deref()));
                }
            }
            Normal::ToggleCase => {
                if !part.is_empty() {
                    let toggled = in_case(text.slice(part.clone()), Case::Toggled);
                    let end = part.end;
                    self.change(|edit| {
                        edit.replace(part, &toggled);
                        edit.rest_at(end);
                    });
                }
            }
            Normal::Join => self.change(|edit| edit.join(line, times.max(2))),
            Normal::Put { after } => self.put(after, times),
            Normal::OpenLine { below } => {
                let before = self.vim.before();
                let at = if below { end } else { start };
                self.replace(at..at, "\n");
                self.insert_at(at + usize::from(below), 1, before);
            }
            Normal::Insert(place) => self.insert(place, times),
            Normal::Undo => while_it_does(times, || self.vim.undo()),
            Normal::Redo => while_it_does(times, || self.vim.redo()),
            Normal::Repeat => {
                let effects = self.vim.repeat(count.is_given.then_some(times));
                self.effects.extend(effects);
            }
            Normal::Select { lines } => {
                self.vim.anchor = self.vim.cursor;
                self.vim.mode = if lines {
                    Mode::VisualLine
                } else {
                    Mode::Visual
                };
            }
        }
    }

    fn insert(&mut self, place: Insert, times: usize) {
        let before = self.vim.before();
        self.insert_at(self.vim.insertion(place), times, before);
    }

    fn delete(&mut self, part: std::ops::Range<usize>) {
        if part.is_empty() {
            return;
        }
        self.yank(self.vim.text.slice(part.clone()).to_owned(), false);
        self.change(|edit| {
            let start = part.start;
            edit.replace(part, "");
            edit.rest_at(start);
        });
    }

    /// All of them become one new line, or each the same character.
    fn replace_with(&mut self, from: usize, times: usize, with: Option<&str>) {
        let part = from..from + times;
        if let Some(character) = with {
            self.replace(part, &character.repeat(times));
            self.go_to(from + times - 1);
        } else {
            let line = self.vim.text.line_of(from);
            self.replace(part, "\n");
            self.go_to(self.vim.text.line_start(line + 1));
        }
    }
}

fn while_it_does(times: usize, mut does: impl FnMut() -> bool) {
    for _ in 0..times {
        if !does() {
            break;
        }
    }
}
