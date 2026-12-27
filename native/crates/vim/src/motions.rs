//! Where motions lead, and what an object covers.

use std::ops::Range;

use crate::keys::{Count, Find, Kind, Motion, Object};
use crate::text::{Class, Text};

/// What an operator takes on the way to where a motion leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    UpTo,
    /// The character it leads to, too.
    Including,
    Lines,
}

/// The column that `j` and `k` aim for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Column(usize),
    LineEnd,
}

#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub to: usize,
    pub takes: Takes,
    pub goal: Option<Goal>,
}

impl Landing {
    fn new(to: usize, takes: Takes) -> Self {
        Self {
            to,
            takes,
            goal: None,
        }
    }
}

fn next_word(text: &Text, from: usize, big: bool) -> usize {
    let mut at = from;
    let class = text.class(at, big);
    if class != Class::Blank {
        while at < text.len() && text.class(at, big) == class {
            at += 1;
        }
    }
    while at < text.len() && text.is_blank(at) {
        let ends_line = text.is(at, "\n");
        at += 1;
        // An empty line counts as a word.
        if ends_line && text.is(at, "\n") {
            break;
        }
    }
    at
}

fn word_end(text: &Text, from: usize, big: bool) -> usize {
    let last = text.len().saturating_sub(1);
    let Some(mut at) = (from + 1..text.len()).find(|at| !text.is_blank(*at)) else {
        return last;
    };
    let class = text.class(at, big);
    while at < last && text.class(at + 1, big) == class {
        at += 1;
    }
    at
}

fn word_before(text: &Text, from: usize, big: bool) -> usize {
    let mut at = from.saturating_sub(1);
    while at > 0 && text.is_blank(at) {
        if text.is(at, "\n") && text.is(at - 1, "\n") {
            return at;
        }
        at -= 1;
    }
    let class = text.class(at, big);
    if class != Class::Blank {
        while at > 0 && text.class(at - 1, big) == class {
            at -= 1;
        }
    }
    at
}

/// `next` so many times, as long as that leads somewhere. `None`: it does not at all.
fn repeated(from: usize, times: usize, next: impl Fn(usize) -> usize) -> Option<usize> {
    let mut at = from;
    for _ in 0..times {
        let to = next(at);
        if to == at {
            break;
        }
        at = to;
    }
    (at != from).then_some(at)
}

/// The so-manieth such character in the line. `again`: it is looked for once more, and is not to
/// be the one the cursor is beside already.
pub fn find(
    text: &Text,
    from: usize,
    find: Find,
    character: &str,
    times: usize,
    again: bool,
) -> Option<usize> {
    let line = text.line_of(from);
    let skipped = usize::from(again && find.before);
    let is_it = |at: &usize| text.is(*at, character);
    let nth = times.checked_sub(1)?;
    if find.forward {
        let at = (from + 1 + skipped..text.line_end(line))
            .filter(is_it)
            .nth(nth)?;
        Some(at - usize::from(find.before))
    } else {
        let before = text.line_start(line)..from.saturating_sub(skipped);
        let at = before.rev().filter(is_it).nth(nth)?;
        Some(at + usize::from(find.before))
    }
}

/// The partner of the bracket at the cursor, or of the next one in the line.
fn partner(text: &Text, from: usize) -> Option<usize> {
    const PAIRS: [(&str, &str); 3] = [("(", ")"), ("[", "]"), ("{", "}")];
    let line = from..text.line_end(text.line_of(from));
    let (at, (open, close)) = line.into_iter().find_map(|at| {
        let is_in = |(open, close): &&(&str, &str)| text.is(at, open) || text.is(at, close);
        PAIRS.iter().find(is_in).map(|pair| (at, *pair))
    })?;
    if text.is(at, open) {
        closing(text, at + 1, (open, close))
    } else {
        opening(text, at, (open, close))
    }
}

/// The bracket that closes what is open at `from`.
fn closing(text: &Text, from: usize, (open, close): (&str, &str)) -> Option<usize> {
    let mut depth = 0;
    (from..text.len()).find(|at| {
        if text.is(*at, open) {
            depth += 1;
        } else if text.is(*at, close) {
            depth -= 1;
        }
        depth < 0
    })
}

/// The bracket that opened what is open before `end`.
fn opening(text: &Text, end: usize, (open, close): (&str, &str)) -> Option<usize> {
    let mut depth = 0;
    (0..end).rev().find(|at| {
        if text.is(*at, close) {
            depth += 1;
        } else if text.is(*at, open) {
            depth -= 1;
        }
        depth < 0
    })
}

/// Where a motion leads that needs nothing but the text. `None`: nowhere. `for_operator`: it says
/// what an operator takes, which can be the last character of a line.
pub fn follow(
    text: &Text,
    from: usize,
    motion: &Motion,
    count: Count,
    goal: Option<Goal>,
    for_operator: bool,
) -> Option<Landing> {
    let times = count.times;
    let line = text.line_of(from);
    Some(match *motion {
        Motion::Left => {
            let start = text.line_start(line);
            let to = from.saturating_sub(times).max(start);
            Landing::new((from > start).then_some(to)?, Takes::UpTo)
        }
        Motion::Right => {
            let limit = if for_operator {
                text.line_end(line)
            } else {
                text.line_last(line)
            };
            let to = limit.min(from + times);
            Landing::new((from < limit).then_some(to)?, Takes::UpTo)
        }
        Motion::Up | Motion::Down => {
            let target = if *motion == Motion::Down {
                text.last_line().min(line + times)
            } else {
                line.saturating_sub(times)
            };
            if target == line {
                return None;
            }
            let goal = goal.unwrap_or(Goal::Column(from - text.line_start(line)));
            let last = text.line_last(target);
            let to = match goal {
                Goal::Column(column) => last.min(text.line_start(target) + column),
                Goal::LineEnd => last,
            };
            Landing {
                goal: Some(goal),
                ..Landing::new(to, Takes::Lines)
            }
        }
        Motion::LineStart => Landing::new(text.line_start(line), Takes::UpTo),
        Motion::FirstNonBlank => Landing::new(text.first_non_blank(line), Takes::UpTo),
        Motion::LineEnd => {
            let target = text.last_line().min(line + times - 1);
            Landing {
                goal: Some(Goal::LineEnd),
                ..Landing::new(text.line_last(target), Takes::Including)
            }
        }
        Motion::Word { big } => {
            let to = repeated(from, times, |at| next_word(text, at, big))?;
            Landing::new(to, Takes::UpTo)
        }
        Motion::WordBack { big } => {
            let to = repeated(from, times, |at| word_before(text, at, big))?;
            Landing::new(to, Takes::UpTo)
        }
        Motion::WordEnd { big } => {
            let to = repeated(from, times, |at| word_end(text, at, big))?;
            Landing::new(to, Takes::Including)
        }
        Motion::Line { last } => {
            let target = match (count.is_given, last) {
                (true, _) => text.last_line().min(times.saturating_sub(1)),
                (false, true) => text.last_line(),
                (false, false) => 0,
            };
            Landing::new(text.first_non_blank(target), Takes::Lines)
        }
        Motion::Partner => Landing::new(partner(text, from)?, Takes::Including),
        // They need what was looked for before.
        Motion::Find(..) | Motion::FindAgain { .. } => return None,
    })
}

/// What an object covers.
pub fn object(text: &Text, at: usize, object: Object, times: usize) -> Option<Range<usize>> {
    match object.kind {
        Kind::Word { big } => word(text, at, object.around, big),
        Kind::Quoted(quote) => quoted(text, at, quote, object.around),
        Kind::Between(open, close) => between(text, at, (open, close), object.around, times),
    }
}

/// How far to the left and to the right of a part it goes on like that, in the line.
fn stretch(text: &Text, part: Range<usize>, is_like: impl Fn(usize) -> bool) -> Range<usize> {
    let line = text.whole_lines((text.line_of(part.start), text.line_of(part.start)));
    let before = (line.start..part.start).rev();
    let after = part.end..line.end;
    let left = before.take_while(|at| is_like(*at)).count();
    let right = after.take_while(|at| is_like(*at)).count();
    part.start - left..part.end + right
}

/// With the blanks after it, or if there are none those before it.
fn with_blanks(text: &Text, part: Range<usize>) -> Range<usize> {
    let more = stretch(text, part.clone(), |at| text.is_blank(at));
    if more.end > part.end {
        part.start..more.end
    } else {
        more
    }
}

fn word(text: &Text, at: usize, around: bool, big: bool) -> Option<Range<usize>> {
    let line = text.line_of(at);
    let end = text.line_end(line);
    if text.line_start(line) == end {
        return None;
    }
    let at = at.min(end - 1);
    let class = text.class(at, big);
    let part = stretch(text, at..at + 1, |at| text.class(at, big) == class);
    Some(if !around {
        part
    } else if class == Class::Blank && part.end < end {
        // On blanks: with the word after them.
        let next = text.class(part.end, big);
        let word = stretch(text, part.end..part.end + 1, |at| {
            text.class(at, big) == next
        });
        part.start..word.end
    } else if class == Class::Blank {
        part
    } else {
        with_blanks(text, part)
    })
}

/// The quotes around the cursor, else the first pair after it in the line.
fn quoted(text: &Text, at: usize, quote: &str, around: bool) -> Option<Range<usize>> {
    let line = text.line_of(at);
    let quotes: Vec<usize> = (text.line_start(line)..text.line_end(line))
        .filter(|at| text.is(*at, quote) && !(*at > 0 && text.is(*at - 1, "\\")))
        .collect();
    let before = quotes.partition_point(|quote| *quote < at);
    let first = if quotes.get(before) == Some(&at) {
        // On a quote: every other one opens.
        before - before % 2
    } else if before > 0 && before < quotes.len() {
        before - 1
    } else {
        before
    };
    let (open, close) = (*quotes.get(first)?, *quotes.get(first + 1)?);
    Some(if around {
        with_blanks(text, open..close + 1)
    } else {
        open + 1..close
    })
}

/// The so-manieth pair around the cursor, which may span lines.
fn between(
    text: &Text,
    at: usize,
    pair: (&str, &str),
    around: bool,
    times: usize,
) -> Option<Range<usize>> {
    let mut open = if text.is(at, pair.0) {
        at
    } else {
        opening(text, at, pair)?
    };
    for _ in 1..times {
        open = opening(text, open, pair)?;
    }
    let close = closing(text, open + 1, pair)?;
    if around {
        return Some(open..close + 1);
    }
    // Brackets on lines of their own keep them.
    let start = open + 1 + usize::from(text.is(open + 1, "\n"));
    let blanks = (start..close).rev();
    let blanks = blanks.take_while(|at| text.is(*at, " ") || text.is(*at, "\t"));
    let last = close - blanks.count();
    let end = if last > start && text.is(last - 1, "\n") {
        last - 1
    } else {
        close
    };
    Some(start..end.max(start))
}
