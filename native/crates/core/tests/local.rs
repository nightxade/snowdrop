//! Local data and custom emoji, against what the TypeScript does.

mod common;

use serde::Deserialize;
use snowdrop_core::records::{Json, MemoryRecords, Schema, encode, load};
use snowdrop_core::stores::custom_emoji::{
    CustomEmoji, EmojiError, emoji_image_key, expand_text_emoticons, extract_names,
    parse_emoticon_text, parse_library,
};
use snowdrop_core::stores::local::{Local, LocalSchema, RecentSticker};
use snowdrop_domain::conversation::{DraftMention, MuteState};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Op {
    SaveEmoji {
        value: Json,
    },
    RemoveEmoji {
        name: String,
    },
    Pinned {
        chat: ConversationId,
        on: bool,
    },
    Muted {
        chat: ConversationId,
        mute: MuteState,
    },
    Archived {
        chat: ConversationId,
        on: bool,
    },
    Unarchive {
        chat: ConversationId,
    },
    UndoArchive {
        chat: ConversationId,
        on: bool,
    },
    MarkedUnread {
        chat: ConversationId,
        on: bool,
    },
    Draft {
        chat: ConversationId,
        text: String,
    },
    Mentions {
        chat: ConversationId,
        mentions: Vec<DraftMention>,
    },
    Note {
        contact: ContactId,
        text: String,
    },
    Reaction {
        emoji: String,
    },
    Sticker {
        sticker: Json,
    },
    Backfill {
        key: String,
        now: Millis,
    },
    Played {
        key: String,
        now: Millis,
    },
    Activity {
        chat: ConversationId,
        at: Millis,
    },
    DropActivity {
        at: Millis,
    },
    Accept {
        chat: ConversationId,
        at: Millis,
    },
    Delete {
        chat: ConversationId,
        at: Millis,
    },
    ClearDeleted {
        chat: ConversationId,
    },
    Grandfather {
        chats: Vec<ConversationId>,
        at: Millis,
    },
    Seed {
        pinned: Vec<ConversationId>,
        muted: Vec<ConversationId>,
    },
}

fn apply(local: &mut Local, op: &Op) -> Option<String> {
    match op {
        Op::SaveEmoji { value } => {
            return CustomEmoji::parse(value)
                .ok_or(EmojiError::Invalid)
                .and_then(|emoji| local.save_custom_emoji(emoji))
                .err()
                .map(|e| e.to_string());
        }
        Op::RemoveEmoji { name } => local.remove_custom_emoji(name),
        Op::Pinned { chat, on } => local.set_pinned(chat, *on),
        Op::Muted { chat, mute } => local.set_muted(chat, *mute),
        Op::Archived { chat, on } => local.set_archived(chat, *on),
        Op::Unarchive { chat } => local.unarchive(chat),
        Op::UndoArchive { chat, on } => local.undo_archive(chat, *on),
        Op::MarkedUnread { chat, on } => local.set_marked_unread(chat, *on),
        Op::Draft { chat, text } => local.set_draft(chat, text),
        Op::Mentions { chat, mentions } => local.set_draft_mentions(chat, mentions),
        Op::Note { contact, text } => local.set_note(contact, text),
        Op::Reaction { emoji } => local.note_reaction_used(emoji),
        Op::Sticker { sticker } => {
            if let Some(sticker) = RecentSticker::parse(sticker) {
                local.note_sticker_sent(sticker);
            }
        }
        Op::Backfill { key, now } => local.mark_backfill_requested(key, *now),
        Op::Played { key, now } => local.mark_voice_note_played(key, *now),
        Op::Activity { chat, at } => local.note_unread_activity(chat, *at),
        Op::DropActivity { at } => local.drop_unread_activity(*at),
        Op::Accept { chat, at } => local.mark_accepted(chat, *at),
        Op::Delete { chat, at } => local.mark_deleted(chat, *at),
        Op::ClearDeleted { chat } => local.clear_deleted(chat),
        Op::Grandfather { chats, at } => local.grandfather(chats, *at),
        Op::Seed { pinned, muted } => local.seed_defaults(pinned, muted),
    }
    None
}

#[derive(Debug, PartialEq, Deserialize)]
struct After {
    error: Option<String>,
    written: String,
    quick: Vec<String>,
}

#[test]
fn local_data_changes_and_is_written_as_the_typescript_does() {
    common::replay("stores_local", |run: &Vec<Op>| {
        let mut local = Local::default();
        run.iter()
            .map(|op| After {
                error: apply(&mut local, op),
                written: encode(&LocalSchema, &local),
                quick: local
                    .quick_reactions()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            })
            .collect::<Vec<_>>()
    });
}

fn read(raw: &str) -> Local {
    let records = MemoryRecords::from([(LocalSchema.key(), raw)]);
    load(&records, &LocalSchema).data
}

#[test]
fn local_data_merges_as_the_typescript_does() {
    common::replay("stores_local_merge", |pair: &[String; 2]| {
        let [existing, incoming] = pair;
        encode(
            &LocalSchema,
            &Local::merge(&read(existing), &read(incoming)),
        )
    });
}

#[test]
fn stored_local_data_loads_as_the_typescript_does() {
    common::replay("stores_local_load", |raw: &String| {
        encode(&LocalSchema, &read(raw))
    });
}

#[derive(Debug, PartialEq, Deserialize)]
struct Text {
    names: Vec<String>,
    expanded: String,
    escaped: String,
    emoticon: Option<String>,
}

#[test]
fn emoji_tokens_are_read_as_the_typescript_does() {
    let library = Json::parse(
        r#"[{"kind":"text","name":"shrug","text":"¯\\_(ツ)_/¯"},
            {"kind":"image","name":"wave","dataUrl":"data:image/png;base64,aGVsbG8="}]"#,
    );
    let library = parse_library(library.as_ref());
    common::replay("stores_emoji_text", |text: &String| Text {
        names: extract_names(text).into_iter().map(str::to_owned).collect(),
        expanded: expand_text_emoticons(text, &library, str::to_owned),
        escaped: expand_text_emoticons(text, &library, |t| format!("<{t}>")),
        emoticon: parse_emoticon_text(text).map(str::to_owned),
    });
}

#[test]
fn an_emoji_library_is_parsed_as_the_typescript_does() {
    common::replay("stores_emoji_library", |items: &Json| {
        let library = parse_library(Some(items));
        Json::array(library.iter().map(CustomEmoji::to_json))
    });
}

#[test]
fn an_emoji_image_has_the_same_key() {
    common::replay("stores_emoji_key", |url: &String| emoji_image_key(url));
}

fn chat() -> ConversationId {
    ConversationId::group("a")
}

#[test]
fn the_long_lists_are_capped() {
    let mut local = Local::default();
    for n in 0..1010 {
        local.mark_voice_note_played(&format!("k{n}"), 1);
    }
    // Played at the same time, the first go and the latest stay.
    assert!(!local.voice_note_played("k9"));
    assert!(local.voice_note_played("k10") && local.voice_note_played("k1009"));

    for n in 1..=110 {
        local.note_unread_activity(&chat(), n);
    }
    assert_eq!(
        local.unread_activity(&chat()),
        (11..=110).collect::<Vec<_>>()
    );

    for n in 0..210 {
        local.mark_backfill_requested(&format!("k{n}"), n);
    }
    assert_eq!(local.backfill_requested("k9"), None);
    assert_eq!(local.backfill_requested("k10"), Some(10));

    for n in 0..40 {
        local.note_sticker_sent(RecentSticker {
            pack_id: "bb02".to_owned(),
            sticker_id: n,
            emoji: None,
        });
    }
    let recent = local.recent_stickers();
    assert_eq!((recent.len(), recent[0].sticker_id), (24, 39));

    for n in 0..30 {
        local.note_reaction_used(&n.to_string());
    }
    // The last of a full list makes room for a new one, which can become a favourite.
    let written = encode(&LocalSchema, &local);
    assert!(written.contains(r#""22":1,"29":1}"#), "{written}");
    local.note_reaction_used("29");
    assert_eq!(local.quick_reactions(), ["29", "0", "1"]);
}

#[test]
fn the_emoji_library_is_full_at_32() {
    let mut local = Local::default();
    let named = |name: &str| CustomEmoji::text(name, "x").expect("valid");
    for n in 0..32 {
        local
            .save_custom_emoji(named(&format!("e{n}")))
            .expect("room");
    }
    assert_eq!(
        local.save_custom_emoji(named("more")),
        Err(EmojiError::Full)
    );
    assert!(
        local.save_custom_emoji(named("e3")).is_ok(),
        "replacing fits"
    );
    assert_eq!(local.custom_emoji().len(), 32);
}

#[test]
fn a_change_that_changes_nothing_leaves_the_parts_as_they_are() {
    let mut local = Local::default();
    local.set_draft(&chat(), "hi");
    local.note_unread_activity(&chat(), 1);
    local.mark_accepted(&chat(), 1);
    let before = local.clone();
    local.set_draft(&chat(), "hi");
    local.set_marked_unread(&chat(), false);
    local.unarchive(&chat());
    local.note_unread_activity(&chat(), 1);
    local.drop_unread_activity(9);
    local.mark_accepted(&chat(), 2);
    local.clear_deleted(&chat());
    local.set_note(&ContactId::from("x"), " ");
    local.remove_custom_emoji("nothing");
    assert!(std::rc::Rc::ptr_eq(
        before.conversations(),
        local.conversations()
    ));
    assert!(before == local);
}

#[test]
fn debug_output_names_nobody() {
    let mut local = Local::default();
    local.set_draft(&chat(), "secret draft");
    assert_eq!(format!("{local:?}"), "Local { .. }");
}
