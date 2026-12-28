//! Web selectors to GTK ones. Attributes become classes, `<html>` and `<body>` the window, and
//! what needs an "or" inside one selector is written out as several.

use super::syntax::{Node, NodeKind, Token, ident, write};

/// The most selectors one selector may be written out as.
const MAX_ALTERNATIVES: usize = 64;

/// Why something is left out, in words for Settings.
pub(super) type Why = String;

const NO_ELEMENT: &str = "the native app has no such element";

/// The class a `data-` attribute becomes: `data-x`, or `data-x-value` when the value is asked for.
/// Hooks are `sd-<name>`.
pub(super) fn attribute_class(name: &str, value: Option<&str>) -> String {
    match (name, value) {
        ("data-snowdrop", Some(hook)) => format!("sd-{hook}"),
        ("data-snowdrop", None) => "sd".to_owned(),
        (name, Some(value)) if !value.is_empty() => format!("{name}-{value}"),
        (name, _) => name.to_owned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Combinator {
    Descendant,
    Child,
    Next,
    Following,
}

impl Combinator {
    const fn written(self) -> &'static str {
        match self {
            Self::Descendant => " ",
            Self::Child => " > ",
            Self::Next => " + ",
            Self::Following => " ~ ",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Compound {
    element: Option<String>,
    /// `:root`, `html` or `body`: the window.
    root: bool,
    /// Classes, ids and pseudo-classes, as GTK writes them.
    parts: Vec<String>,
}

impl Compound {
    fn written(&self) -> String {
        let mut out = self.element.clone().unwrap_or_default();
        if self.root {
            out.push_str(":root");
        }
        out.extend(self.parts.iter().map(String::as_str));
        if out.is_empty() {
            out.push('*');
        }
        out
    }

    fn merge(&mut self, other: &Self) {
        if self.element.is_none() {
            self.element.clone_from(&other.element);
        }
        self.root |= other.root;
        self.parts.extend(other.parts.iter().cloned());
    }
}

#[derive(Clone, Debug)]
pub(super) struct Selector {
    /// Each compound with what joins it to the one before (ignored for the first).
    steps: Vec<(Combinator, Compound)>,
    /// Starts with a combinator, as a nested rule may.
    leading: Option<Combinator>,
    /// `&` in the first compound.
    nests: bool,
}

impl Selector {
    pub(super) fn written(&self) -> String {
        let mut out = String::new();
        for (at, (combinator, compound)) in self.steps.iter().enumerate() {
            if at > 0 {
                out.push_str(combinator.written());
            }
            out.push_str(&compound.written());
        }
        out
    }

    /// Whether it has no class, id or state, and is not about the window or what is beside its
    /// content: the title bar and tooltips.
    pub(super) fn names_only_elements(&self) -> bool {
        let is_of_page = |compound: &Compound| {
            let element = compound.element.as_deref();
            !compound.root
                && compound.parts.is_empty()
                && !element.is_some_and(|name| BESIDE_THE_PAGE.contains(&name))
        };
        self.steps.iter().all(|(_, compound)| is_of_page(compound))
    }

    /// The same for what is in the window's content only.
    pub(super) fn written_inside(&self) -> String {
        format!("{PAGE} {}", self.written())
    }

    /// The window is `html` and `body` at once: `html body .x` is `.x` inside one node.
    fn merge_roots(&mut self) {
        let mut at = 1;
        while at < self.steps.len() {
            let joined = matches!(self.steps[at].0, Combinator::Descendant | Combinator::Child);
            if joined && self.steps[at - 1].1.root && self.steps[at].1.root {
                let (_, compound) = self.steps.remove(at);
                self.steps[at - 1].1.merge(&compound);
            } else {
                at += 1;
            }
        }
    }

    /// This selector inside a rule for `parent`.
    pub(super) fn within(&self, parent: &Selector) -> Selector {
        let mut out = parent.clone();
        let mut own = self.steps.iter();
        if self.nests {
            if let (Some((_, first)), Some((_, last))) = (own.next(), out.steps.last_mut()) {
                last.merge(first);
            }
        } else if let Some((_, first)) = own.next() {
            let joined = self.leading.unwrap_or(Combinator::Descendant);
            out.steps.push((joined, first.clone()));
        }
        out.steps.extend(own.cloned());
        out.merge_roots();
        out
    }
}

/// Splits at top-level commas.
pub(super) fn split_list(nodes: &[Node]) -> impl Iterator<Item = &[Node]> {
    nodes.split(|n| n.is(&Token::Comma))
}

fn trim(mut nodes: &[Node]) -> &[Node] {
    while nodes.first().is_some_and(Node::is_blank) {
        nodes = &nodes[1..];
    }
    while nodes.last().is_some_and(Node::is_blank) {
        nodes = &nodes[..nodes.len() - 1];
    }
    nodes
}

/// One selector of a list, as the GTK selectors that together match the same.
pub(super) fn translate(nodes: &[Node]) -> Result<Vec<Selector>, Why> {
    let mut reader = Reader {
        nodes: trim(nodes),
        at: 0,
    };
    if reader.nodes.is_empty() {
        return Err("a selector is missing".to_owned());
    }
    let leading = reader.combinator()?;
    let mut selectors = vec![Selector {
        steps: Vec::new(),
        leading,
        nests: false,
    }];
    let mut combinator = Combinator::Descendant;
    loop {
        let compound = reader.compound()?;
        if compound.nests {
            if !selectors.iter().all(|s| s.steps.is_empty()) {
                return Err("\"&\" is only read at the start of a nested selector".to_owned());
            }
            for selector in &mut selectors {
                selector.nests = true;
            }
        }
        selectors = cross(&selectors, &compound.alternatives, |selector, compound| {
            let mut selector = selector.clone();
            selector.steps.push((combinator, compound.clone()));
            selector
        })?;
        if let Some(child) = compound.child {
            for selector in &mut selectors {
                let element = Compound {
                    element: Some(child.to_owned()),
                    ..Compound::default()
                };
                selector.steps.push((Combinator::Descendant, element));
            }
        }
        match reader.combinator()? {
            Some(next) if reader.at < reader.nodes.len() => combinator = next,
            Some(_) => return Err("the selector ends in a combinator".to_owned()),
            None if reader.at < reader.nodes.len() => {
                return Err("GTK cannot read this selector".to_owned());
            }
            None => break,
        }
    }
    for selector in &mut selectors {
        selector.merge_roots();
    }
    Ok(selectors)
}

fn cross<A, B, C>(left: &[A], right: &[B], join: impl Fn(&A, &B) -> C) -> Result<Vec<C>, Why> {
    if left.len().saturating_mul(right.len()) > MAX_ALTERNATIVES {
        return Err("it stands for too many selectors at once".to_owned());
    }
    Ok(left
        .iter()
        .flat_map(|a| right.iter().map(|b| join(a, b)))
        .collect())
}

struct Parsed {
    alternatives: Vec<Compound>,
    /// A pseudo-element GTK draws as a child node.
    child: Option<&'static str>,
    nests: bool,
}

struct Reader<'a> {
    nodes: &'a [Node],
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<&'a NodeKind> {
        self.nodes.get(self.at).map(|n| &n.kind)
    }

    fn next(&mut self) -> Option<&'a NodeKind> {
        let node = self.peek();
        self.at += 1;
        node
    }

    /// The combinator here, if any, and the space around it.
    fn combinator(&mut self) -> Result<Option<Combinator>, Why> {
        let mut found = None;
        while let Some(NodeKind::Token(token)) = self.peek() {
            let combinator = match token {
                Token::Space => Combinator::Descendant,
                Token::Comment => {
                    self.at += 1;
                    continue;
                }
                Token::Delim('>') => Combinator::Child,
                Token::Delim('+') => Combinator::Next,
                Token::Delim('~') => Combinator::Following,
                _ => break,
            };
            match (found, combinator) {
                (None | Some(Combinator::Descendant), _) => found = Some(combinator),
                (Some(_), Combinator::Descendant) => {}
                _ => return Err("two combinators in a row".to_owned()),
            }
            self.at += 1;
        }
        Ok(found)
    }

    fn compound(&mut self) -> Result<Parsed, Why> {
        let mut out = Parsed {
            alternatives: vec![Compound::default()],
            child: None,
            nests: false,
        };
        let start = self.at;
        while let Some(node) = self.peek() {
            let first = self.at == start;
            match node {
                NodeKind::Token(Token::Space | Token::Comma | Token::Delim('>' | '+' | '~')) => {
                    break;
                }
                NodeKind::Token(Token::Comment) => self.at += 1,
                _ if out.child.is_some() => {
                    return Err("nothing can follow a part like this in GTK".to_owned());
                }
                NodeKind::Token(Token::Ident(name)) if first => {
                    self.at += 1;
                    element(&name.to_ascii_lowercase(), &mut out.alternatives)?;
                }
                NodeKind::Token(Token::Delim('*')) if first => self.at += 1,
                NodeKind::Token(Token::Delim('&')) => {
                    self.at += 1;
                    out.nests = true;
                }
                NodeKind::Token(Token::Delim('.')) => {
                    self.at += 1;
                    let Some(NodeKind::Token(Token::Ident(class))) = self.next() else {
                        return Err("a class name is missing after \".\"".to_owned());
                    };
                    add(&mut out.alternatives, &format!(".{}", ident(class)));
                }
                NodeKind::Token(Token::Hash(id)) => {
                    self.at += 1;
                    add(&mut out.alternatives, &format!("#{}", ident(id)));
                }
                NodeKind::Block {
                    open: '[',
                    children,
                } => {
                    self.at += 1;
                    add(&mut out.alternatives, &attribute(children)?);
                }
                NodeKind::Token(Token::Colon) => {
                    self.at += 1;
                    self.pseudo(&mut out)?;
                }
                _ => return Err("GTK cannot read this selector".to_owned()),
            }
        }
        if self.at == start {
            return Err("GTK cannot read this selector".to_owned());
        }
        Ok(out)
    }

    /// What follows a `:`.
    fn pseudo(&mut self, out: &mut Parsed) -> Result<(), Why> {
        match self.next() {
            Some(NodeKind::Token(Token::Colon)) => match self.next() {
                Some(NodeKind::Token(Token::Ident(name))) => pseudo_element(name, out),
                _ => Err("GTK has no such part of an element".to_owned()),
            },
            Some(NodeKind::Token(Token::Ident(name))) => pseudo_class(name, out),
            Some(NodeKind::Function { name, children }) => {
                pseudo_function(&name.to_ascii_lowercase(), children, &mut out.alternatives)
            }
            _ => Err("GTK cannot read this selector".to_owned()),
        }
    }
}

fn add(alternatives: &mut [Compound], part: &str) {
    for compound in alternatives {
        compound.parts.push(part.to_owned());
    }
}

/// All of the app but the title bar.
const PAGE: &str = ".sd-app";
const BESIDE_THE_PAGE: [&str; 3] = ["headerbar", "tooltip", "window"];

/// GTK's own node names and that of our icons, for CSS written for this app.
const GTK_NODES: [&str; 24] = [
    "box",
    "button",
    "check",
    "contents",
    "dropdown",
    "entry",
    "headerbar",
    "icon",
    "image",
    "label",
    "link",
    "listview",
    "placeholder",
    "popover",
    "radio",
    "row",
    "scrollbar",
    "selection",
    "separator",
    "slider",
    "switch",
    "textview",
    "tooltip",
    "window",
];

fn element(name: &str, alternatives: &mut [Compound]) -> Result<(), Why> {
    let node = match name {
        "html" | "body" => {
            for compound in alternatives {
                compound.root = true;
            }
            return Ok(());
        }
        "textarea" => "textview",
        "input" => "entry",
        "a" => "link",
        name if GTK_NODES.contains(&name) => name,
        _ => return Err(NO_ELEMENT.to_owned()),
    };
    for compound in alternatives {
        compound.element = Some(node.to_owned());
    }
    Ok(())
}

/// `[data-x]` or `[data-x=value]`, as a class selector.
fn attribute(children: &[Node]) -> Result<String, Why> {
    let parts: Vec<&NodeKind> = children
        .iter()
        .filter(|n| !n.is_blank())
        .map(|n| &n.kind)
        .collect();
    let Some(NodeKind::Token(Token::Ident(name))) = parts.first() else {
        return Err("GTK cannot read this attribute selector".to_owned());
    };
    let name = name.to_ascii_lowercase();
    if !name.starts_with("data-") {
        return Err(format!(
            "widgets have no \"{name}\" attribute; only data- attributes can be matched"
        ));
    }
    let value = match parts.get(1..) {
        Some([]) => None,
        Some(
            [
                NodeKind::Token(Token::Delim('=')),
                NodeKind::Token(Token::String(value) | Token::Ident(value)),
            ],
        ) => Some(value.as_str()),
        _ => {
            return Err(
                "GTK can only match a whole value, not its start, end or a part".to_owned(),
            );
        }
    };
    Ok(format!(".{}", ident(&attribute_class(&name, value))))
}

fn pseudo_element(name: &str, out: &mut Parsed) -> Result<(), Why> {
    match name.to_ascii_lowercase().as_str() {
        "selection" => out.child = Some("selection"),
        "placeholder" => out.child = Some("placeholder"),
        "before" | "after" => {
            return Err("GTK has no ::before or ::after: CSS cannot add content".to_owned());
        }
        name => return Err(format!("GTK has no ::{name}")),
    }
    Ok(())
}

const STATES: [&str; 13] = [
    "active",
    "backdrop",
    "checked",
    "disabled",
    "first-child",
    "focus",
    "focus-within",
    "hover",
    "indeterminate",
    "last-child",
    "only-child",
    "selected",
    "visited",
];

fn pseudo_class(name: &str, out: &mut Parsed) -> Result<(), Why> {
    match name.to_ascii_lowercase().as_str() {
        "root" => {
            for compound in &mut out.alternatives {
                compound.root = true;
            }
        }
        "enabled" => add(&mut out.alternatives, ":not(:disabled)"),
        // GTK also says it of everything around the widget with the focus.
        "focus-visible" => {
            add(&mut out.alternatives, ":focus");
            add(&mut out.alternatives, ":focus-visible");
        }
        "link" => add(&mut out.alternatives, ":link"),
        // The single-colon spelling of the old pseudo-elements.
        name @ ("before" | "after") => return pseudo_element(name, out),
        name if STATES.contains(&name) => add(&mut out.alternatives, &format!(":{name}")),
        name => return Err(format!("GTK has no :{name}")),
    }
    Ok(())
}

/// The compounds of `:is()`, `:where()` or `:not()`: each argument must be one compound.
fn arguments(children: &[Node]) -> Result<Vec<Compound>, Why> {
    let mut out = Vec::new();
    for argument in split_list(children) {
        for selector in translate(argument)? {
            match &selector.steps[..] {
                [(_, compound)] if selector.leading.is_none() && !selector.nests => {
                    out.push(compound.clone());
                }
                _ => return Err("GTK cannot test for surroundings inside this".to_owned()),
            }
        }
    }
    Ok(out)
}

/// The simple selectors of a compound, each of which `:not()` can take.
fn simple(compound: &Compound) -> Vec<String> {
    let root = compound.root.then(|| ":root".to_owned());
    compound
        .element
        .iter()
        .cloned()
        .chain(root)
        .chain(compound.parts.iter().cloned())
        .collect()
}

fn pseudo_function(
    name: &str,
    children: &[Node],
    alternatives: &mut Vec<Compound>,
) -> Result<(), Why> {
    match name {
        "is" | "where" | "-webkit-any" => {
            let choices = arguments(children)?;
            *alternatives = cross(alternatives, &choices, |compound, choice| {
                let mut compound = compound.clone();
                compound.merge(choice);
                compound
            })?;
        }
        "not" => {
            // Not (a and b) is (not a) or (not b).
            for argument in arguments(children)? {
                let choices = simple(&argument);
                if choices.is_empty() || choices.iter().any(|c| c.starts_with(":not(")) {
                    return Err("GTK cannot express this :not()".to_owned());
                }
                *alternatives = cross(alternatives, &choices, |compound, choice| {
                    let mut compound = compound.clone();
                    compound.parts.push(format!(":not({choice})"));
                    compound
                })?;
            }
        }
        "nth-child" | "nth-last-child" | "dir" | "drop" => {
            let written = write(children);
            let plain = written
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || " +-".contains(c));
            if !plain || written.split(' ').any(|word| word == "of") {
                return Err(format!("GTK cannot read this :{name}()"));
            }
            add(alternatives, &format!(":{name}({written})"));
        }
        name => return Err(format!("GTK has no :{name}()")),
    }
    Ok(())
}
