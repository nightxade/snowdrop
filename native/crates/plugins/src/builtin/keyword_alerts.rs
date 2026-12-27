//! Tells the user when someone says a word they care about.

use std::ops::Range;

use icu_properties::props::Script;
use icu_properties::script::ScriptWithExtensions;
use snowdrop_core::services::Stores;
use snowdrop_core::services::inbox::News;
use snowdrop_domain::message::{Message, MessageKind};
use snowdrop_domain::text::{is_letter_or_number, trim};

use crate::{Badge, Host, Kind, Own, Plugin, Running, Setting};

pub static PLUGIN: Plugin = Plugin {
    id: "keyword-alerts",
    name: "Keyword Alerts",
    description: "Get notified when someone says a word you care about, even in muted or mentions-only conversations.",
    tags: &["notifications", "messages"],
    is_on_at_first: false,
    settings: &[
        Setting::new(
            "keywords",
            "Keywords",
            Kind::Text {
                default: "",
                placeholder: "deploy, lunch, climbing",
                longest: Some(1000),
            },
        )
        .about("Comma-separated words or phrases (up to 1000 characters). Matching ignores case. Chinese, Japanese, Thai, Lao, Khmer and Burmese words match inside a run of text."),
        Setting::new("highlight", "Highlight matching messages", Kind::Flag(true))
            .about("Tints matching messages and shows the keyword next to the author."),
        Setting::new("toast", "In-app toast", Kind::Flag(true))
            .about("Also show a toast inside Snowdrop when a keyword comes up."),
    ],
    start,
};

fn start(host: &Host) -> Running {
    let (stores, settings) = (host.stores.clone(), host.settings.clone());
    let booster = move |message: &Message| {
        let hit = hit(&stores, &settings, message)?;
        Some(format!("Keyword “{hit}”"))
    };
    let (stores, settings) = (host.stores.clone(), host.settings.clone());
    let badge = move |message: &Message| {
        let is_wanted = settings.flag("highlight");
        let hit = is_wanted.then(|| hit(&stores, &settings, message));
        hit.flatten().map(Badge::Keyword)
    };
    let with = host.clone();
    let hearing = host.news.subscribe(move |news| {
        if let News::Message { message, live, .. } = news {
            hear(&with, message, *live);
        }
    });
    vec![
        Box::new(host.slots.boosters.add(Box::new(booster))),
        Box::new(host.slots.badges.add(Box::new(badge))),
        Box::new(hearing),
    ]
}

/// The keyword that someone else said in a message.
fn hit(stores: &Stores, settings: &Own, message: &Message) -> Option<String> {
    let is_own = stores.session.get().self_id() == Some(&message.author_id);
    if is_own || message.kind != MessageKind::Normal || message.deleted {
        return None;
    }
    find_keyword(&message.body, &settings.text("keywords")).map(str::to_owned)
}

fn hear(host: &Host, message: &Message, live: bool) {
    let stores = &host.stores;
    // What waited while the app was closed is old news.
    if !live || !host.settings.flag("toast") || stores.session.get().is_catching_up() {
        return;
    }
    let Some(hit) = hit(stores, &host.settings, message) else {
        return;
    };
    if stores.ui.get().viewing(&message.conversation_id) {
        return;
    }
    let chats = stores.conversations.get();
    let title = chats
        .get(&message.conversation_id)
        .map(|chat| chat.title.clone());
    let title = title.unwrap_or_else(|| "a conversation".to_owned());
    drop(chats);
    host.toast(format!("“{hit}” mentioned in {title}"));
}

/// Of a script that has no spaces between words: a word is found inside of others there.
fn is_unspaced(c: char) -> bool {
    let scripts = ScriptWithExtensions::new();
    [
        Script::Han,
        Script::Hiragana,
        Script::Katakana,
        Script::Thai,
        Script::Lao,
        Script::Khmer,
        Script::Myanmar,
    ]
    .iter()
    .any(|script| scripts.has_script(c, *script))
}

/// The first of the keywords, which are separated by commas, that is in the text.
pub fn find_keyword<'a>(text: &str, keywords: &'a str) -> Option<&'a str> {
    let mut keywords = keywords.split(',').map(trim);
    keywords.find(|keyword| !keyword_spans(text, keyword).is_empty())
}

/// Where a keyword is in the text, in bytes: as whole words, in any case.
pub fn keyword_spans(text: &str, keyword: &str) -> Vec<Range<usize>> {
    let keyword = trim(keyword).to_lowercase();
    let (Some(first), Some(last)) = (keyword.chars().next(), keyword.chars().next_back()) else {
        return Vec::new();
    };
    let lower = text.to_lowercase();
    let is_whole = |start: usize, end: usize| {
        let before = lower[..start].chars().next_back();
        let after = lower[end..].chars().next();
        let goes_on = |beside: Option<char>| beside.is_some_and(is_letter_or_number);
        (is_unspaced(first) || !goes_on(before)) && (is_unspaced(last) || !goes_on(after))
    };
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find(&keyword) {
        let (start, end) = (from + at, from + at + keyword.len());
        if is_whole(start, end) {
            found.push(start..end);
            from = end;
        } else {
            from = start + lower[start..].chars().next().map_or(1, char::len_utf8);
        }
    }
    if !found.is_empty() && lower.len() != text.len() {
        in_original(text, &mut found);
    }
    found
}

/// Some letters are longer or shorter in lower case: finds the places in the text itself.
fn in_original(text: &str, found: &mut [Range<usize>]) {
    let mut lower = 0;
    let mut places: Vec<(usize, usize)> = text
        .char_indices()
        .map(|(at, c)| {
            let place = (lower, at);
            lower += c.to_lowercase().map(char::len_utf8).sum::<usize>();
            place
        })
        .collect();
    places.push((lower, text.len()));
    // Within a letter that became several, all of it.
    let starts_at = |place: usize| {
        let next = places.partition_point(|(lower, _)| *lower <= place);
        places[next.saturating_sub(1)].1
    };
    let ends_at = |place: usize| {
        let next = places.partition_point(|(lower, _)| *lower < place);
        places[next.min(places.len() - 1)].1
    };
    for part in found {
        *part = starts_at(part.start)..ends_at(part.end);
    }
}
