//! More to do with a message: to copy it as Markdown, and to count its words.

use snowdrop_domain::message::MENTION_PLACEHOLDER;
use snowdrop_domain::text::{graphemes, is_letter_or_number, is_mark};

use crate::{Host, Kind, Plugin, Running, Setting, Tool, ToolKind};

pub static PLUGIN: Plugin = Plugin {
    id: "message-tools",
    name: "Message Tools",
    description: "Adds “Copy as Markdown” and a word count to the message hover bar and menu.",
    tags: &["messages"],
    is_on_at_first: false,
    settings: &[
        Setting::new(
            "hoverCopy",
            "Copy as Markdown in the hover bar",
            Kind::Flag(true),
        ),
        Setting::new(
            "hoverCount",
            "Word count in the hover bar",
            Kind::Flag(true),
        )
        .about("Word count is always available from the message menu."),
    ],
    start,
};

fn start(host: &Host) -> Running {
    let tool = |kind, setting, in_menu| {
        let settings = host.settings.clone();
        let entry = host.slots.tools.add(Tool {
            kind,
            in_menu,
            in_bar: Box::new(move || settings.flag(setting)),
        });
        Box::new(entry) as _
    };
    vec![
        // The menu has that already.
        tool(ToolKind::CopyMarkdown, "hoverCopy", false),
        tool(ToolKind::CountWords, "hoverCount", true),
    ]
}

/// Words and characters as people count them: a mention is one of each, and so is a family emoji.
pub fn count(body: &str) -> (usize, usize) {
    let starts = |c: char| is_letter_or_number(c) || MENTION_PLACEHOLDER == c;
    let goes_on =
        |c: char| is_letter_or_number(c) || is_mark(c) || matches!(c, '\'' | '’' | '_' | '-');
    let mut words = 0;
    let mut is_in_word = false;
    for c in body.chars() {
        is_in_word = is_in_word && goes_on(c);
        if !is_in_word && starts(c) {
            words += 1;
            is_in_word = true;
        }
    }
    let named = body.replace(MENTION_PLACEHOLDER, "@");
    (words, graphemes(&named).count())
}
