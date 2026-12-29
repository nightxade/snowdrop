//! Visual mode: making a selection, and what is done to it.

use std::ops::Range;

use crate::Mode;
use crate::edit::Edit;
use crate::keys::{Count, Motion, Object, Operator, Visual};
use crate::motions::object;
use crate::operators::in_case;

impl Edit<'_> {
    pub fn stretch(&mut self, motion: &Motion, count: Count) {
        if let Some(landing) = self.motion(motion, count, false) {
            let text = &self.vim.text;
            let last = text.line_last(text.line_of(text.len()));
            self.vim.cursor = text.offset(landing.to.min(last));
            self.vim.goal = landing.goal;
        }
    }

    pub fn select(&mut self, what: Object, times: usize) {
        let text = &self.vim.text;
        let part = object(text, self.vim.here(), what, times);
        if let Some(part) = part.filter(|part| !part.is_empty()) {
            self.vim.anchor = text.offset(part.start);
            self.vim.cursor = text.offset(part.end - 1);
            self.vim.mode = Mode::Visual;
        }
    }

    pub fn visual(&mut self, command: Visual, times: usize) {
        let has_lines = self.vim.mode == Mode::VisualLine;
        let part = self.vim.selected();
        let lines = self.vim.selected_lines();
        match command {
            Visual::Nothing => {}
            Visual::Leave => self.leave(),
            Visual::Select { lines } => {
                if lines == has_lines {
                    self.leave();
                } else if lines {
                    self.vim.mode = Mode::VisualLine;
                } else {
                    self.vim.mode = Mode::Visual;
                }
            }
            Visual::OtherEnd => std::mem::swap(&mut self.vim.anchor, &mut self.vim.cursor),
            Visual::Take { operator, lines } => self.take(operator, part, lines || has_lines),
            Visual::Indent { more } => {
                self.vim.mode = Mode::Normal;
                self.change(|edit| edit.indent(lines, more, times));
            }
            Visual::Case(case) => {
                let changed = in_case(self.vim.text.slice(part.clone()), case);
                self.put_instead(part, &changed);
            }
            Visual::Replace(character) => {
                let characters = part.clone().map(|at| {
                    if self.vim.text.is(at, "\n") {
                        "\n"
                    } else {
                        character.as_str()
                    }
                });
                let replaced: String = characters.collect();
                self.put_instead(part, &replaced);
            }
            Visual::Join => {
                self.vim.mode = Mode::Normal;
                self.change(|edit| edit.join(lines.0, (lines.1 - lines.0 + 1).max(2)));
            }
            Visual::Put { keep } => self.put_over(part, has_lines, keep, times),
        }
    }

    fn leave(&mut self) {
        self.vim.go_to_normal(self.vim.here());
    }

    fn put_instead(&mut self, part: Range<usize>, text: &str) {
        self.vim.mode = Mode::Normal;
        self.change(|edit| {
            let start = part.start;
            edit.replace(part, text);
            edit.rest_at(start);
        });
    }

    fn take(&mut self, operator: Operator, part: Range<usize>, as_lines: bool) {
        let lines = self.vim.selected_lines();
        self.vim.mode = Mode::Normal;
        let start = part.start;
        let is_yank = operator == Operator::Yank;
        if !is_yank {
            self.vim.cursor = self.vim.text.offset(start);
        }
        if as_lines {
            self.operate_on_lines(operator, lines);
        } else {
            self.operate_on(operator, part);
        }
        if is_yank {
            let line = self.vim.text.line_start(lines.0);
            self.rest_at(if as_lines { line } else { start });
        }
    }

    /// Puts the register in place of the selection, which then is in the register instead.
    fn put_over(&mut self, part: Range<usize>, has_lines: bool, keep: bool, times: usize) {
        let register = &self.vim.register;
        let text = match (register.is_lines, has_lines) {
            (true, false) => format!("\n{}", register.text),
            (true, true) => {
                let text = register.text.strip_suffix('\n');
                text.unwrap_or(&register.text).to_owned()
            }
            (false, _) => register.text.clone(),
        };
        let mut removed = self.vim.text.slice(part.clone()).to_owned();
        self.put_instead(part, &text.repeat(times));
        if !keep {
            if has_lines {
                removed.push('\n');
            }
            self.yank(removed, has_lines);
        }
    }
}
