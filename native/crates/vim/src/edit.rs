//! What all commands are made of. An [`Edit`] is one of them being carried out.

use std::ops::Range;

use crate::keys::{Action, Command, Count, Motion};
use crate::motions::{Landing, Takes, find, follow};
use crate::{Before, Change, Effect, Mode, Register, Vim};

pub struct Edit<'a> {
    pub vim: &'a mut Vim,
    pub effects: Vec<Effect>,
    keys: &'a [String],
    started_in: Mode,
    /// "." repeats it.
    again: bool,
    to_clipboard: bool,
}

impl<'a> Edit<'a> {
    pub fn new(vim: &'a mut Vim, keys: &'a [String], again: bool, to_clipboard: bool) -> Self {
        Self {
            started_in: vim.mode,
            vim,
            effects: Vec::new(),
            keys,
            again,
            to_clipboard,
        }
    }

    pub fn run(mut self, Command { action, count, .. }: Command) -> Vec<Effect> {
        let is_normal = self.started_in == Mode::Normal;
        match action {
            Action::Move(motion) if is_normal => {
                if let Some(landing) = self.motion(&motion, count, false) {
                    self.vim.rest_at(landing.to);
                    self.vim.goal = landing.goal;
                }
            }
            Action::Move(motion) => self.stretch(&motion, count),
            Action::Operate(operator, target) => self.operate(operator, &target, count),
            Action::Normal(command) => self.normal(command, count),
            Action::Object(object) => self.select(object, count.times),
            Action::Visual(command) => self.visual(command, count.times),
        }
        if self.vim.mode != self.started_in {
            self.effects.push(Effect::Mode(self.vim.mode));
        }
        self.effects
    }

    /// Where a motion leads from the cursor.
    pub fn motion(&mut self, motion: &Motion, count: Count, for_operator: bool) -> Option<Landing> {
        let from = self.vim.here();
        let (how, character, is_again) = match motion {
            Motion::Find(how, character) => {
                self.vim.last_find = Some((*how, character.clone()));
                (*how, character.clone(), false)
            }
            Motion::FindAgain { turned } => {
                let (mut how, character) = self.vim.last_find.clone()?;
                how.forward ^= turned;
                (how, character, true)
            }
            motion => {
                let (text, goal) = (&self.vim.text, self.vim.goal);
                return follow(text, from, motion, count, goal, for_operator);
            }
        };
        let to = find(&self.vim.text, from, how, &character, count.times, is_again)?;
        let takes = if how.forward {
            Takes::Including
        } else {
            Takes::UpTo
        };
        Some(Landing {
            to,
            takes,
            goal: None,
        })
    }

    pub fn go_to(&mut self, at: usize) {
        self.vim.cursor = self.vim.text.offset(at);
        self.vim.goal = None;
    }

    /// As [`Self::go_to`], where a block cursor may rest.
    pub fn rest_at(&mut self, at: usize) {
        self.go_to(self.vim.text.rest(at));
    }

    pub fn replace(&mut self, part: Range<usize>, instead: &str) {
        self.vim.text = self.vim.text.with(part, instead);
    }

    pub fn yank(&mut self, text: String, is_lines: bool) {
        if self.to_clipboard {
            self.effects.push(Effect::Copy(text.clone()));
        }
        self.vim.register = Register { text, is_lines };
    }

    /// The keys, if "." can press them: it does so in Normal mode.
    fn repeatable(&self) -> Option<Vec<String>> {
        (self.started_in == Mode::Normal && !self.again).then(|| self.keys.to_vec())
    }

    /// Changes the text in one step to undo.
    pub fn change(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.vim.before();
        change(self);
        if self.vim.text() == before.text {
            return;
        }
        self.vim.note_change(before);
        if let Some(keys) = self.repeatable() {
            self.vim.last_change = Some(Change {
                keys,
                typed: String::new(),
            });
        }
    }

    /// Goes on in Insert mode. What was changed since `before` is one step to undo with what is
    /// typed.
    pub fn insert_at(&mut self, at: usize, times: usize, before: Before) {
        let keys = self.repeatable();
        let at = self.vim.text.offset(at);
        self.vim.start_typing(at, keys, times, before);
    }
}
