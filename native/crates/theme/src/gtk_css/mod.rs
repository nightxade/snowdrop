//! A resolved appearance as a stylesheet for GTK 4.16 or later, and web CSS (Custom CSS, theme
//! CSS) translated for it.
//!
//! What the widgets must carry for the selectors to match:
//! - `[data-snowdrop='message']` is the class `sd-message` ([`hook_class`]);
//! - `[data-mention]` is the class `data-mention`, and `[data-status='read']` is
//!   `data-status-read`; a widget with a valued attribute carries both `data-status` and
//!   `data-status-read` ([`attribute_class`]);
//! - `<html>`, `<body>` and `:root` are the top-level window, which carries [`window_classes`].
//!
//! `global.css`'s own look (fonts and colours of the window, the focus ring, links) is the
//! interface's to write, and so is stopping animations when motion is reduced
//! (`gtk-enable-animations`).
//!
//! GTK has no page zoom, so absolute lengths are multiplied by it here. Whatever GTK cannot do is
//! left out and listed in [`Translation::problems`]. Nothing in the output loads anything but
//! `data:` addresses.

mod property;
mod rules;
mod selector;
mod syntax;
mod value;

use crate::engine::{Appearance, ReducedMotion};
use crate::tokens::{Token, TokenMap};
use crate::values::{TokenKind, token_kind};
use crate::zoom::effective_zoom;
use value::{Author, Context};

/// The rules of `global.css` that belong to settings of the Appearance page.
const APPEARANCE_RULES: &str = "
:root[data-saturation-adjusted] body { filter: saturate(var(--snowdrop-saturation)); }
:root[data-focus='strong'] :focus-visible {
  outline: 3px solid var(--snowdrop-text-strong);
  outline-offset: 2px;
  box-shadow: 0 0 0 5px var(--snowdrop-bg-floating);
}
:root[data-targets='large'] [data-snowdrop='conversation-row'] [data-conversation-id],
:root[data-targets='large'] [data-snowdrop='member-row'] { min-height: 44px; }
:root[data-targets='large'] [data-icon-button] { min-width: 36px; min-height: 36px; }
";

/// A plain number is a multiple of the font's size on the web and of the font's own line in GTK, a
/// third more. So it is written as a length, in a property of our own that every widget inherits
/// and works out for its own size.
const LINE_HEIGHTS: [&str; 3] = [
    ":root, :root * {",
    "  line-height: var(--line-height, normal);",
    "}",
];

/// Where a piece of CSS came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Snowdrop's own tokens and rules.
    Base,
    Theme,
    Plugins,
    Custom,
}

/// Something left out, for Settings to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub origin: Origin,
    /// The line of that CSS, from 1; 0 for a token value, which has none.
    pub line: usize,
    pub what: String,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Translation {
    pub css: String,
    /// The rules that name only elements (`*`, `button`), kept to what is in the window: its title
    /// bar belongs to the desktop, as around a page. That takes a class more than they were written
    /// with, so this sheet goes below [`Translation::css`], where every rule outranks them.
    pub elements: String,
    pub problems: Vec<Problem>,
}

impl Translation {
    /// A rule for [`Translation::css`], or for [`Translation::elements`] if `inside`.
    fn rule<'a>(
        &mut self,
        selector: &str,
        inside: bool,
        declarations: impl Iterator<Item = (&'a str, &'a str)>,
    ) {
        let sheet = if inside {
            &mut self.elements
        } else {
            &mut self.css
        };
        sheet.push_str(selector);
        sheet.push_str(" {\n");
        for (property, value) in declarations {
            sheet.extend(["  ", property, ": ", value, ";\n"]);
        }
        sheet.push_str("}\n");
    }

    fn line(&mut self, text: &str) {
        self.css.push_str(text);
        self.css.push('\n');
    }

    fn report(&mut self, origin: Origin, line: usize, what: String, why: String) {
        let problem = Problem {
            origin,
            line,
            what,
            why,
        };
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    fn append(&mut self, css: &str, origin: Origin, context: Context) {
        let nodes = syntax::parse(css);
        rules::Walker {
            out: self,
            origin,
            context,
        }
        .stylesheet(&nodes);
    }

    /// A rule that sets tokens.
    fn tokens<'a>(
        &mut self,
        selector: &str,
        origin: Origin,
        author: Author,
        zoom: f64,
        tokens: impl Iterator<Item = (Token, &'a str)>,
    ) {
        let context = Context { zoom, author };
        self.line(&format!("{selector} {{"));
        for (token, value) in tokens {
            match token_value(token, value, context) {
                Ok(value) => {
                    let line = format!("  {}: {value};", token.css_var());
                    self.line(&line);
                }
                Err(why) => {
                    let what = format!("{}: {value}", token.css_var());
                    self.report(origin, 0, what, why);
                }
            }
        }
        self.line("}");
    }
}

/// A token's value for GTK. It must stay one value: a brace or a `;` would end its declaration.
fn token_value(token: Token, value: &str, context: Context) -> Result<String, String> {
    let (kind, value) = (token_kind(token), syntax::parse(value));
    let written = match kind {
        TokenKind::Shadow => value::rewrite_shadows(&value, context)?,
        _ => value::rewrite(&value, context)?,
    };
    let colour = kind == TokenKind::Color;
    if written.is_empty() || (colour && value::is_unknown_colour_name(&written)) {
        return Err("it is not a value GTK knows".to_owned());
    }
    Ok(written)
}

/// A stylesheet that is GTK's already, with its lengths in px multiplied by the page's scale.
pub fn zoomed(css: &str, zoom: f64) -> String {
    let mut out = String::with_capacity(css.len());
    let mut pieces = css.split("px").peekable();
    while let Some(piece) = pieces.next() {
        if pieces.peek().is_none() {
            out.push_str(piece);
            break;
        }
        let is_part = |c: char| c.is_ascii_digit() || c == '.';
        let words = piece.trim_end_matches(is_part);
        out.push_str(words);
        match piece[words.len()..].parse::<f64>() {
            Ok(length) => out.push_str(&value::number(length * zoom)),
            Err(_) => out.push_str(&piece[words.len()..]),
        }
        out.push_str("px");
    }
    out
}

/// Translates a person's web stylesheet; `zoom` is the page's scale ([`effective_zoom`] of the
/// setting).
pub fn translate(css: &str, origin: Origin, zoom: f64) -> Translation {
    let mut out = Translation::default();
    let author = Author::Person;
    out.append(css, origin, Context { zoom, author });
    out
}

/// The whole stylesheet of an appearance. `look` is what the widgets look like under any theme;
/// `os_reduced_motion` is what the desktop asks for.
pub fn stylesheet(appearance: &Appearance, look: &str, os_reduced_motion: bool) -> Translation {
    let zoom = effective_zoom(appearance.zoom);
    let ours = Context {
        zoom,
        author: Author::Snowdrop,
    };
    let person = Context {
        zoom,
        author: Author::Person,
    };
    let mut out = Translation::default();
    let base = Origin::Base;

    let defaults = Token::ALL.iter().map(|&t| (t, t.default_value()));
    out.tokens(":root", base, Author::Snowdrop, zoom, defaults);
    let tui = Token::ALL.iter().filter_map(|&t| Some((t, t.tui_value()?)));
    out.tokens(":root.data-shell-tui", base, Author::Snowdrop, zoom, tui);
    let stopped: TokenMap = [
        Token::DurationFast,
        Token::DurationBase,
        Token::DurationSlow,
    ]
    .into_iter()
    .map(|t| (t, "0ms"))
    .collect();
    let mut still = vec![":root.data-reduced-motion-on"];
    if os_reduced_motion && appearance.reduced_motion != ReducedMotion::Off {
        still.push(":root:not(.data-reduced-motion-off)");
    }
    out.tokens(
        &still.join(", "),
        base,
        Author::Snowdrop,
        zoom,
        stopped.iter(),
    );
    for line in LINE_HEIGHTS {
        out.line(line);
    }
    out.append(look, base, ours);
    out.append(APPEARANCE_RULES, base, ours);

    let theme = appearance.theme_tokens();
    out.tokens(":root", Origin::Theme, Author::Person, zoom, theme.iter());
    // A built-in theme's CSS is Snowdrop's own.
    out.append(&appearance.theme().css, Origin::Theme, person);
    out.append(&appearance.plugin_css, Origin::Plugins, person);
    out.append(&appearance.custom_css, Origin::Custom, person);
    out
}

/// The classes the top-level window carries for this appearance.
pub fn window_classes(appearance: &Appearance) -> Vec<String> {
    appearance
        .attributes()
        .into_iter()
        .flat_map(|(name, value)| {
            let plain = attribute_class(name, None);
            let valued = (!value.is_empty()).then(|| attribute_class(name, Some(&value)));
            std::iter::once(plain).chain(valued)
        })
        .collect()
}

/// The widget class of a style hook.
pub fn hook_class(hook: &str) -> String {
    selector::attribute_class("data-snowdrop", Some(hook))
}

/// The widget class that `[name]` or `[name='value']` matches.
pub fn attribute_class(name: &str, value: Option<&str>) -> String {
    selector::attribute_class(name, value)
}
