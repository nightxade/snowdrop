//! A CSS reader after CSS Syntax 3: tokens, then the tree of blocks and functions.
//!
//! What GTK is given is written back out from these tokens, never copied from the input, so that
//! GTK cannot read something (an address, say) where this reader saw something else.

use std::fmt::Write as _;

/// Blocks nested deeper than this are not read: nothing sensible needs them.
const MAX_DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Token {
    Space,
    Comment,
    Ident(String),
    At(String),
    Hash(String),
    String(String),
    Url(String),
    /// A string or url cut short.
    Bad,
    Number {
        value: f64,
        written: String,
    },
    Percentage {
        written: String,
    },
    Dimension {
        value: f64,
        written: String,
        unit: String,
    },
    Delim(char),
    Colon,
    Semicolon,
    Comma,
    Function(String),
    Open(char),
    Close(char),
}

/// A token, or a bracketed group of them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Node {
    pub line: usize,
    pub kind: NodeKind,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum NodeKind {
    Token(Token),
    Block { open: char, children: Vec<Node> },
    Function { name: String, children: Vec<Node> },
    TooDeep,
}

impl Node {
    pub(super) fn is_blank(&self) -> bool {
        matches!(self.kind, NodeKind::Token(Token::Space | Token::Comment))
    }

    pub(super) fn is(&self, token: &Token) -> bool {
        matches!(&self.kind, NodeKind::Token(t) if t == token)
    }
}

struct Reader {
    chars: Vec<char>,
    at: usize,
    line: usize,
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

impl Reader {
    fn new(css: &str) -> Self {
        // The preprocessing of the specification: one kind of newline, no NUL.
        let css = css.replace("\r\n", "\n").replace(['\r', '\u{c}'], "\n");
        Self {
            chars: css
                .chars()
                .map(|c| if c == '\0' { '\u{fffd}' } else { c })
                .collect(),
            at: 0,
            line: 1,
        }
    }

    fn peek(&self, ahead: usize) -> char {
        self.chars.get(self.at + ahead).copied().unwrap_or('\0')
    }

    fn done(&self) -> bool {
        self.at >= self.chars.len()
    }

    fn next(&mut self) -> char {
        let c = self.peek(0);
        if c == '\n' {
            self.line += 1;
        }
        self.at += 1;
        c
    }

    fn starts_escape(&self, ahead: usize) -> bool {
        self.peek(ahead) == '\\' && self.peek(ahead + 1) != '\n'
    }

    fn starts_name(&self, ahead: usize) -> bool {
        let c = self.peek(ahead);
        if c == '-' {
            let next = self.peek(ahead + 1);
            is_name_start(next) || next == '-' || self.starts_escape(ahead + 1)
        } else {
            is_name_start(c) || self.starts_escape(ahead)
        }
    }

    fn starts_number(&self) -> bool {
        let digit = |ahead| self.peek(ahead).is_ascii_digit();
        match self.peek(0) {
            '+' | '-' => digit(1) || (self.peek(1) == '.' && digit(2)),
            '.' => digit(1),
            _ => digit(0),
        }
    }

    /// The character an escape stands for; the backslash has been read.
    fn escape(&mut self) -> char {
        if self.done() {
            return '\u{fffd}';
        }
        let first = self.next();
        let Some(mut code) = first.to_digit(16) else {
            return first;
        };
        for _ in 0..5 {
            let Some(digit) = self.peek(0).to_digit(16) else {
                break;
            };
            code = code * 16 + digit;
            self.next();
        }
        if is_space(self.peek(0)) {
            self.next();
        }
        char::from_u32(code)
            .filter(|&c| c != '\0')
            .unwrap_or('\u{fffd}')
    }

    fn name(&mut self) -> String {
        let mut out = String::new();
        loop {
            if is_name(self.peek(0)) && !self.done() {
                out.push(self.next());
            } else if self.starts_escape(0) {
                self.next();
                out.push(self.escape());
            } else {
                return out;
            }
        }
    }

    fn string(&mut self, quote: char) -> Token {
        let mut out = String::new();
        while !self.done() {
            match self.peek(0) {
                c if c == quote => {
                    self.next();
                    break;
                }
                '\n' => return Token::Bad,
                '\\' => {
                    self.next();
                    if self.peek(0) == '\n' {
                        self.next();
                    } else if !self.done() {
                        out.push(self.escape());
                    }
                }
                _ => out.push(self.next()),
            }
        }
        Token::String(out)
    }

    fn url(&mut self) -> Token {
        while is_space(self.peek(0)) {
            self.next();
        }
        let mut out = String::new();
        let mut bad = false;
        while !self.done() {
            match self.next() {
                ')' => break,
                '\\' if self.peek(0) != '\n' => out.push(self.escape()),
                c @ ('"' | '\'' | '(' | '\\') => {
                    bad = true;
                    out.push(c);
                }
                c if is_space(c) => {
                    while is_space(self.peek(0)) {
                        self.next();
                    }
                    bad |= !matches!(self.peek(0), ')' | '\0');
                }
                c => out.push(c),
            }
        }
        if bad { Token::Bad } else { Token::Url(out) }
    }

    fn digits(&mut self, out: &mut String) {
        while self.peek(0).is_ascii_digit() {
            out.push(self.next());
        }
    }

    fn number(&mut self) -> Token {
        let mut written = String::new();
        if matches!(self.peek(0), '+' | '-') {
            written.push(self.next());
        }
        self.digits(&mut written);
        if self.peek(0) == '.' && self.peek(1).is_ascii_digit() {
            written.push(self.next());
            self.digits(&mut written);
        }
        let signed = matches!(self.peek(1), '+' | '-') && self.peek(2).is_ascii_digit();
        if matches!(self.peek(0), 'e' | 'E') && (self.peek(1).is_ascii_digit() || signed) {
            written.push(self.next());
            written.push(self.next());
            self.digits(&mut written);
        }
        let value = written.parse().unwrap_or(0.0);
        if self.starts_name(0) {
            let unit = self.name();
            Token::Dimension {
                value,
                written,
                unit,
            }
        } else if self.peek(0) == '%' {
            self.next();
            Token::Percentage { written }
        } else {
            Token::Number { value, written }
        }
    }

    fn word(&mut self) -> Token {
        let name = self.name();
        if self.peek(0) != '(' {
            return Token::Ident(name);
        }
        self.next();
        if name.eq_ignore_ascii_case("url") {
            let mut ahead = 0;
            while is_space(self.peek(ahead)) {
                ahead += 1;
            }
            if !matches!(self.peek(ahead), '"' | '\'') {
                return self.url();
            }
        }
        Token::Function(name)
    }

    fn comment(&mut self) -> Token {
        self.next();
        self.next();
        while !self.done() {
            if self.next() == '*' && self.peek(0) == '/' {
                self.next();
                break;
            }
        }
        Token::Comment
    }

    fn token(&mut self) -> Token {
        let c = self.peek(0);
        if is_space(c) {
            while is_space(self.peek(0)) {
                self.next();
            }
            return Token::Space;
        }
        if c == '/' && self.peek(1) == '*' {
            return self.comment();
        }
        if self.starts_number() {
            return self.number();
        }
        if self.starts_name(0) {
            return self.word();
        }
        self.next();
        match c {
            '"' | '\'' => self.string(c),
            '#' if is_name(self.peek(0)) || self.starts_escape(0) => Token::Hash(self.name()),
            '@' if self.starts_name(0) => Token::At(self.name()),
            '(' | '[' | '{' => Token::Open(c),
            ')' | ']' | '}' => Token::Close(c),
            ':' => Token::Colon,
            ';' => Token::Semicolon,
            ',' => Token::Comma,
            _ => Token::Delim(c),
        }
    }
}

struct Open {
    line: usize,
    closer: char,
    /// The function's name, for a function.
    name: Option<String>,
    children: Vec<Node>,
}

impl Open {
    fn close(self) -> Node {
        let kind = match (self.name, self.closer) {
            (Some(name), _) => NodeKind::Function {
                name,
                children: self.children,
            },
            (None, closer) => NodeKind::Block {
                open: match closer {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                },
                children: self.children,
            },
        };
        Node {
            line: self.line,
            kind,
        }
    }
}

/// The stylesheet as a tree. What is left open at the end is closed there.
pub(super) fn parse(css: &str) -> Vec<Node> {
    let mut reader = Reader::new(css);
    let mut top: Vec<Node> = Vec::new();
    let mut stack: Vec<Open> = Vec::new();
    // Closers still owed inside a group that is too deep to keep.
    let mut skipped: Vec<char> = Vec::new();
    while !reader.done() {
        let line = reader.line;
        let token = reader.token();
        let opened = match &token {
            Token::Open('(') => Some((')', None)),
            Token::Open('[') => Some((']', None)),
            Token::Open(_) => Some(('}', None)),
            Token::Function(name) => Some((')', Some(name.clone()))),
            _ => None,
        };
        if let Some((closer, name)) = opened {
            if stack.len() >= MAX_DEPTH {
                skipped.push(closer);
            } else {
                stack.push(Open {
                    line,
                    closer,
                    name,
                    children: Vec::new(),
                });
            }
            continue;
        }
        if let Some(&closer) = skipped.last() {
            if token == Token::Close(closer) {
                skipped.pop();
                if skipped.is_empty() {
                    let kind = NodeKind::TooDeep;
                    push(&mut top, &mut stack, Node { line, kind });
                }
            }
            continue;
        }
        match token {
            Token::Close(c) if stack.last().is_some_and(|open| open.closer == c) => {
                if let Some(open) = stack.pop() {
                    push(&mut top, &mut stack, open.close());
                }
            }
            token => {
                let kind = NodeKind::Token(token);
                push(&mut top, &mut stack, Node { line, kind });
            }
        }
    }
    if !skipped.is_empty() {
        let line = reader.line;
        let kind = NodeKind::TooDeep;
        push(&mut top, &mut stack, Node { line, kind });
    }
    while let Some(open) = stack.pop() {
        push(&mut top, &mut stack, open.close());
    }
    top
}

fn push(top: &mut Vec<Node>, stack: &mut [Open], node: Node) {
    stack
        .last_mut()
        .map_or(top, |open| &mut open.children)
        .push(node);
}

fn hex_escape(c: char, out: &mut String) {
    // Writing to a string cannot fail.
    let _ = write!(out, "\\{:x} ", u32::from(c));
}

/// An identifier written so that it reads back as this name.
pub(super) fn ident(name: &str) -> String {
    let mut out = String::new();
    for (at, c) in name.chars().enumerate() {
        let leading_digit = c.is_ascii_digit() && (at == 0 || (at == 1 && name.starts_with('-')));
        if c.is_control() || leading_digit {
            hex_escape(c, &mut out);
        } else if is_name(c) && !(c == '-' && name.len() == 1) {
            out.push(c);
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    out
}

/// A quoted string.
pub(super) fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => hex_escape(c, &mut out),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The nodes as CSS again, without comments. For showing to the person as much as for output.
pub(super) fn write(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        write_node(node, &mut out);
    }
    out.trim().to_owned()
}

fn space(out: &mut String) {
    if !out.is_empty() && !out.ends_with([' ', '(']) {
        out.push(' ');
    }
}

fn write_node(node: &Node, out: &mut String) {
    match &node.kind {
        NodeKind::Token(token) => write_token(token, out),
        NodeKind::Function { name, children } => {
            out.push_str(&ident(name));
            write_group('(', children, ')', out);
        }
        NodeKind::Block { open, children } => {
            let close = match open {
                '(' => ')',
                '[' => ']',
                _ => '}',
            };
            write_group(*open, children, close, out);
        }
        NodeKind::TooDeep => out.push('…'),
    }
}

fn write_group(open: char, children: &[Node], close: char, out: &mut String) {
    out.push(open);
    for child in children {
        write_node(child, out);
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out.push(close);
}

fn write_token(token: &Token, out: &mut String) {
    match token {
        Token::Space | Token::Comment => space(out),
        Token::Ident(name) => out.push_str(&ident(name)),
        Token::At(name) => {
            out.push('@');
            out.push_str(&ident(name));
        }
        Token::Hash(name) => {
            out.push('#');
            // A hex colour may start with a digit: only other characters need escaping.
            if name.chars().all(is_name) {
                out.push_str(name);
            } else {
                out.push_str(&ident(name));
            }
        }
        Token::String(text) => out.push_str(&quoted(text)),
        Token::Url(address) => {
            out.push_str("url(");
            out.push_str(&quoted(address));
            out.push(')');
        }
        Token::Bad => out.push('…'),
        Token::Number { written, .. } => out.push_str(written),
        Token::Percentage { written } => {
            out.push_str(written);
            out.push('%');
        }
        Token::Dimension { written, unit, .. } => {
            out.push_str(written);
            out.push_str(&ident(unit));
        }
        Token::Delim(c) => {
            // Never let two tokens spell the start or end of a comment.
            if (*c == '*' && out.ends_with('/')) || (*c == '/' && out.ends_with('*')) {
                out.push(' ');
            }
            out.push(*c);
        }
        Token::Colon => out.push(':'),
        Token::Semicolon => out.push(';'),
        Token::Comma => out.push(','),
        Token::Function(name) => {
            out.push_str(&ident(name));
            out.push('(');
        }
        Token::Open(c) | Token::Close(c) => out.push(*c),
    }
}
