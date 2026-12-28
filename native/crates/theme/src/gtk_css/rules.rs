//! Walks a stylesheet's rules and declarations, writing what GTK can take and noting what it
//! cannot.

use super::property::{self, Rewrite};
use super::selector::{self, Selector, Why};
use super::syntax::{self, Node, NodeKind, Token};
use super::value::{self, Context};
use super::{Origin, Translation};

/// How the variables for shadows begin.
const SHADOWS: &str = "snowdrop-shadow-";

/// How deep rules may nest, and how many selectors one nested rule may stand for.
const MAX_NESTING: usize = 8;
const MAX_NESTED_SELECTORS: usize = 256;

struct Declaration {
    property: String,
    value: String,
}

/// The selectors of a rule, by the sheet it goes to (see [`Translation::elements`]).
#[derive(Default)]
struct Written {
    inside: Vec<String>,
    anywhere: Vec<String>,
}

/// What a `{ }` block holds.
enum Item<'a> {
    Declaration(&'a [Node]),
    Rule(&'a [Node], &'a [Node]),
    At(&'a str, usize, &'a [Node], Option<&'a [Node]>),
}

fn block(node: &Node) -> Option<&[Node]> {
    match &node.kind {
        NodeKind::Block {
            open: '{',
            children,
        } => Some(children),
        _ => None,
    }
}

/// Splits at top-level `;` and `{ }`.
fn items(nodes: &[Node]) -> Vec<Item<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < nodes.len() {
        let node = &nodes[at];
        if node.is_blank() || node.is(&Token::Semicolon) {
            at += 1;
            continue;
        }
        let at_name = match &node.kind {
            NodeKind::Token(Token::At(name)) => Some(name.as_str()),
            _ => None,
        };
        // A custom property's value may hold braces; a rule's prelude ends at them.
        let custom =
            matches!(&node.kind, NodeKind::Token(Token::Ident(name)) if name.starts_with("--"));
        let end = nodes[at..]
            .iter()
            .position(|n| n.is(&Token::Semicolon) || (!custom && block(n).is_some()))
            .map_or(nodes.len(), |i| at + i);
        let head = &nodes[at..end];
        let body = nodes.get(end).and_then(block);
        out.push(match (at_name, body) {
            (Some(name), body) => Item::At(name, node.line, &head[1..], body),
            (None, Some(body)) => Item::Rule(head, body),
            (None, None) => Item::Declaration(head),
        });
        at = end + 1;
    }
    out
}

pub(super) struct Walker<'a> {
    pub out: &'a mut Translation,
    pub origin: Origin,
    pub context: Context,
}

impl Walker<'_> {
    fn report(&mut self, line: usize, what: &str, why: impl Into<Why>) {
        let mut what: String = what.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some((at, _)) = what.char_indices().nth(120) {
            what.truncate(at);
            what.push('…');
        }
        self.out.report(self.origin, line, what, why.into());
    }

    pub(super) fn stylesheet(&mut self, nodes: &[Node]) {
        for item in items(nodes) {
            match item {
                Item::Rule(prelude, body) => self.style_rule(prelude, body, None, 0),
                Item::At(name, line, prelude, body) => self.at_rule(name, line, prelude, body),
                Item::Declaration(head) => {
                    let line = head.first().map_or(0, |n| n.line);
                    self.report(line, &syntax::write(head), "it is not inside a rule");
                }
            }
        }
    }

    fn selectors(&mut self, prelude: &[Node], parents: Option<&[Selector]>) -> Vec<Selector> {
        let mut out = Vec::new();
        for part in selector::split_list(prelude) {
            let line = part.iter().find(|n| !n.is_blank()).map_or(0, |n| n.line);
            match selector::translate(part) {
                Err(why) => self.report(line, &syntax::write(part), why),
                Ok(own) => match parents {
                    None => out.extend(own),
                    Some(parents)
                        if out.len() + own.len() * parents.len() > MAX_NESTED_SELECTORS =>
                    {
                        let why = "it stands for too many selectors at once";
                        self.report(line, &syntax::write(part), why);
                    }
                    Some(parents) => {
                        let inside = own.iter().flat_map(|s| parents.iter().map(|p| s.within(p)));
                        out.extend(inside);
                    }
                },
            }
        }
        out
    }

    fn style_rule(
        &mut self,
        prelude: &[Node],
        body: &[Node],
        parents: Option<&[Selector]>,
        depth: usize,
    ) {
        if depth > MAX_NESTING {
            let line = prelude.first().map_or(0, |n| n.line);
            self.report(line, &syntax::write(prelude), "rules nest too deeply");
            return;
        }
        let selectors = self.selectors(prelude, parents);
        if selectors.is_empty() {
            return;
        }
        let (inside, anywhere): (Vec<_>, Vec<_>) =
            selectors.iter().partition(|s| s.names_only_elements());
        let written = Written {
            inside: inside.into_iter().map(Selector::written_inside).collect(),
            anywhere: anywhere.into_iter().map(Selector::written).collect(),
        };
        // A nested rule splits its parent's declarations; keep them in the order written.
        let mut declarations = Vec::new();
        for item in items(body) {
            match item {
                Item::Declaration(head) => self.declaration(head, &mut declarations),
                Item::Rule(prelude, body) => {
                    self.emit(&written, &mut declarations);
                    self.style_rule(prelude, body, Some(&selectors), depth + 1);
                }
                Item::At(name, line, ..) => {
                    let what = format!("@{name}");
                    self.report(line, &what, "GTK cannot nest this inside a rule");
                }
            }
        }
        self.emit(&written, &mut declarations);
    }

    fn emit(&mut self, selectors: &Written, declarations: &mut Vec<Declaration>) {
        let declarations = std::mem::take(declarations);
        if declarations.is_empty() {
            return;
        }
        for (selectors, inside) in [(&selectors.inside, true), (&selectors.anywhere, false)] {
            if !selectors.is_empty() {
                let of_rule = declarations
                    .iter()
                    .map(|d| (d.property.as_str(), d.value.as_str()));
                let selector = selectors.join(", ");
                self.out.rule(&selector, inside, of_rule);
            }
        }
    }

    fn declaration(&mut self, head: &[Node], out: &mut Vec<Declaration>) {
        let line = head.first().map_or(0, |n| n.line);
        if let Err(why) = self.try_declaration(line, head, out) {
            self.report(line, &syntax::write(head), why);
        }
    }

    fn try_declaration(
        &mut self,
        line: usize,
        head: &[Node],
        out: &mut Vec<Declaration>,
    ) -> Result<(), Why> {
        let unreadable = || "GTK cannot read this line".to_owned();
        let Some(NodeKind::Token(Token::Ident(name))) = head.first().map(|n| &n.kind) else {
            return Err(unreadable());
        };
        let colon = head
            .iter()
            .position(|n| n.is(&Token::Colon))
            .ok_or_else(unreadable)?;
        if head[1..colon].iter().any(|n| !n.is_blank()) {
            return Err(unreadable());
        }
        let mut value = trim(&head[colon + 1..]);
        if let Some(rest) = without_important(value) {
            value = rest;
            self.report(
                line,
                &syntax::write(head),
                "GTK has no !important: the line is kept without it",
            );
        }
        if let Some(custom) = name.strip_prefix("--") {
            let written = if custom.starts_with(SHADOWS) {
                value::rewrite_shadows(value, self.context)?
            } else {
                value::rewrite(value, self.context)?
            };
            out.push(Declaration {
                property: format!("--{}", syntax::ident(custom)),
                value: written,
            });
            return Ok(());
        }
        let name = name.to_ascii_lowercase();
        let rewrite = property::rewrite(&name)?;
        if value.is_empty() {
            return Err("it has no value".to_owned());
        }
        let context = self.context;
        let whole = || value::rewrite(value, context);
        let mut add = |property: String, value: String| {
            out.push(Declaration { property, value });
        };
        match rewrite {
            Rewrite::Same => add(name, whole()?),
            Rewrite::Shadows => add(name, value::rewrite_shadows(value, context)?),
            Rewrite::Corners(property) => {
                add(property, value::rewrite_corners(value, context)?);
            }
            Rewrite::Named(property) => add(property, whole()?),
            Rewrite::Both(first, second) => {
                let value = whole()?;
                add(first, value.clone());
                add(second, value);
            }
            Rewrite::Pair(first, second) => {
                let (a, b) = pair(value, context)?;
                add(first, a);
                add(second, b);
            }
            Rewrite::Gap => {
                let (row, column) = pair(value, context)?;
                add("border-spacing".to_owned(), format!("{column} {row}"));
            }
            Rewrite::LineHeight => {
                let whole = whole()?;
                let height = if value::is_plain_number(value) {
                    format!("calc({whole} * 1em)")
                } else {
                    whole
                };
                add("--line-height".to_owned(), height);
            }
            Rewrite::Spacing { row } => {
                let gap = whole()?;
                let value = if row {
                    format!("0 {gap}")
                } else {
                    format!("{gap} 0")
                };
                add("border-spacing".to_owned(), value);
            }
        }
        Ok(())
    }

    fn at_rule(&mut self, name: &str, line: usize, prelude: &[Node], body: Option<&[Node]>) {
        let what = format!("@{name} {}", syntax::write(prelude));
        let why = match (name.to_ascii_lowercase().as_str(), body) {
            ("keyframes", Some(body)) => return self.keyframes(line, prelude, body),
            ("import", _) => value::NO_FETCH,
            ("font-face", _) => "GTK cannot add fonts from CSS",
            ("media" | "container", _) => "GTK has no such queries; the rules inside are left out",
            ("supports", _) => "GTK has no @supports; the rules inside are left out",
            ("layer", _) => "GTK has no cascade layers; the rules inside are left out",
            _ => "GTK does not have this rule",
        };
        self.report(line, &what, why);
    }

    fn keyframes(&mut self, line: usize, prelude: &[Node], body: &[Node]) {
        let name: Vec<&Node> = prelude.iter().filter(|n| !n.is_blank()).collect();
        let [NodeKind::Token(Token::Ident(name) | Token::String(name))] =
            name.iter().map(|n| &n.kind).collect::<Vec<_>>()[..]
        else {
            self.report(line, "@keyframes", "it has no name");
            return;
        };
        let mut frames = Vec::new();
        for item in items(body) {
            let Item::Rule(prelude, body) = item else {
                self.report(line, "@keyframes", "something in it is not a frame");
                continue;
            };
            let at = syntax::write(prelude);
            let is_frame = |part: &str| {
                let part = part.trim();
                matches!(part, "from" | "to")
                    || part
                        .strip_suffix('%')
                        .is_some_and(|n| n.parse::<f64>().is_ok())
            };
            let line = prelude.first().map_or(line, |n| n.line);
            if !at.split(',').all(is_frame) {
                self.report(line, &at, "it is not a point of an animation");
                continue;
            }
            let mut declarations = Vec::new();
            for item in items(body) {
                if let Item::Declaration(head) = item {
                    self.declaration(head, &mut declarations);
                }
            }
            frames.push((at, declarations));
        }
        let open = format!("@keyframes {} {{", syntax::ident(name));
        self.out.line(&open);
        for (at, mut declarations) in frames {
            let at = Written {
                anywhere: vec![at],
                ..Written::default()
            };
            self.emit(&at, &mut declarations);
        }
        self.out.line("}");
    }
}

fn trim(nodes: &[Node]) -> &[Node] {
    let start = nodes.iter().position(|n| !n.is_blank());
    let end = nodes.iter().rposition(|n| !n.is_blank());
    match (start, end) {
        (Some(start), Some(end)) => &nodes[start..=end],
        _ => &[],
    }
}

/// The value without a closing `!important`, if it had one.
fn without_important(value: &[Node]) -> Option<&[Node]> {
    let (last, rest) = value.split_last()?;
    let NodeKind::Token(Token::Ident(word)) = &last.kind else {
        return None;
    };
    let rest = trim(rest);
    let (bang, rest) = rest.split_last()?;
    (word.eq_ignore_ascii_case("important") && bang.is(&Token::Delim('!'))).then(|| trim(rest))
}

/// One or two values: the second is the first again when there is one.
fn pair(value: &[Node], context: Context) -> Result<(String, String), Why> {
    match value::words(value)[..] {
        [one] => {
            let one = value::rewrite(one, context)?;
            Ok((one.clone(), one))
        }
        [first, second] => Ok((
            value::rewrite(first, context)?,
            value::rewrite(second, context)?,
        )),
        _ => Err("it needs one or two values".to_owned()),
    }
}
