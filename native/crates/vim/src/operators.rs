//! Operators, and the changes of lines that other commands need, too.

use std::ops::Range;

use crate::edit::Edit;
use crate::keys::{Case, Count, Motion, Operator, Target};
use crate::motions::{Takes, object};
use crate::text::Text;

/// The first and the last one.
pub type Lines = (usize, usize);

impl Edit<'_> {
    pub fn operate(&mut self, operator: Operator, target: &Target, count: Count) {
        let from = self.vim.here();
        let text = &self.vim.text;
        match target {
            Target::Lines => {
                let line = text.line_of(from);
                let last = text.last_line().min(line + count.times - 1);
                self.operate_on_lines(operator, (line, last));
            }
            Target::Object(what) => {
                if let Some(part) = object(text, from, *what, count.times) {
                    self.operate_on(operator, part);
                }
            }
            Target::Motion(motion) => self.operate_along(operator, motion, count),
        }
    }

    fn operate_along(&mut self, operator: Operator, motion: &Motion, count: Count) {
        let from = self.vim.here();
        let motion = match *motion {
            // "cw" on a word leaves the blanks after it.
            Motion::Word { big }
                if operator == Operator::Change && !self.vim.text.is_blank(from) =>
            {
                &Motion::WordEnd { big }
            }
            _ => motion,
        };
        let Some(landing) = self.motion(motion, count, true) else {
            return;
        };
        let text = &self.vim.text;
        let (start, mut end) = (from.min(landing.to), from.max(landing.to));
        if landing.takes == Takes::Lines {
            let lines = (text.line_of(start), text.line_of(end));
            return self.operate_on_lines(operator, lines);
        }
        // Not the end of the line: "d$" in an empty one deletes nothing.
        if landing.takes == Takes::Including && !text.is(landing.to, "\n") {
            end += 1;
        }
        // The last word of a line ends with it.
        let line = text.line_of(start);
        if matches!(motion, Motion::Word { .. }) && text.line_of(end) > line && end > from {
            end = text.line_end(line).max(start);
            if end == start {
                return;
            }
        }
        self.operate_on(operator, start..end.min(text.len()));
    }

    pub fn operate_on(&mut self, operator: Operator, part: Range<usize>) {
        if matches!(operator, Operator::Indent | Operator::Outdent) {
            let lines = self.vim.text.lines_of(&part);
            return self.operate_on_lines(operator, lines);
        }
        let start = part.start;
        self.yank(self.vim.text.slice(part.clone()).to_owned(), false);
        match operator {
            Operator::Delete => self.change(|edit| {
                edit.replace(part, "");
                edit.rest_at(start);
            }),
            Operator::Change => {
                let before = self.vim.before();
                self.replace(part, "");
                self.insert_at(start, 1, before);
            }
            _ => self.rest_at(start),
        }
    }

    pub fn operate_on_lines(&mut self, operator: Operator, lines: Lines) {
        let text = &self.vim.text;
        let part = text.whole_lines(lines);
        let start = part.start;
        let taken = format!("{}\n", text.slice(part.clone()));
        match operator {
            Operator::Yank => {
                let is_above = lines.0 < text.line_of(self.vim.here());
                self.yank(taken, true);
                if is_above {
                    self.go_to(start);
                }
            }
            Operator::Indent | Operator::Outdent => {
                self.change(|edit| edit.indent(lines, operator == Operator::Indent, 1));
            }
            Operator::Delete => {
                self.yank(taken, true);
                self.change(|edit| edit.delete_lines(lines));
            }
            Operator::Change => {
                self.yank(taken, true);
                let before = self.vim.before();
                self.replace(part, "");
                self.insert_at(start, 1, before);
            }
        }
    }

    fn delete_lines(&mut self, (first, last): Lines) {
        let text = &self.vim.text;
        let part = if last < text.last_line() {
            text.line_start(first)..text.line_start(last + 1)
        } else if first > 0 {
            text.line_end(first - 1)..text.len()
        } else {
            0..text.len()
        };
        self.replace(part, "");
        let text = &self.vim.text;
        self.go_to(text.first_non_blank(first.min(text.last_line())));
    }

    /// Two spaces more or less, so many times.
    pub fn indent(&mut self, (first, last): Lines, more: bool, times: usize) {
        let shifted = |line: &str| {
            if line.is_empty() {
                String::new()
            } else if more {
                "  ".repeat(times) + line
            } else {
                let mut line = line;
                for _ in 0..times {
                    line = line
                        .strip_prefix('\t')
                        .or_else(|| line.strip_prefix("  "))
                        .or_else(|| line.strip_prefix(' '))
                        .unwrap_or(line);
                }
                line.to_owned()
            }
        };
        let lines = self.vim.text().split('\n').enumerate();
        let lines = lines.map(|(at, line)| {
            if (first..=last).contains(&at) {
                shifted(line)
            } else {
                line.to_owned()
            }
        });
        self.vim.text = lines.collect::<Vec<_>>().join("\n").into();
        self.go_to(self.vim.text.first_non_blank(first));
    }

    /// Makes one line of several, with a space where they met.
    pub fn join(&mut self, line: usize, lines: usize) {
        let last = self.vim.text.last_line().min(line + lines - 1);
        for _ in line..last {
            let text = &self.vim.text;
            let is_blank = |at: usize| text.is(at, " ") || text.is(at, "\t");
            let (start, end) = (text.line_start(line), text.line_end(line));
            let next_end = text.line_end(line + 1);
            let next = (end + 1..next_end).find(|at| !is_blank(*at));
            let next = next.unwrap_or(next_end);
            let kept = (start..end).rev().find(|at| !is_blank(*at));
            let left = kept.map_or(start, |at| at + 1);
            let is_apart = left > start && next < next_end && !text.is(next, ")");
            self.replace(left..next, if is_apart { " " } else { "" });
            self.go_to(left);
        }
        self.rest_at(self.vim.here());
    }

    pub fn put(&mut self, after: bool, times: usize) {
        let register = self.vim.register.clone();
        if register.text.is_empty() {
            return;
        }
        let from = self.vim.here();
        let line = self.vim.text.line_of(from);
        let put = register.text.repeat(times);
        self.change(|edit| {
            let text = &edit.vim.text;
            if !register.is_lines {
                let is_after = after && from < text.line_end(line);
                let at = from + usize::from(is_after);
                edit.replace(at..at, &put);
                let more = Text::from(put).len();
                return edit.rest_at(at + more - 1);
            }
            let end = text.line_end(line);
            let start = text.line_start(line);
            if !after {
                edit.replace(start..start, &put);
            } else if end == text.len() {
                // There is no line after it whose start it could go to.
                let put = put.strip_suffix('\n').unwrap_or(&put);
                edit.replace(end..end, &format!("\n{put}"));
            } else {
                edit.replace(end + 1..end + 1, &put);
            }
            let line = line + usize::from(after);
            edit.go_to(edit.vim.text.first_non_blank(line));
        });
    }
}

pub fn in_case(text: &str, case: Case) -> String {
    match case {
        Case::Lower => text.to_lowercase(),
        Case::Upper => text.to_uppercase(),
        Case::Toggled => {
            let toggled = text.chars().map(|c| {
                if c.to_lowercase().eq([c]) {
                    c.to_uppercase().collect::<String>()
                } else {
                    c.to_lowercase().collect()
                }
            });
            toggled.collect()
        }
    }
}
