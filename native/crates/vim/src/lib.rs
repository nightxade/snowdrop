//! Vim's keys on a text, without a field or a screen: [`Vim::feed`] takes a key and says what is to
//! be done besides. A host shows [`Vim::text`] and [`Vim::selection`] in its field, and has it
//! adopt what the field has ([`Vim::sync`]) before each key: what is typed in Insert mode goes to
//! the field itself, with its input methods and its suggestions.
//!
//! Motions: `h j k l w b e W B E 0 ^ $ gg G f F t T ; , %`. Operators: `d c y > <` with motions,
//! text objects (`w W " ' ( [ { <`) and lines. Commands: `D C Y x X s S r ~ J p P o O i a I A u
//! Ctrl+R .`, and Visual mode with `v` and `V`. All take counts. There is one register; what goes
//! into `"+` or `"*` goes to the clipboard, too.

mod edit;
mod keys;
mod motions;
mod normal;
mod operators;
mod text;
mod visual;

use std::fmt;
use std::ops::Range;

use edit::Edit;
use keys::{Find, Insert, Not, passes_through};
use motions::Goal;
use operators::Lines;
use text::Text;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Normal,
    #[default]
    Insert,
    Visual,
    VisualLine,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Visual => "VISUAL",
            Self::VisualLine => "V-LINE",
        }
    }
}

/// What the host is to do.
#[derive(Clone, PartialEq, Eq)]
pub enum Effect {
    /// Enter in Normal mode.
    Submit,
    /// Escape in Normal mode, with nothing to cancel: what the field does with it.
    Escape,
    Copy(String),
    Mode(Mode),
}

impl fmt::Debug for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Submit => f.write_str("Submit"),
            Self::Escape => f.write_str("Escape"),
            Self::Copy(_) => f.write_str("Copy"),
            Self::Mode(mode) => f.debug_tuple("Mode").field(mode).finish(),
        }
    }
}

/// What became of a key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fed {
    pub effects: Vec<Effect>,
    /// If not, it is the field's: typing in Insert mode, Tab, and shortcuts.
    pub is_taken: bool,
    /// Keys that are no command here. The host may know them ("gt").
    pub unknown: Vec<String>,
}

impl Fed {
    fn taken(effects: Vec<Effect>) -> Self {
        Self {
            effects,
            is_taken: true,
            unknown: Vec::new(),
        }
    }
}

/// Where typing begins when the host asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Cursor,
    /// After the character of the cursor.
    After,
    Start,
    End,
}

/// What was deleted or yanked last.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    /// Whole lines, which are put above or below.
    pub is_lines: bool,
}

impl fmt::Debug for Register {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Register");
        shown
            .field("is_lines", &self.is_lines)
            .finish_non_exhaustive()
    }
}

/// The text and the cursor before a change.
#[derive(Clone)]
struct Before {
    text: String,
    cursor: usize,
}

/// The last change, for ".".
#[derive(Clone)]
struct Change {
    keys: Vec<String>,
    typed: String,
}

/// Insert mode, from its start.
#[derive(Clone)]
struct Session {
    /// Before the command that led to it: both are undone at once.
    before: Before,
    /// The text when typing began, to see what was typed.
    entry: String,
    /// The command, for ".".
    keys: Option<Vec<String>>,
    /// "3i" types three times.
    times: usize,
}

const UNDO_LIMIT: usize = 200;

/// Places are UTF-16 offsets.
#[derive(Clone)]
pub struct Vim {
    text: Text,
    /// In Normal mode the start of the character under the block.
    cursor: usize,
    /// The other end of the selection.
    anchor: usize,
    mode: Mode,
    /// The keys of a command that is not complete.
    pending: Vec<String>,
    register: Register,
    undo: Vec<Before>,
    redo: Vec<Before>,
    last_change: Option<Change>,
    last_find: Option<(Find, String)>,
    goal: Option<Goal>,
    session: Option<Session>,
}

/// It holds what the user writes.
impl fmt::Debug for Vim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Vim");
        shown.field("mode", &self.mode).finish_non_exhaustive()
    }
}

impl Vim {
    /// In Insert mode, or in Normal mode.
    pub fn new(text: &str, cursor: usize, mode: Mode) -> Self {
        let text = Text::from(text.to_owned());
        let mut vim = Self {
            cursor: cursor.min(text.offset(text.len())),
            text,
            anchor: 0,
            mode,
            pending: Vec::new(),
            register: Register::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            last_change: None,
            last_find: None,
            goal: None,
            session: None,
        };
        match mode {
            Mode::Insert => vim.start_typing(vim.cursor, None, 1, vim.before()),
            Mode::Normal => vim.rest_at(vim.here()),
            Mode::Visual | Mode::VisualLine => {}
        }
        vim
    }

    pub fn text(&self) -> &str {
        self.text.as_str()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn pending(&self) -> &[String] {
        &self.pending
    }

    pub fn register(&self) -> &Register {
        &self.register
    }

    /// What the field is to show as selected: in Normal mode the character under the cursor.
    pub fn selection(&self) -> (usize, usize) {
        match self.mode {
            Mode::Insert => (self.cursor, self.cursor),
            Mode::Normal => {
                let here = self.here();
                let is_on = here < self.text.len() && !self.text.is(here, "\n");
                let end = if is_on {
                    self.text.offset(here + 1)
                } else {
                    self.cursor
                };
                (self.cursor, end)
            }
            Mode::Visual | Mode::VisualLine => {
                let selected = self.selected();
                (
                    self.text.offset(selected.start),
                    self.text.offset(selected.end),
                )
            }
        }
    }

    /// Adopts what the field has: what was typed, where it was clicked, a selection of the
    /// pointer, which becomes Visual mode, or nothing any more after sending.
    pub fn sync(&mut self, text: &str, start: usize, end: usize) {
        let is_same = text == self.text();
        let (start, end) = (start.min(end), start.max(end));
        if is_same && (start, end) == self.selection() {
            return;
        }
        if !is_same {
            self.text = Text::from(text.to_owned());
        }
        if self.mode == Mode::Insert {
            self.cursor = end;
            return;
        }
        let [first, last] = [start, end].map(|offset| self.text.at_offset(offset));
        if !is_same && self.mode != Mode::Normal {
            self.go_to_normal(first);
        } else if last - first > 1 {
            self.pending.clear();
            self.mode = Mode::Visual;
            self.anchor = self.text.offset(first);
            self.cursor = self.text.offset(last - 1);
        } else if self.mode != Mode::Normal {
            self.go_to_normal(first);
        } else {
            self.rest_at(first);
        }
    }

    /// Goes to Insert mode without a key of its own. `keys`: "." is to repeat what is typed, as if
    /// they had been pressed.
    pub fn enter_insert(&mut self, place: Place, keys: Option<Vec<String>>) {
        let at = match place {
            Place::After if self.mode != Mode::Insert => {
                self.text.offset(self.insertion(Insert::After))
            }
            Place::Cursor | Place::After => self.cursor,
            Place::Start => 0,
            Place::End => self.text.offset(self.text.len()),
        };
        if self.mode == Mode::Insert {
            self.cursor = at;
        } else {
            self.pending.clear();
            self.start_typing(at, keys, 1, self.before());
        }
    }

    pub fn feed(&mut self, key: &str) -> Fed {
        self.press(key, false)
    }

    /// `again`: "." repeats it.
    fn press(&mut self, key: &str, again: bool) -> Fed {
        if self.mode == Mode::Insert {
            if !matches!(key, "<Esc>" | "<C-[>") {
                return Fed::default();
            }
            self.stop_typing(again);
            return Fed::taken(vec![Effect::Mode(Mode::Normal)]);
        }
        let mut keys = std::mem::take(&mut self.pending);
        keys.push(key.to_owned());
        let read = if self.mode == Mode::Normal {
            keys::normal(&keys)
        } else {
            keys::visual(&keys)
        };
        match read {
            Ok(command) => {
                let effects = Edit::new(self, &keys, again, command.to_clipboard).run(command);
                Fed::taken(effects)
            }
            Err(Not::Yet) => {
                self.pending = keys;
                Fed::taken(Vec::new())
            }
            Err(Not::Known) => Fed {
                effects: Vec::new(),
                is_taken: keys.len() > 1 || !passes_through(key),
                unknown: keys,
            },
        }
    }

    // The cursor

    /// The character the cursor is on.
    fn here(&self) -> usize {
        self.text.at_offset(self.cursor)
    }

    fn rest_at(&mut self, at: usize) {
        self.cursor = self.text.offset(self.text.rest(at));
    }

    fn go_to_normal(&mut self, at: usize) {
        self.mode = Mode::Normal;
        self.pending.clear();
        self.rest_at(at);
    }

    /// The first and the last character of the selection.
    fn ends(&self) -> (usize, usize) {
        let [one, other] = [self.anchor, self.cursor].map(|offset| self.text.at_offset(offset));
        (one.min(other), one.max(other))
    }

    fn selected_lines(&self) -> Lines {
        let (first, last) = self.ends();
        (self.text.line_of(first), self.text.line_of(last))
    }

    fn selected(&self) -> Range<usize> {
        if self.mode == Mode::VisualLine {
            self.text.whole_lines(self.selected_lines())
        } else {
            let (first, last) = self.ends();
            first..self.text.len().min(last + 1)
        }
    }

    /// Where typing begins in the line.
    fn insertion(&self, place: Insert) -> usize {
        let here = self.here();
        let line = self.text.line_of(here);
        match place {
            Insert::Here => here,
            Insert::After => self.text.line_end(line).min(here + 1),
            Insert::LineStart => self.text.first_non_blank(line),
            Insert::LineEnd => self.text.line_end(line),
        }
    }

    // Undo

    fn before(&self) -> Before {
        Before {
            text: self.text().to_owned(),
            cursor: self.cursor,
        }
    }

    /// A change after an undo is a new way: there is nothing to redo.
    fn note_change(&mut self, before: Before) {
        self.undo.push(before);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.before());
        self.go_back_to(before);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(after) = self.redo.pop() else {
            return false;
        };
        let now = self.before();
        // The cursor stays about where it is.
        let cursor = now.cursor;
        self.undo.push(now);
        self.go_back_to(Before { cursor, ..after });
        true
    }

    fn go_back_to(&mut self, before: Before) {
        self.text = Text::from(before.text);
        self.rest_at(self.text.at_offset(before.cursor));
        self.goal = None;
    }

    // Insert mode

    fn start_typing(&mut self, at: usize, keys: Option<Vec<String>>, times: usize, before: Before) {
        self.mode = Mode::Insert;
        self.cursor = at;
        self.goal = None;
        self.session = Some(Session {
            before,
            entry: self.text().to_owned(),
            keys,
            times,
        });
    }

    fn type_in(&mut self, typed: &str) {
        let (before, after) = self.text().split_at(self.text.byte_of(self.cursor));
        let text = [before, typed, after].concat();
        self.text = Text::from(text);
        self.cursor += snowdrop_domain::text::utf16_len(typed);
    }

    /// Types it as often as the count says, and steps back onto the last character, as Vim does.
    /// All of it is one step to undo.
    fn stop_typing(&mut self, again: bool) {
        if let Some(session) = self.session.take() {
            let typed = typed(&session.entry, self.text()).to_owned();
            if session.times > 1 && !typed.is_empty() {
                self.type_in(&typed.repeat(session.times - 1));
            }
            if self.text() != session.before.text {
                self.note_change(session.before);
            }
            if let Some(keys) = session.keys.filter(|_| !again) {
                self.last_change = Some(Change { keys, typed });
            }
        }
        let here = self.here();
        let start = self.text.line_start(self.text.line_of(here));
        self.go_to_normal(if here > start { here - 1 } else { here });
    }

    /// What "." does: presses the keys of the last change again, and types what was typed. A
    /// count takes the place of the one it had.
    fn repeat(&mut self, count: Option<usize>) -> Vec<Effect> {
        let Some(last) = self.last_change.clone() else {
            return Vec::new();
        };
        let mut keys = last.keys.clone();
        if let Some(count) = count {
            let register = if keys[0] == "\"" { 2 } else { 0 };
            let is_digit = |(at, key): &(usize, &String)| {
                matches!(key.as_bytes(), [b'0'..=b'9']) && (*at > 0 || *key != "0")
            };
            let had = keys[register..].iter().enumerate();
            let had = had.take_while(is_digit).count();
            let digits = count.to_string();
            let digits = digits.chars().map(String::from);
            keys.splice(register..register + had, digits);
        }
        let mut effects = Vec::new();
        for key in &keys {
            effects.extend(self.press(key, true).effects);
        }
        effects.retain(|effect| matches!(effect, Effect::Copy(_)));
        if self.mode == Mode::Insert {
            self.type_in(&last.typed);
            self.stop_typing(true);
        }
        self.last_change = Some(last);
        effects
    }
}

/// What was typed between two texts, if it was in one place.
fn typed<'a>(before: &str, after: &'a str) -> &'a str {
    let same = |(one, other): &(char, char)| one == other;
    let start = before.chars().zip(after.chars()).take_while(same);
    let start: usize = start.map(|(c, _)| c.len_utf8()).sum();
    let (before, after) = (&before[start..], &after[start..]);
    let end = before.chars().rev().zip(after.chars().rev());
    let end: usize = end.take_while(same).map(|(c, _)| c.len_utf8()).sum();
    &after[..after.len() - end]
}
