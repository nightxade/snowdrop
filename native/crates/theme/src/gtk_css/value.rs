//! Values: nothing may fetch, lengths are scaled by the zoom, and units and functions GTK does not
//! have are refused.

use super::selector::Why;
use super::syntax::{Node, NodeKind, Token, ident, quoted, write};

/// What `rem` stands for in the web app: it leaves the root font size alone.
const ROOT_FONT_PX: f64 = 16.0;
/// The width of a character of the monospace font, in `em`: what `ch` is in the TUI shell.
const MONO_ADVANCE_EM: f64 = 0.6;

pub(super) const NO_FETCH: &str = "CSS may not load anything from a file or the network";

/// Whose CSS it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Author {
    /// Snowdrop's own sheets, where `ch` is known to mean the monospace font's.
    Snowdrop,
    Person,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Context {
    /// The page zoom: GTK has none, so every absolute length is multiplied by it.
    pub zoom: f64,
    pub author: Author,
}

const FUNCTIONS: [&str; 46] = [
    "abs",
    "blur",
    "brightness",
    "calc",
    "clamp",
    "color",
    "color-mix",
    "conic-gradient",
    "contrast",
    "cubic-bezier",
    "drop-shadow",
    "grayscale",
    "hsl",
    "hsla",
    "hue-rotate",
    "hwb",
    "invert",
    "linear-gradient",
    "matrix",
    "matrix3d",
    "max",
    "min",
    "oklab",
    "oklch",
    "opacity",
    "perspective",
    "radial-gradient",
    "repeating-linear-gradient",
    "repeating-radial-gradient",
    "rgb",
    "rgba",
    "rotate",
    "rotate3d",
    "saturate",
    "scale",
    "scale3d",
    "sepia",
    "skew",
    "skewx",
    "skewy",
    "steps",
    "translate",
    "translate3d",
    "translatex",
    "translatey",
    "var",
];

/// Functions that read a file, an address or the icon theme.
fn fetches(name: &str) -> bool {
    matches!(
        name,
        "url" | "src" | "image" | "image-set" | "cross-fade" | "element" | "paint"
    ) || name.starts_with("-gtk-")
        || name.ends_with("-image-set")
        || name.ends_with("-cross-fade")
        || name.ends_with("-element")
}

/// `url(…)` of an inline address. Nothing may come before `data:`, not even a space, or GTK takes
/// the whole for a file's name.
fn inline_url(address: &str) -> Result<String, Why> {
    match address.split_at_checked(5) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("data:") => {
            Ok(format!("url({})", quoted(&format!("data:{rest}"))))
        }
        _ => Err(NO_FETCH.to_owned()),
    }
}

/// Four decimals are far below a pixel, and keep `13px * 0.9` from printing its noise.
pub(super) fn number(value: f64) -> String {
    let rounded = (value * 10_000.0).round() / 10_000.0;
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}

fn dimension(value: f64, written: &str, unit: &str, context: Context) -> Result<String, Why> {
    let lower = unit.to_ascii_lowercase();
    let scaled = |value: f64, unit: &str| {
        // Zero stays as written; so does everything at 100% of the page.
        format!("{}{unit}", number(value * context.zoom))
    };
    // As written at 100% of the page, so that nothing is rounded for nothing.
    let unscaled = (context.zoom - 1.0).abs() < 1e-9;
    match lower.as_str() {
        "px" | "pt" | "pc" | "in" | "cm" | "mm" if unscaled => Ok(format!("{written}{lower}")),
        "px" | "pt" | "pc" | "in" | "cm" | "mm" => Ok(scaled(value, &lower)),
        "rem" => Ok(scaled(value * ROOT_FONT_PX, "px")),
        "em" | "ex" | "deg" | "rad" | "grad" | "turn" | "s" | "ms" => {
            Ok(format!("{written}{lower}"))
        }
        "ch" if context.author == Author::Snowdrop => {
            Ok(format!("{}em", number(value * MONO_ADVANCE_EM)))
        }
        _ => Err(format!("GTK has no \"{}\" unit", ident(unit))),
    }
}

fn function(name: &str, children: &[Node], context: Context) -> Result<String, Why> {
    let lower = name.to_ascii_lowercase();
    if lower == "url" {
        let mut inside = children.iter().filter(|n| !n.is_blank());
        return match (inside.next().map(|n| &n.kind), inside.next()) {
            (Some(NodeKind::Token(Token::String(address))), None) => inline_url(address),
            _ => Err(NO_FETCH.to_owned()),
        };
    }
    if fetches(&lower) {
        return Err(NO_FETCH.to_owned());
    }
    if !FUNCTIONS.contains(&lower.as_str()) {
        return Err(format!("GTK has no {}()", ident(&lower)));
    }
    let math = matches!(lower.as_str(), "calc" | "min" | "max" | "clamp" | "abs");
    let mut inner = join(children, context, math)?;
    // GTK wants both angles.
    if lower == "skew" && !children.iter().any(|n| n.is(&Token::Comma)) {
        inner.push_str(", 0deg");
    }
    Ok(format!("{lower}({inner})"))
}

fn token(token: &Token, context: Context) -> Result<String, Why> {
    let plain = |nodes: &Token| {
        write(&[Node {
            line: 0,
            kind: NodeKind::Token(nodes.clone()),
        }])
    };
    match token {
        Token::Url(address) => inline_url(address),
        Token::String(text) => Ok(plain(&Token::String(own_font(text).to_owned()))),
        Token::Dimension {
            value,
            written,
            unit,
        } => dimension(*value, written, unit, context),
        Token::Bad => Err("a string or address is cut short".to_owned()),
        Token::At(_) | Token::Semicolon | Token::Colon | Token::Open(_) | Token::Close(_) => {
            Err("GTK cannot read this value".to_owned())
        }
        other => Ok(plain(other)),
    }
}

/// The web build gives its own fonts names that are not in the files, which is where GTK looks.
fn own_font(name: &str) -> &str {
    match name {
        "Inter Variable" => "Inter",
        "JetBrains Mono Variable" => "JetBrains Mono",
        other => other,
    }
}

/// The value as GTK is to read it.
pub(super) fn rewrite(nodes: &[Node], context: Context) -> Result<String, Why> {
    join(nodes, context, false)
}

/// Shadows as GTK is to read them: it has the last one on top, the web the first. A variable stays
/// one of them, as its own value is turned round where it is set.
pub(super) fn rewrite_shadows(nodes: &[Node], context: Context) -> Result<String, Why> {
    let shadows = nodes.split(|node| node.is(&Token::Comma));
    let written: Result<Vec<_>, _> = shadows.rev().map(|one| rewrite(one, context)).collect();
    Ok(written?.join(", "))
}

/// The size of a corner. One that comes out below nothing is nothing on the web, while GTK draws it
/// inside out.
pub(super) fn rewrite_corners(nodes: &[Node], context: Context) -> Result<String, Why> {
    let sizes = nodes.iter().filter(|node| !node.is_blank()).map(|node| {
        let size = rewrite(std::slice::from_ref(node), context)?;
        Ok(match &node.kind {
            NodeKind::Function { name, .. } if name.eq_ignore_ascii_case("calc") => {
                format!("max(0px, {size})")
            }
            _ => size,
        })
    });
    Ok(sizes.collect::<Result<Vec<_>, Why>>()?.join(" "))
}

/// `math`: inside `calc()` and its like, where brackets group.
fn join(nodes: &[Node], context: Context, math: bool) -> Result<String, Why> {
    let mut out = String::new();
    // Whether the last thing was a `var()`: what follows must not be read as its arguments.
    let mut after_var = false;
    for node in nodes {
        let piece = match &node.kind {
            NodeKind::Token(Token::Space | Token::Comment) => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                after_var = false;
                continue;
            }
            // The only punctuation a value holds, and what sums are written with.
            NodeKind::Token(Token::Delim(c)) if !(*c == '/' || (math && "*+-".contains(*c))) => {
                return Err("GTK cannot read this value".to_owned());
            }
            NodeKind::Token(t) => token(t, context)?,
            NodeKind::Function { name, children } => function(name, children, context)?,
            NodeKind::Block {
                open: '(',
                children,
            } if math && !after_var => format!("({})", join(children, context, math)?),
            NodeKind::Block { .. } => return Err("GTK cannot read this value".to_owned()),
            NodeKind::TooDeep => return Err("it is nested too deeply".to_owned()),
        };
        after_var = piece.starts_with("var(");
        // Keep two pieces from being read as a comment.
        if (piece.starts_with('*') && out.ends_with('/'))
            || (piece.starts_with('/') && out.ends_with('*'))
        {
            out.push(' ');
        }
        out.push_str(&piece);
    }
    Ok(out.trim_end().to_owned())
}

/// Whether it is one number, or a variable, which is taken to hold one.
pub(super) fn is_plain_number(value: &[Node]) -> bool {
    match value {
        [only] => match &only.kind {
            NodeKind::Token(Token::Number { .. }) => true,
            NodeKind::Function { name, .. } => name.eq_ignore_ascii_case("var"),
            _ => false,
        },
        _ => false,
    }
}

/// Splits a value at its top-level spaces.
pub(super) fn words(nodes: &[Node]) -> Vec<&[Node]> {
    nodes
        .split(Node::is_blank)
        .filter(|word| !word.is_empty())
        .collect()
}

/// The colour names of CSS, which a colour token may be.
const COLOUR_NAMES: &str = "aliceblue antiquewhite aqua aquamarine azure beige bisque black \
    blanchedalmond blue blueviolet brown burlywood cadetblue chartreuse chocolate coral \
    cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen \
    darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon \
    darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink \
    deepskyblue dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro \
    ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory \
    khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan \
    lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen \
    lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen \
    magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen \
    mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream \
    mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid \
    palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum \
    powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown \
    seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen \
    steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen \
    transparent currentcolor";

/// A word that is no colour would only be noticed where it is used, and without a word to anyone.
pub(super) fn is_unknown_colour_name(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|c| c.is_ascii_alphabetic())
        && !COLOUR_NAMES
            .split_ascii_whitespace()
            .any(|name| name.eq_ignore_ascii_case(value))
}
