//! The built-in themes ported from popular palettes (Rosé Pine, Catppuccin, Gruvbox, Nord,
//! Everforest, Tokyo Night, Dracula and Kanagawa).
//!
//! Each [`Spec`] maps palette roles onto tokens. A value is then a palette colour as is, derived
//! from palette colours (tints, steps, mixes), or contrast-adjusted: a palette colour that fails
//! WCAG 4.5:1, moved along OKLCH lightness by the least amount that passes. [`PaletteMeta`] records
//! which is which.

mod data;
mod specs;

use std::sync::LazyLock;

use crate::builtin::{Theme, ThemeKind};
use crate::color::{
    Rgb, adjust_lightness, composite_over, contrast_ratio, parse_hex, relative_luminance,
    rgb_to_oklch, with_alpha,
};
use crate::tokens::{Token, TokenMap};
use data::Palette;

const MIN_CONTRAST: f64 = 4.5;
const AVATAR_COUNT: usize = 12;

/// How a role gets its colour from the palette.
#[derive(Clone, Copy)]
enum Paint {
    Of(&'static str),
    /// The first laid over the second at this opacity: a step between two surfaces.
    Mix(&'static str, &'static str, f64),
    /// Moved along OKLCH lightness.
    Lift(&'static str, f64),
}

struct Spec {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    family: &'static str,
    kind: ThemeKind,
    palette: Palette,
    rail: Paint,
    sidebar: Paint,
    chat: Paint,
    elevated: Paint,
    floating: Paint,
    input: Paint,
    text: Paint,
    /// Without one, `text` moved lighter (dark) or darker (light).
    strong: Option<Paint>,
    muted: Paint,
    faint: Paint,
    link: Paint,
    accent: Paint,
    danger: Paint,
    success: Paint,
    warning: Paint,
    info: Paint,
    spoiler: Paint,
    /// Palette accents in hue order; fewer than twelve are filled up with mixes of neighbours.
    avatars: &'static [&'static str],
}

impl Spec {
    fn named(&self, name: &str) -> &'static str {
        let found = self.palette.iter().find(|(key, _)| *key == name);
        found.map_or("", |(_, value)| value)
    }

    fn colour(&self, paint: Paint) -> String {
        match paint {
            Paint::Of(name) => self.named(name).to_owned(),
            Paint::Mix(a, b, t) => mix(self.named(a), self.named(b), t),
            Paint::Lift(name, delta) => adjust_lightness(self.named(name), delta),
        }
    }
}

/// A token moved off its palette colour to reach 4.5:1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adjustment {
    pub token: Token,
    pub from: String,
    pub to: String,
    /// The background it is held against, the hardest one.
    pub against: String,
}

/// How a palette theme's tokens relate to its palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteMeta {
    /// Every colour of the source palette.
    pub palette: Vec<String>,
    pub derived: Vec<Token>,
    pub adjusted: Vec<Adjustment>,
}

#[derive(Clone, Debug)]
pub struct PaletteTheme {
    pub theme: Theme,
    pub meta: PaletteMeta,
}

static BUILT: LazyLock<Vec<PaletteTheme>> =
    LazyLock::new(|| specs::SPECS.iter().map(build).collect());

/// The palette themes, in family order.
pub fn palette_themes() -> &'static [PaletteTheme] {
    &BUILT
}

fn mix(a: &str, b: &str, t: f64) -> String {
    composite_over(&with_alpha(a, t), b).unwrap_or_else(|| a.to_owned())
}

const BLACK: Rgb = Rgb {
    r: 0.0,
    g: 0.0,
    b: 0.0,
};

/// The worst contrast on any of the backgrounds, and which one that is.
fn hardest<'a>(colour: &str, backgrounds: &'a [String]) -> (f64, &'a str) {
    let mut worst = (
        f64::INFINITY,
        backgrounds.first().map_or("", String::as_str),
    );
    for background in backgrounds {
        let ratio = contrast_ratio(colour, background);
        if ratio < worst.0 {
            worst = (ratio, background);
        }
    }
    worst
}

fn passes(colour: &str, backgrounds: &[String]) -> bool {
    hardest(colour, backgrounds).0 >= MIN_CONTRAST
}

/// Which way lightness moves to get away from the backgrounds.
#[derive(Clone, Copy)]
enum Away {
    Lighter,
    Darker,
}

/// Moves `colour` by the fewest steps of 0.005 that reach 4.5:1 on every background.
fn fit_away(colour: &str, backgrounds: &[String], away: Away) -> String {
    if passes(colour, backgrounds) {
        return colour.to_owned();
    }
    let (sign, end) = match away {
        Away::Lighter => (1.0, "#ffffff"),
        Away::Darker => (-1.0, "#000000"),
    };
    (1..=200)
        .map(|step| adjust_lightness(colour, sign * 0.005 * f64::from(step)))
        .find(|next| passes(next, backgrounds))
        .unwrap_or_else(|| end.to_owned())
}

/// The candidate that reads best on the worst of the backgrounds.
fn best_on(backgrounds: &[String], candidates: &[String]) -> String {
    let mut best = (-1.0, candidates.first().map_or("", String::as_str));
    for candidate in candidates {
        let (ratio, _) = hardest(candidate, backgrounds);
        if ratio > best.0 {
            best = (ratio, candidate);
        }
    }
    best.1.to_owned()
}

#[derive(Default)]
struct Builder {
    tokens: TokenMap,
    adjusted: Vec<Adjustment>,
}

impl Builder {
    fn set(&mut self, token: Token, value: impl Into<String>) {
        self.tokens.set(token, value);
    }

    fn value(&self, token: Token) -> String {
        self.tokens.get_or_default(token).to_owned()
    }

    fn record(&mut self, token: Token, from: String, to: &str, against: &str) {
        self.adjusted.push(Adjustment {
            token,
            from,
            to: to.to_owned(),
            against: against.to_owned(),
        });
    }

    /// Sets `token` to `base`, moved until it can be read on every background.
    fn fit(&mut self, token: Token, base: &str, backgrounds: &[String], away: Away) {
        let to = fit_away(base, backgrounds, away);
        let base = base.to_lowercase();
        if to != base {
            let against = hardest(&to, backgrounds).1.to_owned();
            self.record(token, base, &to, &against);
        }
        self.set(token, to);
    }
}

fn build(spec: &Spec) -> PaletteTheme {
    let dark = spec.kind == ThemeKind::Dark;
    let away = if dark { Away::Lighter } else { Away::Darker };
    let mut b = Builder::default();
    let readable = surfaces(spec, &mut b);
    text_scale(spec, &mut b, &readable, away);
    accent_family(spec, &mut b, away);
    status_colours(spec, &mut b, &readable, away);
    filled(spec, &mut b);
    if !dark {
        light_shadows(spec, &mut b);
    }
    finish(spec, b)
}

/// Sets the surfaces and the tints painted over them; returns every opaque colour text sits on.
fn surfaces(spec: &Spec, b: &mut Builder) -> Vec<String> {
    let dark = spec.kind == ThemeKind::Dark;
    let list = [
        (Token::BgRail, spec.rail),
        (Token::BgSidebar, spec.sidebar),
        (Token::BgChat, spec.chat),
        (Token::BgElevated, spec.elevated),
        (Token::BgFloating, spec.floating),
        (Token::BgInput, spec.input),
    ]
    .map(|(token, paint)| (token, spec.colour(paint)));
    for (token, colour) in &list {
        b.set(*token, colour.clone());
    }
    let text = spec.colour(spec.text);
    let pick = |d, l| if dark { d } else { l };
    let hover = with_alpha(&text, 0.05);
    let selected = with_alpha(&text, pick(0.12, 0.1));
    b.set(Token::BgHover, hover.clone());
    b.set(Token::BgActive, with_alpha(&text, pick(0.09, 0.08)));
    b.set(Token::BgSelected, selected.clone());
    let rail = &list[0].1;
    let overlay = if dark {
        with_alpha(rail, 0.72)
    } else {
        with_alpha(&text, 0.45)
    };
    b.set(Token::BgOverlay, overlay);
    b.set(Token::Border, with_alpha(&text, pick(0.08, 0.1)));
    b.set(Token::BorderStrong, with_alpha(&text, pick(0.16, 0.18)));
    b.set(Token::CodeBg, list[usize::from(!dark)].1.clone());
    b.set(Token::SpoilerBg, spec.colour(spec.spoiler));

    let mut out: Vec<String> = Vec::new();
    let mut add = |colour: String| {
        if !out.contains(&colour) {
            out.push(colour);
        }
    };
    for (_, colour) in &list {
        add(colour.clone());
    }
    add(b.value(Token::CodeBg));
    // Chat before sidebar: which of two equally hard backgrounds is recorded depends on the order.
    for at in [2, 1, 3, 4] {
        let (token, colour) = &list[at];
        let tints: &[&String] = match token {
            Token::BgChat | Token::BgSidebar => &[&hover, &selected],
            _ => &[&hover],
        };
        for tint in tints {
            if let Some(mixed) = composite_over(tint, colour) {
                add(mixed);
            }
        }
    }
    out
}

fn text_scale(spec: &Spec, b: &mut Builder, readable: &[String], away: Away) {
    let dark = spec.kind == ThemeKind::Dark;
    b.fit(Token::Text, &spec.colour(spec.text), readable, away);
    let strong = spec.strong.map_or_else(
        || adjust_lightness(&b.value(Token::Text), if dark { 0.06 } else { -0.08 }),
        |paint| spec.colour(paint),
    );
    b.fit(Token::TextStrong, &strong, readable, away);
    b.fit(Token::TextMuted, &spec.colour(spec.muted), readable, away);
    b.fit(Token::TextFaint, &spec.colour(spec.faint), readable, away);
    lead_faint(spec, b, readable, away);
    b.fit(Token::TextLink, &spec.colour(spec.link), readable, away);
}

/// The contrast fit can squeeze muted and faint together: muted moves toward the text colour until
/// it clearly leads faint on the chat surface, never past the text itself.
fn lead_faint(spec: &Spec, b: &mut Builder, readable: &[String], away: Away) {
    let chat = b.value(Token::BgChat);
    let on_chat = |colour: &str| contrast_ratio(colour, &chat);
    let sign = match away {
        Away::Lighter => 1.0,
        Away::Darker => -1.0,
    };
    let start = b.value(Token::TextMuted);
    let mut muted = start.clone();
    for _ in 0..40 {
        if on_chat(&muted) >= on_chat(&b.value(Token::TextFaint)) + 0.6 {
            break;
        }
        let next = adjust_lightness(&muted, sign * 0.005);
        if on_chat(&next) > on_chat(&b.value(Token::Text)) - 0.3 {
            break;
        }
        muted = next;
    }
    if muted == start {
        return;
    }
    let at = b.adjusted.iter().position(|a| a.token == Token::TextMuted);
    let record = Adjustment {
        token: Token::TextMuted,
        from: at.map_or_else(|| spec.colour(spec.muted), |i| b.adjusted[i].from.clone()),
        to: muted.clone(),
        against: hardest(&muted, readable).1.to_owned(),
    };
    match at {
        Some(i) => b.adjusted[i] = record,
        None => b.adjusted.push(record),
    }
    b.set(Token::TextMuted, muted);
}

/// Derived from the accent the way the engine derives it from an override.
fn accent_family(spec: &Spec, b: &mut Builder, away: Away) {
    let sign = match away {
        Away::Lighter => 1.0,
        Away::Darker => -1.0,
    };
    let accent = spec.colour(spec.accent);
    b.set(Token::Accent, accent.clone());
    b.set(Token::AccentHover, adjust_lightness(&accent, 0.05 * sign));
    b.set(Token::AccentActive, adjust_lightness(&accent, -0.06 * sign));
    b.set(Token::AccentSoft, with_alpha(&accent, 0.16));
    b.set(Token::MentionBg, with_alpha(&accent, 0.1));
    b.set(Token::MentionBar, accent.clone());
    b.set(Token::MentionPillBg, with_alpha(&accent, 0.22));
    b.set(Token::FocusRing, accent.clone());
    let pill = with_alpha(&accent, 0.22);
    let pills: Vec<String> = [spec.chat, spec.sidebar, spec.elevated, spec.floating]
        .into_iter()
        .filter_map(|paint| composite_over(&pill, &spec.colour(paint)))
        .collect();
    let strong = b.value(Token::TextStrong);
    b.fit(Token::MentionPillText, &strong, &pills, away);
}

fn status_colours(spec: &Spec, b: &mut Builder, readable: &[String], away: Away) {
    let dark = spec.kind == ThemeKind::Dark;
    for (token, paint) in [
        (Token::Danger, spec.danger),
        (Token::Success, spec.success),
        (Token::Warning, spec.warning),
        (Token::Info, spec.info),
    ] {
        b.fit(token, &spec.colour(paint), readable, away);
    }
    let danger = spec.colour(spec.danger);
    let warning = spec.colour(spec.warning);
    let text = spec.colour(spec.text);
    b.set(Token::DangerSoft, with_alpha(&danger, 0.14));
    b.set(
        Token::HighlightBg,
        with_alpha(&warning, if dark { 0.14 } else { 0.25 }),
    );
    b.set(
        Token::ScrollbarThumb,
        with_alpha(&text, if dark { 0.16 } else { 0.22 }),
    );
}

/// The palette's darkest and lightest colours, the candidates for text on a filled block.
fn inks(spec: &Spec) -> Vec<String> {
    [spec.rail, spec.chat, spec.elevated, spec.text]
        .map(|paint| spec.colour(paint))
        .to_vec()
}

/// Sets the text colour on a fill, adjusted only when no palette colour reaches 4.5:1.
fn on_fill(spec: &Spec, b: &mut Builder, token: Token, fill: &str) {
    let fill_only = [fill.to_owned()];
    let best = best_on(&fill_only, &inks(spec));
    if passes(&best, &fill_only) {
        b.set(token, best);
        return;
    }
    // Neither end of the palette reaches it on a mid-tone fill: the smaller lightness move wins.
    let lighter = fit_away(&best, &fill_only, Away::Lighter);
    let darker = fit_away(&best, &fill_only, Away::Darker);
    let l = |c: &str| rgb_to_oklch(parse_hex(c).unwrap_or(BLACK)).l;
    let take_lighter = passes(&lighter, &fill_only)
        && (!passes(&darker, &fill_only) || l(&lighter) - l(&best) <= l(&best) - l(&darker));
    let to = if take_lighter { lighter } else { darker };
    b.record(token, best, &to, fill);
    b.set(token, to);
}

/// Text on the filled accent and danger buttons and on the avatars.
fn filled(spec: &Spec, b: &mut Builder) {
    let accent = spec.colour(spec.accent);
    on_fill(spec, b, Token::TextOnAccent, &accent);
    let danger = spec.colour(spec.danger);
    if spec.kind == ThemeKind::Dark {
        b.set(Token::DangerStrong, danger.clone());
        on_fill(spec, b, Token::TextOnDanger, &danger);
    } else {
        // Light themes label it with the lightest surface, on the red deepened until that holds.
        let label = spec.colour(spec.elevated);
        b.set(Token::TextOnDanger, label.clone());
        b.fit(Token::DangerStrong, &danger, &[label], Away::Darker);
    }
    avatars(spec, b);
}

fn avatars(spec: &Spec, b: &mut Builder) {
    const AVATARS: [Token; AVATAR_COUNT] = [
        Token::Avatar1,
        Token::Avatar2,
        Token::Avatar3,
        Token::Avatar4,
        Token::Avatar5,
        Token::Avatar6,
        Token::Avatar7,
        Token::Avatar8,
        Token::Avatar9,
        Token::Avatar10,
        Token::Avatar11,
        Token::Avatar12,
    ];
    let named: Vec<&str> = spec.avatars.iter().map(|name| spec.named(name)).collect();
    let mixes = named
        .iter()
        .zip(named.iter().cycle().skip(1))
        .cycle()
        .map(|(a, b)| mix(a, b, 0.5));
    let hues: Vec<String> = named
        .iter()
        .map(|&c| c.to_owned())
        .chain(mixes)
        .take(AVATAR_COUNT)
        .collect();
    let on_avatar = best_on(&hues, &inks(spec));
    b.set(Token::TextOnAvatar, on_avatar.clone());
    let lum = |c: &str| relative_luminance(parse_hex(c).unwrap_or(BLACK));
    let away = if lum(&on_avatar) > hues.first().map_or(0.0, |h| lum(h)) {
        Away::Darker
    } else {
        Away::Lighter
    };
    let ink = [on_avatar];
    for (token, hue) in AVATARS.into_iter().zip(&hues) {
        b.fit(token, hue, &ink, away);
    }
}

/// Light themes tint their shadows with the text colour instead of black, as Linen does.
fn light_shadows(spec: &Spec, b: &mut Builder) {
    let text = spec.colour(spec.text);
    let ring = with_alpha(&text, 0.08);
    for (token, blur, alpha) in [
        (Token::ShadowMenu, "0 8px 24px", 0.14),
        (Token::ShadowPopout, "0 12px 32px", 0.16),
        (Token::ShadowModal, "0 24px 64px", 0.22),
    ] {
        let shadow = with_alpha(&text, alpha);
        b.set(token, format!("{blur} {shadow}, 0 0 0 1px {ring}"));
    }
}

fn finish(spec: &Spec, b: Builder) -> PaletteTheme {
    let Builder { tokens, adjusted } = b;
    let palette: Vec<String> = spec.palette.iter().map(|(_, c)| c.to_lowercase()).collect();
    let derived = tokens
        .iter()
        .filter(|(token, value)| {
            !adjusted.iter().any(|a| a.token == *token) && !palette.contains(&value.to_lowercase())
        })
        .map(|(token, _)| token)
        .collect();
    let preview = [Token::BgRail, Token::BgChat, Token::Text, Token::Accent]
        .map(|token| tokens.get_or_default(token).to_owned());
    PaletteTheme {
        theme: Theme {
            id: spec.id.to_owned(),
            name: spec.name.to_owned(),
            description: spec.description.to_owned(),
            family: Some(spec.family.to_owned()),
            kind: spec.kind,
            tokens,
            css: String::new(),
            preview,
        },
        meta: PaletteMeta {
            palette,
            derived,
            adjusted,
        },
    }
}
