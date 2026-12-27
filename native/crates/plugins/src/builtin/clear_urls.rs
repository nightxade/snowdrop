//! Takes out of links what only says who shared them.

use snowdrop_core::backend::OutgoingPreview;
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_domain::text::is_space;
use url::Url;

use crate::{Host, Kind, Plugin, Running, Setting};

/// What names the user or the moment, not what the link leads to. A "*" stands for any ending.
const TRACKING: [&str; 26] = [
    "utm_*",
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "twclid",
    "ttclid",
    "igshid",
    "igsh",
    "mc_cid",
    "mc_eid",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "ref_src",
    "ref_url",
    "si",
    "spm",
    "vero_id",
    "oly_enc_id",
    "oly_anon_id",
    "wickedid",
    "rb_clickid",
];

pub static PLUGIN: Plugin = Plugin {
    id: "clear-urls",
    name: "Clear URLs",
    description: "Strips tracking parameters (utm_*, fbclid, …) from links you send.",
    tags: &["privacy", "messages"],
    is_on_at_first: true,
    settings: &[Setting::new(
        "extraParams",
        "Extra parameters",
        Kind::Text {
            default: "",
            placeholder: "ref, source_*",
            longest: None,
        },
    )
    .about("Comma-separated names to strip as well. End with * to match a prefix.")],
    start,
};

fn start(host: &Host) -> Running {
    let settings = host.settings.clone();
    let transform = move |draft: OutgoingDraft| {
        let extra = settings.text("extraParams");
        // The link of the preview has to stay the one in the text.
        let preview = draft.preview.map(|preview| OutgoingPreview {
            url: clean_url(&preview.url, &extra),
            ..preview
        });
        OutgoingDraft {
            text: strip_tracking(&draft.text, &extra),
            preview,
            ..draft
        }
    };
    vec![Box::new(host.slots.transforms.add(Box::new(transform)))]
}

fn is_tracking(name: &str, extra: &str) -> bool {
    let name = name.to_lowercase();
    let fits = |pattern: &str| match pattern.strip_suffix('*') {
        Some(start) => name.starts_with(start),
        None => name == pattern,
    };
    let own = extra.split(|c| c == ',' || is_space(c));
    let mut own = own.filter(|pattern| !pattern.is_empty());
    TRACKING.iter().any(|pattern| fits(pattern)) || own.any(|pattern| fits(&pattern.to_lowercase()))
}

/// As it is if it is no valid text.
fn decoded(name: &str) -> String {
    let spaced = name.replace('+', " ");
    let mut bytes = Vec::with_capacity(spaced.len());
    let mut rest = spaced.as_bytes();
    while let [first, after @ ..] = rest {
        rest = after;
        if *first != b'%' {
            bytes.push(*first);
            continue;
        }
        let digit = |byte: u8| char::from(byte).to_digit(16);
        let [high, low, after @ ..] = after else {
            return name.to_owned();
        };
        let (Some(high), Some(low)) = (digit(*high), digit(*low)) else {
            return name.to_owned();
        };
        bytes.extend(u8::try_from(high * 16 + low));
        rest = after;
    }
    String::from_utf8(bytes).unwrap_or_else(|_| name.to_owned())
}

/// The link without the parameters that track, and otherwise exactly as written. `extra` are
/// names besides the known ones.
pub fn clean_url(url: &str, extra: &str) -> String {
    if Url::parse(url).is_err() {
        return url.to_owned();
    }
    let (head, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    let Some((base, query)) = head.split_once('?') else {
        return url.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let name = pair.split('=').next().unwrap_or_default();
            !is_tracking(&decoded(name), extra)
        })
        .collect();
    if kept.len() == query.split('&').count() {
        url.to_owned()
    } else if kept.is_empty() {
        format!("{base}{fragment}")
    } else {
        format!("{base}?{}{fragment}", kept.join("&"))
    }
}

/// Where the next link starts and ends.
fn next_link(text: &str) -> Option<(usize, usize)> {
    let ends = |c: char| is_space(c) || matches!(c, '<' | '>' | '"' | '\'' | '`');
    let starts = text.char_indices().filter(|(_, c)| matches!(c, 'h' | 'H'));
    starts.map(|(at, _)| at).find_map(|start| {
        let is_in_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if text[..start].ends_with(is_in_word) {
            return None;
        }
        let rest = &text.as_bytes()[start..];
        let scheme = [&b"https://"[..], b"http://"].into_iter().find(|scheme| {
            let beginning = rest.get(..scheme.len());
            beginning.is_some_and(|beginning| beginning.eq_ignore_ascii_case(scheme))
        })?;
        let after = start + scheme.len();
        let end = text[after..].find(ends).map_or(text.len(), |at| after + at);
        (end > after).then_some((start, end))
    })
}

fn clean_prose(text: &str, extra: &str, out: &mut String) {
    let mut rest = text;
    while let Some((start, end)) = next_link(rest) {
        let link = &rest[start..end];
        let ends = ['.', ',', '!', '?', ';', ':', ')', ']', '}', '\'', '"'];
        let mut url = link.trim_end_matches(ends);
        // The ")" of "Foo_(bar)" belongs to it.
        let count = |bracket: char| url.matches(bracket).count();
        if link[url.len()..].starts_with(')') && count('(') > count(')') {
            url = &link[..=url.len()];
        }
        out.push_str(&rest[..start]);
        out.push_str(&clean_url(url, extra));
        rest = &rest[start + url.len()..];
        // What came after the link was looked at with it.
        let looked_at = link.len() - url.len();
        out.push_str(&rest[..looked_at]);
        rest = &rest[looked_at..];
    }
    out.push_str(rest);
}

/// Cleans every link of a message, but none in code.
pub fn strip_tracking(text: &str, extra: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut from, mut at) = (0, 0);
    while let Some(tick) = text[at..].find('`') {
        let start = at + tick;
        let ticks = ticks_at(text, start);
        match closing(text, start + ticks, ticks) {
            Some(end) => {
                clean_prose(&text[from..start], extra, &mut out);
                out.push_str(&text[start..end]);
                (from, at) = (end, end);
            }
            None => at = start + ticks,
        }
    }
    clean_prose(&text[from..], extra, &mut out);
    out
}

fn ticks_at(text: &str, at: usize) -> usize {
    text[at..].bytes().take_while(|byte| *byte == b'`').count()
}

/// The end of the next run of exactly so many backticks.
fn closing(text: &str, from: usize, ticks: usize) -> Option<usize> {
    let mut at = from;
    loop {
        at += text[at..].find('`')?;
        let run = ticks_at(text, at);
        at += run;
        if run == ticks {
            return Some(at);
        }
    }
}
