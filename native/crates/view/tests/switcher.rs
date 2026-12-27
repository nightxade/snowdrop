//! The quick switcher finds what the TypeScript's does (`native/oracle`).

mod common;

use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use snowdrop_core::stores::conversations::Unread;
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_domain::ConversationId;
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_view::Marks;
use snowdrop_view::switcher::{Chat, FoundChat, Hit, Order, Places, Scope, Space, What};

#[derive(Deserialize)]
struct Case {
    input: Input,
    output: Value,
}

#[derive(Deserialize)]
struct Input {
    query: String,
    only: Option<ConversationKind>,
    chats: Vec<AChat>,
    spaces: Vec<ASpace>,
    commands: Vec<(String, String, Option<String>)>,
    open: Option<ConversationId>,
}

#[derive(Deserialize)]
struct AChat {
    id: ConversationId,
    title: String,
    at: Millis,
    archived: bool,
    marked: bool,
    muted: bool,
    count: u32,
    mentions: u32,
}

#[derive(Deserialize)]
struct ASpace {
    id: String,
    name: String,
    emoji: Option<String>,
    hue: u8,
    chats: Vec<ConversationId>,
}

impl From<Input> for Places {
    fn from(input: Input) -> Self {
        let chat = |chat: AChat| Chat {
            kind: chat.id.parts().expect("a chat").0,
            id: chat.id,
            title: chat.title,
            last_activity_at: chat.at,
            archived: chat.archived,
            unread: Unread {
                count: chat.count,
                mentions: chat.mentions,
            },
            muted: chat.muted,
            marked_unread: chat.marked,
        };
        let space = |space: ASpace| Space {
            id: space.id.as_str().into(),
            name: space.name,
            emoji: space.emoji,
            hue: space.hue,
            chats: space.chats,
        };
        let command = |(id, title, category)| Order {
            id,
            title,
            category,
        };
        Self {
            chats: input.chats.into_iter().map(chat).collect(),
            spaces: input.spaces.into_iter().map(space).collect(),
            commands: input.commands.into_iter().map(command).collect(),
            open: input.open,
        }
    }
}

fn hit(hit: &Hit) -> Value {
    let Hit { title, marks, what } = hit;
    match what {
        What::Chat(FoundChat {
            id,
            space,
            marks: Marks { unread, mentions },
            muted,
            archived,
            ..
        }) => json!({
            "chat": id,
            "title": title,
            "marks": marks,
            "space": space.as_ref().map(|(id, _)| id.as_str()),
            "spaceName": space.as_ref().map(|(_, name)| name),
            "mentions": mentions,
            "unread": unread,
            "muted": muted,
            "archived": archived,
        }),
        What::Space {
            id,
            emoji,
            hue,
            marks: Marks { unread, mentions },
        } => json!({
            "space": id.as_str(),
            "title": title,
            "marks": marks,
            "emoji": emoji,
            "hue": hue,
            "unread": unread,
            "mentions": mentions,
        }),
        What::Command { id, category } => json!({
            "command": id,
            "title": title,
            "marks": marks,
            "category": category,
        }),
    }
}

#[test]
fn it_finds_what_the_web_app_finds() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/switcher.json");
    let cases = std::fs::read(file).expect("the golden file");
    let cases: Vec<Case> = serde_json::from_slice(&cases).expect("cases");
    let order = TitleOrder::new("en").expect("a locale");
    for Case { input, output } in cases {
        let (query, only) = (input.query.clone(), input.only);
        let places = Places::from(input);
        let found: Value = if let Some(kind) = only {
            places.chats_like(&query, kind).iter().map(hit).collect()
        } else {
            let sections = places.search(&query, &order);
            let section = sections
                .iter()
                .map(|s| json!([s.heading, s.hits.iter().map(hit).collect::<Vec<_>>()]));
            section.collect()
        };
        // It lists its spaces under a heading even if there is none, and then shows neither.
        let mut wanted = output;
        if let Some(sections) = wanted.as_array_mut() {
            sections.retain(|section| section.get(1) != Some(&json!([])));
        }
        assert_eq!(found, wanted, "{query:?}");
    }
}

#[test]
fn the_first_character_says_where_to_look() {
    assert_eq!(Scope::of(">set"), (Scope::Commands, "set"));
    assert_eq!(Scope::of("  @ ana"), (Scope::People, "ana"));
    assert_eq!(Scope::of("#climb"), (Scope::Groups, "climb"));
    assert_eq!(Scope::of("*crux"), (Scope::Spaces, "crux"));
    assert_eq!(Scope::of("plain "), (Scope::All, "plain"));
}
