//! Finding web addresses in the text of a message.
//!
//! An address with its scheme is taken as written, up to the punctuation of the sentence around
//! it. A bare domain (`example.com/path`) counts under the rules of linkify-it 5 (MIT licence),
//! which Signal Desktop uses too: here they are matched by hand, in one pass, because a pattern
//! that tries again and again takes seconds over a hostile message.

use std::ops::Range;

use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};
use url::Url;

use crate::text::is_space;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Where it is in the text, in bytes.
    pub at: Range<usize>,
    /// Always http or https.
    pub href: String,
}

/// Addresses with their scheme, and bare domains. No others: `mailto:` and the like stay text.
pub fn find(text: &str) -> Vec<Link> {
    let mut found = Vec::new();
    let mut last = 0;
    for link in explicit(text) {
        bare(text, last..link.at.start, &mut found);
        last = link.at.end;
        found.push(link);
    }
    bare(text, last..text.len(), &mut found);
    found
}

/// Only addresses with `http://` or `https://`.
pub fn explicit(text: &str) -> Vec<Link> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("://") {
        let colon = from + at;
        let scheme = ["https", "http"].into_iter().find(|scheme| {
            let start = colon.checked_sub(scheme.len());
            start.is_some_and(|start| {
                let typed = text.get(start..colon);
                typed.is_some_and(|typed| typed.eq_ignore_ascii_case(scheme))
                    && !text[..start].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            })
        });
        let host = colon + "://".len();
        from = host;
        let Some(scheme) = scheme else { continue };
        let ends = |c: char| is_space(c) || "<>\"'".contains(c) || is_hidden(c);
        let end = text[host..].find(ends).map_or(text.len(), |at| host + at);
        let start = colon - scheme.len();
        let url = without_ending(&text[start..end]);
        if url.len() > scheme.len() + "://".len() {
            found.push(Link {
                at: start..start + url.len(),
                href: url.to_owned(),
            });
        }
        from = end;
    }
    found
}

/// Where an address leads, as a browser would look it up: in small letters, and with what is not
/// plain ASCII spelled out (`xn--…`), so that it can't pass for another.
pub fn host(href: &str) -> Option<String> {
    let url = Url::parse(href).ok()?;
    url.host_str().map(str::to_owned)
}

/// Takes off what belongs to the sentence: punctuation, and each closing bracket that nothing in
/// the address opens.
fn without_ending(url: &str) -> &str {
    const PUNCTUATION: &str = ".,;:!?”’»」）。、…";
    const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let mut surplus = BRACKETS.map(|(open, close)| {
        let count = |bracket: char| url.matches(bracket).count();
        count(close).saturating_sub(count(open))
    });
    url.trim_end_matches(|c: char| {
        let bracket = BRACKETS.iter().position(|(_, close)| *close == c);
        match bracket {
            Some(at) if surplus[at] > 0 => {
                surplus[at] -= 1;
                true
            }
            _ => PUNCTUATION.contains(c),
        }
    })
}

/// Bare domains in a part of `text` that no address with a scheme is in.
fn bare(text: &str, part: Range<usize>, found: &mut Vec<Link>) {
    let scan = Scan::new(&text[part.clone()]);
    // Not links, but what is inside of them is not one either.
    let mut others = scan.with_scheme().into_iter().peekable();
    let mut end = 0;
    for link in scan.without_scheme() {
        while let Some(other) = others.next_if(|other| other.start <= link.start) {
            if other.start >= end {
                end = other.end;
            }
        }
        if link.start < end {
            continue;
        }
        end = link.end;
        let at = part.start + scan.bytes[link.start]..part.start + scan.bytes[link.end];
        let typed = &text[at.clone()];
        if !typed.contains(is_hidden) {
            found.push(Link {
                href: format!("https://{typed}"),
                at,
            });
        }
    }
}

/// Invisible, and can change the order in which an address is drawn: never part of one.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Spaces, punctuation and controls.
fn is_break(c: char) -> bool {
    c.is_control()
        || is_separator(c)
        || c.general_category_group() == GeneralCategoryGroup::Punctuation
}

fn is_separator(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Separator
}

/// What ends every address.
fn is_blank(c: char) -> bool {
    c.is_control() || is_separator(c)
}

/// Never part of an address.
fn is_wall(c: char) -> bool {
    matches!(c, '<' | '>' | '｜')
}

/// What a domain is made of: anything that is no break. linkify-it looks no closer at characters
/// outside the basic plane, so there even punctuation counts.
fn is_letter(c: char) -> bool {
    c.len_utf16() == 2 || !(is_wall(c) || is_break(c))
}

/// Before a bare domain, besides breaks; it cannot start with one either.
fn is_sign(c: char) -> bool {
    matches!(c, '$' | '+' | '<' | '=' | '>' | '^' | '`' | '|' | '｜')
}

/// The longest part of a domain name.
const LABEL: usize = 63;

/// A text by character. Places are counted in characters, and say what follows.
struct Scan {
    chars: Vec<char>,
    /// Where each character starts in the text, and where the text ends.
    bytes: Vec<usize>,
}

impl Scan {
    fn new(text: &str) -> Self {
        let mut chars: Vec<char> = text.chars().collect();
        close_unclosed(&mut chars);
        let starts = text.char_indices().map(|(at, _)| at);
        let bytes = starts.chain([text.len()]).collect();
        Self { chars, bytes }
    }

    fn at(&self, at: usize) -> Option<char> {
        self.chars.get(at).copied()
    }

    fn is(&self, at: usize, test: impl Fn(char) -> bool) -> bool {
        self.at(at).is_some_and(test)
    }

    fn starts_with(&self, at: usize, word: &str) -> bool {
        let mut word = word.chars().enumerate();
        word.all(|(n, w)| self.is(at + n, |c| c.eq_ignore_ascii_case(&w)))
    }

    fn while_(&self, from: usize, test: impl Fn(char) -> bool) -> usize {
        self.up_to(usize::MAX, from, test)
    }

    /// The end of the characters that pass, or of the first `most` of them: what is longer is no
    /// match anyway, and to read on from every start would take forever.
    fn up_to(&self, most: usize, from: usize, test: impl Fn(char) -> bool) -> usize {
        let more = self.chars[from.min(self.chars.len())..].iter();
        from + more.take(most).take_while(|c| test(**c)).count()
    }

    /// Bare domains, each after the one before.
    fn without_scheme(&self) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut at = 0;
        // Up to here the names of a host that was none: a start among them has the same end.
        let mut barren = 0;
        while at < self.chars.len() {
            let c = self.chars[at];
            let may_follow = !matches!(c, '.' | ':' | '/' | '\\' | '-' | '_' | '@')
                && (is_sign(c) || is_break(c));
            // The text itself may start with one.
            let starts = [(at == 0).then_some(0), may_follow.then_some(at + 1)];
            let link = starts
                .into_iter()
                .flatten()
                .find_map(|start| (start >= barren).then(|| self.bare_link(start, &mut barren))?);
            match link {
                Some(link) => {
                    at = link.end;
                    found.push(link);
                }
                None => at += 1,
            }
        }
        found
    }

    /// The bare domain that starts here. If there is none, `barren` is where its last name starts.
    fn bare_link(&self, start: usize, barren: &mut usize) -> Option<Range<usize>> {
        if self.is(start, is_sign) {
            return None;
        }
        // The last name that a full stop follows; the top level comes after it.
        let mut at = start;
        let mut end = None;
        while let Some(label) = self.label(at) {
            if at > start
                && let Some(top) = self.top_level(at)
                && let Some(port) = self.port(top)
            {
                end = Some(port);
            }
            if !self.is(label, |c| c == '.') {
                break;
            }
            at = label + 1;
        }
        if end.is_none() {
            *barren = at;
        }
        end.map(|end| start..self.path(end))
    }

    /// The end of the part of a domain that starts here: letters, with hyphens between them.
    fn label(&self, from: usize) -> Option<usize> {
        let mut end = self.up_to(LABEL + 1, from, |c| c == '-' || is_letter(c));
        while end > from && self.chars[end - 1] == '-' {
            end -= 1;
        }
        (end > from && self.chars[from] != '-' && end - from <= LABEL).then_some(end)
    }

    /// The end of a top-level domain here.
    fn top_level(&self, from: usize) -> Option<usize> {
        const KNOWN: [&str; 17] = [
            "biz", "com", "edu", "gov", "net", "org", "pro", "web", "xxx", "aero", "asia", "coop",
            "info", "museum", "name", "shop", "рф",
        ];
        let end = self.up_to(LABEL, from, |c| is_letter(c) && !is_break(c));
        let name: String = self.chars[from..end]
            .iter()
            .collect::<String>()
            .to_lowercase();
        if KNOWN.contains(&name.as_str()) || is_country(&name) {
            return Some(end);
        }
        if !self.starts_with(from, "xn--") {
            return None;
        }
        let name = from + "xn--".len();
        let end = self.up_to(60, name, |c| c == '-' || c.is_ascii_alphanumeric());
        (1..=59).contains(&(end - name)).then_some(end)
    }

    /// The end of a port, if there is one, when a host can end there.
    fn port(&self, from: usize) -> Option<usize> {
        let digits = from + 1;
        let end = self.up_to(6, digits, |c| c.is_ascii_digit());
        if !self.is(from, |c| c == ':') || end == digits {
            return self.host_ends(from).then_some(from);
        }
        let port: String = self.chars[digits..end].iter().collect();
        let fits = port.len() < 5 || !port.starts_with('0') && port.parse::<u16>().is_ok();
        (fits && self.host_ends(end)).then_some(end)
    }

    fn host_ends(&self, at: usize) -> bool {
        let Some(c) = self.at(at) else { return true };
        let next = self.at(at + 1);
        match c {
            '-' | '_' => false,
            ':' => !next.is_some_and(|c| c.is_ascii_digit()),
            '.' => next.is_none_or(|c| c != '-' && is_break(c)),
            c => is_wall(c) || is_break(c),
        }
    }

    /// The end of the path, query and fragment that start here, if any do.
    fn path(&self, from: usize) -> usize {
        if !self.is(from, |c| matches!(c, '/' | '?' | '#')) {
            return from;
        }
        let mut at = from + 1;
        while let Some(next) = self.path_piece(at) {
            at = next;
        }
        // Only the slash stands by itself.
        if at == from + 1 && self.chars[from] != '/' {
            return from;
        }
        at
    }

    fn path_piece(&self, at: usize) -> Option<usize> {
        let c = self.at(at)?;
        let next = self.at(at + 1);
        let goes_on = next.is_some_and(|next| !is_blank(next));
        let pair = |close: char, least: usize| {
            let end = self.while_(at + 1, |c| c != close && !is_blank(c));
            let is_closed = self.is(end, |c| c == close) && end - at > least;
            is_closed.then_some(end + 1)
        };
        match c {
            '(' => pair(')', 0),
            '[' => pair(']', 0),
            '{' => pair('}', 0),
            '"' => pair('"', 1),
            '\'' => pair('\'', 1).or_else(|| {
                let in_word = next.is_some_and(|c| c == '-' || is_letter(c));
                in_word.then_some(at + 1)
            }),
            '.' => {
                let end = self.while_(at, |c| c == '.');
                if end - at == 1 {
                    return goes_on.then_some(end);
                }
                let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '%' | '/' | '&');
                self.is(end, known).then_some(end + 1)
            }
            '-' => Some(self.while_(at, |c| c == '-')),
            '!' => {
                let end = self.while_(at, |c| c == '!');
                self.is(end, |c| !is_blank(c)).then_some(end)
            }
            ',' | ';' => goes_on.then_some(at + 1),
            '?' => (goes_on && next != Some('?')).then_some(at + 1),
            ')' | ']' | '}' => None,
            c => (!is_blank(c) && !is_wall(c)).then_some(at + 1),
        }
    }

    /// Addresses with another scheme, or with only the slashes of one.
    fn with_scheme(&self) -> Vec<Range<usize>> {
        const SCHEMES: [&str; 5] = ["http:", "https:", "ftp:", "//", "mailto:"];
        let mut found = Vec::new();
        let mut at = 0;
        while at < self.chars.len() {
            let c = self.chars[at];
            let may_follow = c != '_' && (is_wall(c) || is_break(c));
            let starts = [(at == 0).then_some(0), may_follow.then_some(at + 1)];
            let scheme = starts.into_iter().flatten().find_map(|start| {
                let mut schemes = SCHEMES.iter();
                Some((start, *schemes.find(|s| self.starts_with(start, s))?))
            });
            let Some((start, scheme)) = scheme else {
                at += 1;
                continue;
            };
            let rest = start + scheme.len();
            let end = match scheme {
                "mailto:" => self.mail_address(rest),
                "//" if start > 0 && matches!(self.chars[start - 1], ':' | '/') => None,
                "//" => self.after_slashes(rest, true),
                _ if self.starts_with(rest, "//") => self.after_slashes(rest + 2, false),
                _ => None,
            };
            found.extend(end.map(|end| start..end));
            at = rest;
        }
        found
    }

    /// The end of an address whose `//` is before `from`. `strict`: one name alone is no host.
    fn after_slashes(&self, from: usize, strict: bool) -> Option<usize> {
        let user = self.up_to(51, from, |c| {
            !is_blank(c) && !matches!(c, '@' | '/' | '[' | ']' | '(' | ')')
        });
        let units: usize = self.chars[from..user].iter().map(|c| c.len_utf16()).sum();
        let after_user =
            (self.is(user, |c| c == '@') && (1..=50).contains(&units)).then_some(user + 1);
        let mut starts = after_user.into_iter().chain([from]);
        starts.find_map(|start| {
            let host = self.host(start, strict)?;
            Some(self.path(self.port(host)?))
        })
    }

    fn host(&self, from: usize, strict: bool) -> Option<usize> {
        let mut end = self.label(from)?;
        let is_alone = !self.is(end, |c| c == '.') || self.label(end + 1).is_none();
        if strict && is_alone && !(self.starts_with(from, "localhost") && end - from == 9) {
            return None;
        }
        while self.is(end, |c| c == '.')
            && let Some(next) = self.label(end + 1)
        {
            end = next;
        }
        Some(end)
    }

    fn mail_address(&self, from: usize) -> Option<usize> {
        let is_name = |c: char| c.is_ascii_alphanumeric() || "-;:&=+$,\"._".contains(c);
        let at = self.up_to(65, from, is_name);
        let is_mail =
            self.is(at, |c| c == '@') && (1..=64).contains(&(at - from)) && self.chars[from] != '"';
        let host = is_mail.then(|| self.host(at + 1, false))??;
        self.host_ends(host).then_some(host)
    }
}

/// An opening bracket that nothing closes before the next space ends an address as a closing one
/// does. Turned into one, nobody has to look for its other half.
fn close_unclosed(chars: &mut [char]) {
    const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let mut closed = [false; 3];
    for c in chars.iter_mut().rev() {
        if is_blank(*c) {
            closed = [false; 3];
        }
        for (is_closed, (open, close)) in closed.iter_mut().zip(BRACKETS) {
            if *c == close {
                *is_closed = true;
            } else if *c == open && !*is_closed {
                *c = close;
            }
        }
    }
}

/// The two-letter domains of countries, by their first letter.
fn is_country(name: &str) -> bool {
    let &[first, second] = name.as_bytes() else {
        return false;
    };
    let seconds = match first {
        b'a' => "cdefgilmnoqrstuwxz",
        b'b' => "abdefghijmnorstvwyz",
        b'c' => "acdfghiklmnoruvwxyz",
        b'd' => "ejkmoz",
        b'e' => "cegrstu",
        b'f' => "ijkmor",
        b'g' => "abdefghilmnpqrstuwy",
        b'h' => "kmnrtu",
        b'i' => "delmnoqrst",
        b'j' => "emop",
        b'k' => "eghimnprwyz",
        b'l' => "abcikrstuvy",
        b'm' => "acdeghklmnopqrstuvwxyz",
        b'n' => "acefgilopruz",
        b'o' => "m",
        b'p' => "aefghklmnrstwy",
        b'q' => "a",
        b'r' => "eosuw",
        b's' => "abcdeghijklmnortuvxyz",
        b't' => "cdfghjklmnortvwz",
        b'u' => "agksyz",
        b'v' => "aceginu",
        b'w' => "fs",
        b'y' => "et",
        b'z' => "amw",
        _ => return false,
    };
    seconds.as_bytes().contains(&second)
}
