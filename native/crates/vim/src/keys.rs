//! What a run of keys means: a command, the start of one, or nothing.

/// Where the cursor goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    FirstNonBlank,
    LineEnd,
    /// To the start of the next one.
    Word {
        big: bool,
    },
    /// To the start of this one or the one before.
    WordBack {
        big: bool,
    },
    WordEnd {
        big: bool,
    },
    /// To a line by its number, else to the first or the last.
    Line {
        last: bool,
    },
    Partner,
    Find(Find, String),
    /// The last [`Self::Find`] again.
    FindAgain {
        turned: bool,
    },
}

/// How `f`, `F`, `t` and `T` look for a character in the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Find {
    pub forward: bool,
    /// Beside it, not on it.
    pub before: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word { big: bool },
    Quoted(&'static str),
    Between(&'static str, &'static str),
}

/// "iw", "a(" and the like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object {
    /// With its brackets, quotes, or the blanks beside it.
    pub around: bool,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Motion(Motion),
    Object(Object),
    Lines,
}

/// Where the insertion starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insert {
    Here,
    After,
    LineStart,
    LineEnd,
}

/// What a key does to a text that has no selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Normal {
    Escape,
    Submit,
    NewLine,
    Delete,
    DeleteBefore,
    Substitute,
    /// `None` is a new line.
    Replace(Option<String>),
    ToggleCase,
    Join,
    Put {
        after: bool,
    },
    OpenLine {
        below: bool,
    },
    Insert(Insert),
    Undo,
    Redo,
    Repeat,
    Select {
        lines: bool,
    },
    /// Taken, so that the field does nothing with it: the block of the cursor is a selection,
    /// which it would replace.
    Nothing,
}

/// What a key does to a selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Visual {
    Leave,
    Select {
        lines: bool,
    },
    OtherEnd,
    /// Yank, delete or change; `lines`: whole lines, whatever is selected of them.
    Take {
        operator: Operator,
        lines: bool,
    },
    Indent {
        more: bool,
    },
    Case(Case),
    Replace(String),
    Join,
    Put {
        keep: bool,
    },
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Toggled,
    Lower,
    Upper,
}

/// As typed before a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    pub times: usize,
    pub is_given: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Move(Motion),
    Operate(Operator, Target),
    Normal(Normal),
    Object(Object),
    Visual(Visual),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub action: Action,
    pub count: Count,
    /// What it takes goes to the clipboard, too: `"+` or `"*` came first.
    pub to_clipboard: bool,
}

/// Why there is no command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Not {
    Yet,
    Known,
}

/// The keys that are left to read.
struct Keys<'a>(&'a [String]);

impl<'a> Keys<'a> {
    fn next(&mut self) -> Result<&'a str, Not> {
        let (first, rest) = self.0.split_first().ok_or(Not::Yet)?;
        self.0 = rest;
        Ok(first)
    }

    fn count(&mut self) -> Count {
        let is_digit = |(at, key): &(usize, &String)| {
            key.len() == 1 && key.as_bytes()[0].is_ascii_digit() && (*at > 0 || *key != "0")
        };
        let digits = self.0.iter().enumerate().take_while(is_digit).count();
        let (count, rest) = self.0.split_at(digits);
        self.0 = rest;
        let times = count.iter().fold(0_usize, |n, digit| {
            let digit = usize::from(digit.as_bytes()[0] - b'0');
            n.saturating_mul(10).saturating_add(digit)
        });
        Count {
            times: if digits == 0 { 1 } else { times.min(9999) },
            is_given: digits > 0,
        }
    }

    /// A character, not a key such as Tab.
    fn character(&mut self) -> Result<String, Not> {
        let key = self.next()?;
        if is_named(key) {
            Err(Not::Known)
        } else {
            Ok(key.to_owned())
        }
    }

    fn motion(&mut self) -> Result<Motion, Not> {
        let find = |forward, before| Find { forward, before };
        Ok(match self.next()? {
            "h" | "<Left>" | "<BS>" => Motion::Left,
            "l" | "<Right>" => Motion::Right,
            "j" | "<Down>" => Motion::Down,
            "k" | "<Up>" => Motion::Up,
            "0" | "<Home>" => Motion::LineStart,
            "^" => Motion::FirstNonBlank,
            "$" | "<End>" => Motion::LineEnd,
            key @ ("w" | "W") => Motion::Word { big: key == "W" },
            key @ ("b" | "B") => Motion::WordBack { big: key == "B" },
            key @ ("e" | "E") => Motion::WordEnd { big: key == "E" },
            "G" => Motion::Line { last: true },
            "g" => match self.next()? {
                "g" => Motion::Line { last: false },
                _ => return Err(Not::Known),
            },
            "%" => Motion::Partner,
            "f" => Motion::Find(find(true, false), self.character()?),
            "F" => Motion::Find(find(false, false), self.character()?),
            "t" => Motion::Find(find(true, true), self.character()?),
            "T" => Motion::Find(find(false, true), self.character()?),
            key @ (";" | ",") => Motion::FindAgain { turned: key == "," },
            _ => return Err(Not::Known),
        })
    }

    fn object(&mut self, around: bool) -> Result<Object, Not> {
        let kind = match self.next()? {
            key @ ("w" | "W") => Kind::Word { big: key == "W" },
            "\"" => Kind::Quoted("\""),
            "'" => Kind::Quoted("'"),
            "`" => Kind::Quoted("`"),
            "(" | ")" | "b" => Kind::Between("(", ")"),
            "[" | "]" => Kind::Between("[", "]"),
            "{" | "}" | "B" => Kind::Between("{", "}"),
            "<" | ">" => Kind::Between("<", ">"),
            _ => return Err(Not::Known),
        };
        Ok(Object { around, kind })
    }
}

/// "<Esc>" and "<C-a>", not "<".
fn is_named(key: &str) -> bool {
    key.starts_with('<') && key.len() > 1
}

fn operator(key: &str) -> Option<Operator> {
    Some(match key {
        "d" => Operator::Delete,
        "c" => Operator::Change,
        "y" => Operator::Yank,
        ">" => Operator::Indent,
        "<" => Operator::Outdent,
        _ => return None,
    })
}

/// Reads what is common: a register, a count, and nothing left after the command.
fn command(
    keys: &[String],
    action: impl FnOnce(&mut Keys<'_>, &mut Count) -> Result<Action, Not>,
) -> Result<Command, Not> {
    let mut keys = Keys(keys);
    let mut to_clipboard = false;
    if keys.0.first().is_some_and(|key| key == "\"") {
        keys.next()?;
        to_clipboard = matches!(keys.next()?, "+" | "*");
    }
    let mut count = keys.count();
    let action = action(&mut keys, &mut count)?;
    if !keys.0.is_empty() {
        return Err(Not::Known);
    }
    Ok(Command {
        action,
        count,
        to_clipboard,
    })
}

pub fn normal(keys: &[String]) -> Result<Command, Not> {
    command(keys, |keys, count| {
        let all = keys.0;
        let key = keys.next()?;
        if let Some(operator) = operator(key) {
            let more = keys.count();
            count.times *= more.times;
            count.is_given |= more.is_given;
            let target = match keys.0.first().map(String::as_str) {
                Some(again) if again == key => {
                    keys.next()?;
                    Target::Lines
                }
                Some(which @ ("i" | "a")) => {
                    keys.next()?;
                    Target::Object(keys.object(which == "a")?)
                }
                _ => Target::Motion(keys.motion()?),
            };
            return Ok(Action::Operate(operator, target));
        }
        let to_line_end = || Target::Motion(Motion::LineEnd);
        Ok(Action::Normal(match key {
            "C" => return Ok(Action::Operate(Operator::Change, to_line_end())),
            "D" => return Ok(Action::Operate(Operator::Delete, to_line_end())),
            "S" => return Ok(Action::Operate(Operator::Change, Target::Lines)),
            "Y" => return Ok(Action::Operate(Operator::Yank, Target::Lines)),
            "<Esc>" | "<C-[>" => Normal::Escape,
            "<CR>" => Normal::Submit,
            "<S-CR>" => Normal::NewLine,
            "<C-v>" | "<C-x>" => Normal::Nothing,
            "x" | "<Del>" => Normal::Delete,
            "X" => Normal::DeleteBefore,
            "s" => Normal::Substitute,
            "r" if keys.0.first().is_some_and(|key| key == "<CR>") => {
                keys.next()?;
                Normal::Replace(None)
            }
            "r" => Normal::Replace(Some(keys.character()?)),
            "~" => Normal::ToggleCase,
            "J" => Normal::Join,
            "p" | "P" => Normal::Put { after: key == "p" },
            "o" | "O" => Normal::OpenLine { below: key == "o" },
            "i" => Normal::Insert(Insert::Here),
            "a" => Normal::Insert(Insert::After),
            "I" => Normal::Insert(Insert::LineStart),
            "A" => Normal::Insert(Insert::LineEnd),
            "u" => Normal::Undo,
            "<C-r>" => Normal::Redo,
            "." => Normal::Repeat,
            "v" | "V" => Normal::Select { lines: key == "V" },
            _ => {
                keys.0 = all;
                return keys.motion().map(Action::Move);
            }
        }))
    })
}

pub fn visual(keys: &[String]) -> Result<Command, Not> {
    command(keys, |keys, _| {
        let all = keys.0;
        let take = |operator, lines| Visual::Take { operator, lines };
        Ok(Action::Visual(match keys.next()? {
            key @ ("i" | "a") => return Ok(Action::Object(keys.object(key == "a")?)),
            "r" => Visual::Replace(keys.character()?),
            "d" | "x" | "<Del>" => take(Operator::Delete, false),
            "X" | "D" => take(Operator::Delete, true),
            "c" | "s" => take(Operator::Change, false),
            "C" | "S" | "R" => take(Operator::Change, true),
            key @ ("y" | "Y") => take(Operator::Yank, key == "Y"),
            key @ (">" | "<") => Visual::Indent { more: key == ">" },
            "~" => Visual::Case(Case::Toggled),
            "u" => Visual::Case(Case::Lower),
            "U" => Visual::Case(Case::Upper),
            "J" => Visual::Join,
            key @ ("p" | "P") => Visual::Put { keep: key == "P" },
            "o" | "O" => Visual::OtherEnd,
            key @ ("v" | "V") => Visual::Select { lines: key == "V" },
            "<Esc>" | "<C-[>" | "<CR>" => Visual::Leave,
            "<C-v>" | "<C-x>" => Visual::Nothing,
            _ => {
                keys.0 = all;
                return keys.motion().map(Action::Move);
            }
        }))
    })
}

/// Whether a key that means nothing here keeps what it means elsewhere, such as Tab and Ctrl+K.
/// Others would type something, or replace the block of the cursor.
pub fn passes_through(key: &str) -> bool {
    let is_taken = matches!(key, "<Esc>" | "<CR>" | "<BS>" | "<Del>" | "<C-v>" | "<C-x>");
    is_named(key) && !is_taken
}
