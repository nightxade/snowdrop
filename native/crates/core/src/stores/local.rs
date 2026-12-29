//! What this device keeps that Signal does not carry: pins, mutes, archive, drafts, private notes
//! on contacts and the like. Persisted, and apart from protocol state so that a backend update
//! cannot overwrite it.

use std::cmp::Reverse;
use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use snowdrop_domain::conversation::{DraftMention, LocalState, MuteState};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::text::{trim, utf16_len};
use snowdrop_domain::{ContactId, ConversationId};

use crate::records::{Json, Schema};
use crate::stores::custom_emoji::{self, CustomEmoji, EmojiError};

pub const MAX_RECENT_STICKERS: usize = 24;
const MAX_TRACKED_REACTIONS: usize = 24;
const MAX_TRACKED_BACKFILL_REQUESTS: usize = 200;
const MAX_TRACKED_PLAYED_VOICE_NOTES: usize = 1000;
/// Most unread reaction and vote targets kept per chat.
const MAX_UNREAD_ACTIVITY: usize = 100;
const MAX_REACTION_UNITS: usize = 32;
/// Offered until the user has reacted enough for a list of their own.
pub const DEFAULT_QUICK_REACTIONS: [&str; 3] = ["👍", "❤️", "😂"];

/// A sticker sent lately, for the picker. Identifiers only, never a key or an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentSticker {
    /// Lower-case hex.
    pub pack_id: String,
    pub sticker_id: u64,
    pub emoji: Option<String>,
}

impl RecentSticker {
    /// `None` unless the identifiers are sound; anything else in `value` is dropped.
    pub fn parse(value: &Json) -> Option<Self> {
        let pack_id = value.get("packId")?.as_str()?;
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        if !(1..=128).contains(&pack_id.len()) || !pack_id.bytes().all(hex) {
            return None;
        }
        Some(Self {
            pack_id: pack_id.to_owned(),
            sticker_id: whole(value.get("stickerId")?.as_f64()?)?,
            emoji: value
                .get("emoji")
                .and_then(Json::as_str)
                .filter(|e| !e.is_empty() && utf16_len(e) <= 32)
                .map(str::to_owned),
        })
    }

    fn to_json(&self) -> Json {
        let mut fields = vec![
            ("packId", Json::from(self.pack_id.as_str())),
            ("stickerId", Json::from(self.sticker_id)),
        ];
        if let Some(emoji) = &self.emoji {
            fields.push(("emoji", Json::from(emoji.as_str())));
        }
        Json::object(fields)
    }

    fn is(&self, other: &Self) -> bool {
        self.pack_id == other.pack_id && self.sticker_id == other.sticker_id
    }
}

/// A whole number from 0 that a double holds exactly.
fn whole(n: f64) -> Option<u64> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to be whole and in range"
    )]
    (n.fract() == 0.0 && (0.0..=9_007_199_254_740_991.0).contains(&n)).then_some(n as u64)
}

/// A stored time or count. A fraction, which the app never writes, is dropped.
fn number(n: f64) -> i64 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "saturates, far past any real time"
    )]
    let n = n as i64;
    n
}

/// The persisted state. The parts are shared, so a copy is cheap and compares fast.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Local {
    recent_stickers: Rc<Vec<RecentSticker>>,
    custom_emoji: Rc<Vec<CustomEmoji>>,
    conversations: Rc<IndexMap<ConversationId, LocalState>>,
    contact_notes: Rc<IndexMap<ContactId, String>>,
    /// Emoji to the times it was used for a reaction, most used first.
    reaction_usage: Rc<IndexMap<String, i64>>,
    /// `<author>\0<sent at>` to when the phone was last asked for that message's files, so that a
    /// restart does not ask again.
    backfill_requested: Rc<IndexMap<String, Millis>>,
    /// `<author>\0<sent at>` to when a voice note of someone else's was first played here.
    played_voice_notes: Rc<IndexMap<String, Millis>>,
    /// Chats accepted on this device, and when.
    accepted_chats: Rc<IndexMap<ConversationId, Millis>>,
    /// Deleted message requests, kept out of the list until the other side writes again.
    deleted_chats: Rc<IndexMap<ConversationId, Millis>>,
    /// Send times of the user's own messages reacted to or voted on since the chat was read.
    unread_activity: Rc<IndexMap<ConversationId, Vec<Millis>>>,
    /// The chats there before message requests existed were accepted, once.
    requests_seeded: bool,
    /// The demo's defaults were applied, once.
    seeded: bool,
}

impl fmt::Debug for Local {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Local").finish_non_exhaustive()
    }
}

/// Changes a shared map only if `change` would: an untouched one keeps its identity.
fn remove_from<K: Clone + Hash + Eq, V: Clone>(map: &mut Rc<IndexMap<K, V>>, key: &K) {
    if map.contains_key(key) {
        Rc::make_mut(map).shift_remove(key);
    }
}

/// Keeps the `cap` entries with the largest values, largest first, ties in the order held.
fn keep_largest<K: Hash + Eq>(map: &mut IndexMap<K, i64>, cap: usize) {
    map.sort_by(|_, a, _, b| Reverse(a).cmp(&Reverse(b)));
    map.truncate(cap);
}

impl Local {
    pub fn recent_stickers(&self) -> &[RecentSticker] {
        &self.recent_stickers
    }

    pub fn custom_emoji(&self) -> &Rc<Vec<CustomEmoji>> {
        &self.custom_emoji
    }

    pub fn conversations(&self) -> &Rc<IndexMap<ConversationId, LocalState>> {
        &self.conversations
    }

    pub fn conversation(&self, chat: &ConversationId) -> Option<&LocalState> {
        self.conversations.get(chat)
    }

    pub fn draft(&self, chat: &ConversationId) -> &str {
        self.conversation(chat)
            .and_then(|c| c.draft.as_deref())
            .unwrap_or_default()
    }

    pub fn draft_mentions(&self, chat: &ConversationId) -> &[DraftMention] {
        self.conversation(chat)
            .and_then(|c| c.draft_mentions.as_deref())
            .unwrap_or_default()
    }

    /// The private note on a contact, empty if none.
    pub fn note(&self, contact: &ContactId) -> &str {
        self.contact_notes
            .get(contact)
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// The three most used reactions, topped up with the defaults.
    pub fn quick_reactions(&self) -> Vec<&str> {
        let used = self.reaction_usage.keys().map(String::as_str);
        let all: IndexSet<&str> = used.chain(DEFAULT_QUICK_REACTIONS).collect();
        all.into_iter().take(3).collect()
    }

    pub fn backfill_requested(&self, key: &str) -> Option<Millis> {
        self.backfill_requested.get(key).copied()
    }

    pub fn voice_note_played(&self, key: &str) -> bool {
        self.played_voice_notes.contains_key(key)
    }

    pub fn has_unread_activity(&self, chat: &ConversationId) -> bool {
        self.unread_activity.contains_key(chat)
    }

    pub fn unread_activity(&self, chat: &ConversationId) -> &[Millis] {
        self.unread_activity
            .get(chat)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn accepted_here(&self, chat: &ConversationId) -> bool {
        self.accepted_chats.contains_key(chat)
    }

    /// A message request the user deleted and the other side has not written to since. Nothing may
    /// write its messages back: not a history page, an archive import or a backfill.
    pub fn is_deleted(&self, chat: &ConversationId) -> bool {
        self.deleted_chats.contains_key(chat)
    }

    pub fn requests_seeded(&self) -> bool {
        self.requests_seeded
    }

    pub fn save_custom_emoji(&mut self, emoji: CustomEmoji) -> Result<(), EmojiError> {
        self.custom_emoji = Rc::new(custom_emoji::with_emoji(&self.custom_emoji, emoji)?);
        Ok(())
    }

    pub fn remove_custom_emoji(&mut self, name: &str) {
        if self.custom_emoji.iter().any(|e| e.name() == name) {
            Rc::make_mut(&mut self.custom_emoji).retain(|e| e.name() != name);
        }
    }

    /// Changes a chat's entry, making one if there is none. An entry, even of nothing but defaults,
    /// says the user decided: sync never lets the phone's archive flag override it.
    fn set(&mut self, chat: &ConversationId, change: impl FnOnce(&mut LocalState)) {
        let held = self.conversations.get(chat);
        let mut next = held.cloned().unwrap_or_default();
        change(&mut next);
        if held != Some(&next) {
            Rc::make_mut(&mut self.conversations).insert(chat.clone(), next);
        }
    }

    /// Pinning unarchives, as in Signal Desktop.
    pub fn set_pinned(&mut self, chat: &ConversationId, pinned: bool) {
        self.set(chat, |c| {
            c.pinned = pinned;
            c.archived &= !pinned;
        });
    }

    pub fn set_muted(&mut self, chat: &ConversationId, muted: MuteState) {
        self.set(chat, |c| c.muted = muted);
    }

    /// Archiving unpins.
    pub fn set_archived(&mut self, chat: &ConversationId, archived: bool) {
        self.set(chat, |c| {
            c.archived = archived;
            c.pinned &= !archived;
        });
    }

    /// New activity brings an archived chat back.
    pub fn unarchive(&mut self, chat: &ConversationId) {
        if self.conversation(chat).is_some_and(|c| c.archived) {
            self.set_archived(chat, false);
        }
    }

    /// Takes an archiving back, with the pin it took away.
    pub fn undo_archive(&mut self, chat: &ConversationId, pinned: bool) {
        self.set(chat, |c| {
            c.archived = false;
            c.pinned = pinned;
        });
    }

    pub fn set_marked_unread(&mut self, chat: &ConversationId, marked: bool) {
        if self.conversation(chat).is_some_and(|c| c.marked_unread) != marked {
            self.set(chat, |c| c.marked_unread = marked);
        }
    }

    /// A blank draft is removed, with its mentions.
    pub fn set_draft(&mut self, chat: &ConversationId, draft: &str) {
        let held = self.draft(chat);
        let blank = trim(draft).is_empty();
        if held == draft || (held.is_empty() && blank) {
            return;
        }
        self.set(chat, |c| {
            if blank {
                c.draft = None;
                c.draft_mentions = None;
            } else {
                c.draft = Some(draft.to_owned());
            }
        });
    }

    /// The mentions picked for the draft; nothing without one.
    pub fn set_draft_mentions(&mut self, chat: &ConversationId, mentions: &[DraftMention]) {
        if !self.draft(chat).is_empty() {
            self.set(chat, |c| {
                c.draft_mentions = (!mentions.is_empty()).then(|| mentions.to_vec());
            });
        }
    }

    /// A blank note is removed.
    pub fn set_note(&mut self, contact: &ContactId, note: &str) {
        let blank = trim(note).is_empty();
        if blank && !self.contact_notes.contains_key(contact) {
            return;
        }
        let notes = Rc::make_mut(&mut self.contact_notes);
        notes.shift_remove(contact);
        if !blank {
            notes.insert(contact.clone(), note.to_owned());
        }
    }

    /// For an emoji nobody had put on the message yet: joining others says little about taste.
    pub fn note_reaction_used(&mut self, emoji: &str) {
        let usage = Rc::make_mut(&mut self.reaction_usage);
        let count = usage.shift_remove(emoji).unwrap_or_default();
        // This one stays however little it was used, or a new one could never become a favourite.
        keep_largest(usage, MAX_TRACKED_REACTIONS - 1);
        usage.insert(emoji.to_owned(), count + 1);
        keep_largest(usage, MAX_TRACKED_REACTIONS);
    }

    pub fn note_sticker_sent(&mut self, sticker: RecentSticker) {
        if self.recent_stickers.first() == Some(&sticker) {
            return;
        }
        let recent = Rc::make_mut(&mut self.recent_stickers);
        recent.retain(|held| !held.is(&sticker));
        recent.insert(0, sticker);
        recent.truncate(MAX_RECENT_STICKERS);
    }

    pub fn mark_backfill_requested(&mut self, key: &str, now: Millis) {
        let requested = Rc::make_mut(&mut self.backfill_requested);
        requested.insert(key.to_owned(), now);
        keep_largest(requested, MAX_TRACKED_BACKFILL_REQUESTS);
    }

    /// A note already played keeps its first time.
    pub fn mark_voice_note_played(&mut self, key: &str, now: Millis) {
        if self.voice_note_played(key) {
            return;
        }
        let played = Rc::make_mut(&mut self.played_voice_notes);
        played.insert(key.to_owned(), now);
        if played.len() > MAX_TRACKED_PLAYED_VOICE_NOTES {
            // The earliest goes; among equals the first held, so never the new one.
            let oldest = played
                .values()
                .enumerate()
                .min_by_key(|(_, at)| **at)
                .map(|(index, _)| index);
            if let Some(oldest) = oldest {
                played.shift_remove_index(oldest);
            }
        }
    }

    /// The user's message sent at `sent_at` got a reaction or vote from someone else.
    pub fn note_unread_activity(&mut self, chat: &ConversationId, sent_at: Millis) {
        if self.unread_activity(chat).contains(&sent_at) {
            return;
        }
        let times = Rc::make_mut(&mut self.unread_activity)
            .entry(chat.clone())
            .or_default();
        times.push(sent_at);
        let excess = times.len().saturating_sub(MAX_UNREAD_ACTIVITY);
        times.drain(..excess);
    }

    /// Forgets one message's unread reactions and votes, wherever it is.
    pub fn drop_unread_activity(&mut self, sent_at: Millis) {
        if self
            .unread_activity
            .values()
            .any(|times| times.contains(&sent_at))
        {
            Rc::make_mut(&mut self.unread_activity).retain(|_, times| {
                times.retain(|at| *at != sent_at);
                !times.is_empty()
            });
        }
    }

    /// Accepts a chat on this device, lifting a delete.
    pub fn mark_accepted(&mut self, chat: &ConversationId, at: Millis) {
        if self.accepted_here(chat) && !self.is_deleted(chat) {
            return;
        }
        remove_from(&mut self.deleted_chats, chat);
        Rc::make_mut(&mut self.accepted_chats)
            .entry(chat.clone())
            .or_insert(at);
    }

    /// Accepted as of `at` at the earliest: [`Self::mark_accepted`] alone keeps the first time,
    /// and a later answer must win over an older replayed one.
    pub fn stamp_accepted(&mut self, chat: &ConversationId, at: Millis) {
        self.mark_accepted(chat, at);
        if self.accepted_at(chat).is_some_and(|held| held < at) {
            Rc::make_mut(&mut self.accepted_chats).insert(chat.clone(), at);
        }
    }

    pub fn accepted_at(&self, chat: &ConversationId) -> Option<Millis> {
        self.accepted_chats.get(chat).copied()
    }

    pub fn deleted_at(&self, chat: &ConversationId) -> Option<Millis> {
        self.deleted_chats.get(chat).copied()
    }

    /// The deleted message requests still hidden.
    pub fn deleted_chats(&self) -> impl Iterator<Item = &ConversationId> {
        self.deleted_chats.keys()
    }

    /// Hides a deleted message request. A chat that is gone keeps nothing: not its draft, mute,
    /// archive, pin or unread reactions.
    pub fn mark_deleted(&mut self, chat: &ConversationId, at: Millis) {
        remove_from(&mut self.accepted_chats, chat);
        remove_from(&mut self.conversations, chat);
        remove_from(&mut self.unread_activity, chat);
        Rc::make_mut(&mut self.deleted_chats).insert(chat.clone(), at);
    }

    pub fn clear_deleted(&mut self, chat: &ConversationId) {
        remove_from(&mut self.deleted_chats, chat);
    }

    /// Accepts the chats that were there before message requests, once.
    pub fn grandfather(&mut self, chats: &[ConversationId], at: Millis) {
        if self.requests_seeded {
            return;
        }
        let accepted = Rc::make_mut(&mut self.accepted_chats);
        for chat in chats {
            accepted.entry(chat.clone()).or_insert(at);
        }
        self.requests_seeded = true;
    }

    pub fn seed_defaults(&mut self, pinned: &[ConversationId], muted: &[ConversationId]) {
        if self.seeded {
            return;
        }
        for chat in pinned {
            self.set_pinned(chat, true);
        }
        for chat in muted {
            self.set_muted(chat, MuteState::Forever);
        }
        self.seeded = true;
    }

    /// Folds `incoming` into `existing`, the data a scope already had: it wins a conflict, and
    /// whatever only `incoming` has is added.
    pub fn merge(existing: &Self, incoming: &Self) -> Self {
        let mut reaction_usage = (*incoming.reaction_usage).clone();
        for (emoji, count) in existing.reaction_usage.iter() {
            *reaction_usage.entry(emoji.clone()).or_default() += count;
        }
        keep_largest(&mut reaction_usage, MAX_TRACKED_REACTIONS);
        // A cache against asking twice: the later request is enough.
        let mut backfill = (*existing.backfill_requested).clone();
        for (key, at) in incoming.backfill_requested.iter() {
            let held = backfill.entry(key.clone()).or_default();
            *held = (*held).max(*at);
        }
        keep_largest(&mut backfill, MAX_TRACKED_BACKFILL_REQUESTS);
        let mut played = (*incoming.played_voice_notes).clone();
        for (key, at) in existing.played_voice_notes.iter() {
            let held = played.entry(key.clone()).or_insert(*at);
            *held = (*held).min(*at);
        }
        keep_largest(&mut played, MAX_TRACKED_PLAYED_VOICE_NOTES);

        let mut stickers: Vec<RecentSticker> = Vec::new();
        for sticker in existing
            .recent_stickers
            .iter()
            .chain(incoming.recent_stickers.iter())
        {
            if !stickers.iter().any(|held| held.is(sticker)) {
                stickers.push(sticker.clone());
            }
        }
        stickers.truncate(MAX_RECENT_STICKERS);

        let mut conversations = (*incoming.conversations).clone();
        for (chat, held) in existing.conversations.iter() {
            let merged = match incoming.conversations.get(chat) {
                Some(other) => merge_entry(held, other),
                None => held.clone(),
            };
            conversations.insert(chat.clone(), merged);
        }
        let mut notes = (*incoming.contact_notes).clone();
        notes.extend(
            existing
                .contact_notes
                .iter()
                .map(|(k, v)| (k.clone(), v.clone())),
        );

        Self {
            recent_stickers: Rc::new(stickers),
            custom_emoji: Rc::new(custom_emoji::bounded_library(
                existing
                    .custom_emoji
                    .iter()
                    .chain(incoming.custom_emoji.iter())
                    .cloned(),
            )),
            conversations: Rc::new(conversations),
            contact_notes: Rc::new(notes),
            reaction_usage: Rc::new(reaction_usage),
            backfill_requested: Rc::new(backfill),
            played_voice_notes: Rc::new(played),
            accepted_chats: merge_verdicts(
                &existing.accepted_chats,
                &incoming.accepted_chats,
                &existing.deleted_chats,
            ),
            deleted_chats: merge_verdicts(
                &existing.deleted_chats,
                &incoming.deleted_chats,
                &existing.accepted_chats,
            ),
            unread_activity: Rc::new(merge_activity(existing, incoming)),
            requests_seeded: existing.requests_seeded || incoming.requests_seeded,
            seeded: existing.seeded || incoming.seeded,
        }
    }
}

/// Times per chat of a map `own` had, with what only `new` knows. A chat accepted on one side and
/// deleted on the other (`against`) keeps the existing verdict.
fn merge_verdicts(
    own: &IndexMap<ConversationId, Millis>,
    new: &IndexMap<ConversationId, Millis>,
    against: &IndexMap<ConversationId, Millis>,
) -> Rc<IndexMap<ConversationId, Millis>> {
    let mut merged = own.clone();
    for (chat, at) in new {
        if !against.contains_key(chat) {
            merged.entry(chat.clone()).or_insert(*at);
        }
    }
    Rc::new(merged)
}

/// Unread is unread on either side: the union per chat, oldest first, capped.
fn merge_activity(existing: &Local, incoming: &Local) -> IndexMap<ConversationId, Vec<Millis>> {
    let chats: IndexSet<&ConversationId> = existing
        .unread_activity
        .keys()
        .chain(incoming.unread_activity.keys())
        .collect();
    chats
        .into_iter()
        .filter_map(|chat| {
            let mut times = [incoming, existing]
                .iter()
                .flat_map(|side| side.unread_activity(chat))
                .copied()
                .collect::<Vec<_>>();
            times.sort_unstable();
            times.dedup();
            let excess = times.len().saturating_sub(MAX_UNREAD_ACTIVITY);
            times.drain(..excess);
            (!times.is_empty()).then(|| (chat.clone(), times))
        })
        .collect()
}

/// One chat's entry from both sides. `existing`'s archive wins even when off; a pin or mute it left
/// off is filled from `incoming`.
fn merge_entry(existing: &LocalState, incoming: &LocalState) -> LocalState {
    let draft = if existing.draft.is_some() {
        existing
    } else {
        incoming
    };
    LocalState {
        pinned: existing.pinned || (!existing.archived && incoming.pinned),
        muted: if existing.muted == MuteState::Unmuted {
            incoming.muted
        } else {
            existing.muted
        },
        archived: existing.archived,
        marked_unread: existing.marked_unread || incoming.marked_unread,
        draft: draft.draft.clone(),
        draft_mentions: draft
            .draft
            .as_ref()
            .and_then(|_| draft.draft_mentions.clone()),
    }
}

/// The record `snowdrop.local`.
#[derive(Clone, Copy, Debug)]
pub struct LocalSchema;

fn entries(data: &Json, key: &str) -> impl Iterator<Item = (String, Json)> {
    data.get(key)
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default()
        .into_iter()
}

/// The chats of an object keyed by chat id.
fn chats(data: &Json, key: &str) -> impl Iterator<Item = (ConversationId, Json)> {
    entries(data, key).filter_map(|(id, v)| Some((ConversationId::parse(&id)?, v)))
}

fn chat_times(data: &Json, key: &str) -> Rc<IndexMap<ConversationId, Millis>> {
    Rc::new(
        chats(data, key)
            .filter_map(|(id, at)| Some((id, number(at.as_f64()?))))
            .collect(),
    )
}

fn positive(data: &Json, key: &str) -> impl Iterator<Item = (String, i64)> {
    entries(data, key).filter_map(|(k, v)| Some((k, number(v.as_f64().filter(|n| *n > 0.0)?))))
}

fn parse_entry(raw: &Json) -> Option<LocalState> {
    raw.as_object()?;
    let flag = |key| raw.get(key).and_then(Json::as_bool) == Some(true);
    let draft = raw
        .get("draft")
        .and_then(Json::as_str)
        .filter(|d| !trim(d).is_empty());
    let mentions: Vec<DraftMention> = draft
        .and(raw.get("draftMentions"))
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| {
            Some(DraftMention {
                id: ContactId::from(m.get("id")?.as_str()?),
                label: m.get("label")?.as_str()?.to_owned(),
            })
        })
        .collect();
    let muted = match raw.get("muted") {
        Some(Json::Bool(true)) => MuteState::Forever,
        Some(mute) => mute
            .get("until")
            .and_then(Json::as_f64)
            .map_or(MuteState::Unmuted, |until| MuteState::Until(number(until))),
        None => MuteState::Unmuted,
    };
    Some(LocalState {
        pinned: flag("pinned"),
        muted,
        archived: flag("archived"),
        marked_unread: flag("markedUnread"),
        draft: draft.map(str::to_owned),
        draft_mentions: (!mentions.is_empty()).then_some(mentions),
    })
}

fn write_entry(entry: &LocalState) -> Json {
    let muted = match entry.muted {
        MuteState::Unmuted => Json::from(false),
        MuteState::Forever => Json::from(true),
        MuteState::Until(until) => Json::object([("until", Json::from(until))]),
    };
    let mut fields = vec![
        ("pinned", Json::from(entry.pinned)),
        ("muted", muted),
        ("archived", Json::from(entry.archived)),
    ];
    if entry.marked_unread {
        fields.push(("markedUnread", Json::from(true)));
    }
    if let Some(draft) = &entry.draft {
        fields.push(("draft", Json::from(draft.as_str())));
    }
    if let Some(mentions) = &entry.draft_mentions {
        let mentions = mentions.iter().map(|m| {
            Json::object([
                ("id", Json::from(m.id.as_str())),
                ("label", Json::from(m.label.as_str())),
            ])
        });
        fields.push(("draftMentions", Json::array(mentions)));
    }
    Json::object(fields)
}

fn write_map<K: AsRef<str>, V>(map: &IndexMap<K, V>, value: impl Fn(&V) -> Json) -> Json {
    Json::object(map.iter().map(|(k, v)| (k.as_ref(), value(v))))
}

impl Schema for LocalSchema {
    type Data = Local;

    fn key(&self) -> &'static str {
        "snowdrop.local"
    }

    /// Fields added since are optional, so they need no migration.
    fn version(&self) -> u32 {
        1
    }

    fn defaults(&self) -> Local {
        Local::default()
    }

    fn parse(&self, data: Json) -> Option<Local> {
        data.as_object()?;
        let flag = |key| data.get(key).and_then(Json::as_bool) == Some(true);
        let text = |v: Json| {
            v.as_str()
                .filter(|s| !trim(s).is_empty())
                .map(str::to_owned)
        };
        let recent_stickers = data
            .get("recentStickers")
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(RecentSticker::parse)
            .take(MAX_RECENT_STICKERS)
            .collect();
        let unread_activity = chats(&data, "unreadActivity")
            .filter_map(|(chat, raw)| {
                let times: IndexSet<Millis> = raw
                    .as_array()?
                    .iter()
                    .filter_map(Json::as_f64)
                    .filter(|at| *at > 0.0)
                    .filter_map(whole)
                    .filter_map(|at| Millis::try_from(at).ok())
                    .collect();
                let skip = times.len().saturating_sub(MAX_UNREAD_ACTIVITY);
                let times: Vec<Millis> = times.into_iter().skip(skip).collect();
                (!times.is_empty()).then_some((chat, times))
            })
            .collect();
        Some(Local {
            recent_stickers: Rc::new(recent_stickers),
            custom_emoji: Rc::new(custom_emoji::parse_library(data.get("customEmoji"))),
            conversations: Rc::new(
                chats(&data, "conversations")
                    .filter_map(|(chat, raw)| Some((chat, parse_entry(&raw)?)))
                    .collect(),
            ),
            contact_notes: Rc::new(
                entries(&data, "contactNotes")
                    .filter_map(|(id, note)| Some((ContactId::from(id), text(note)?)))
                    .collect(),
            ),
            reaction_usage: Rc::new(
                positive(&data, "reactionUsage")
                    .filter(|(emoji, _)| utf16_len(emoji) <= MAX_REACTION_UNITS)
                    .collect(),
            ),
            backfill_requested: Rc::new(positive(&data, "backfillRequested").collect()),
            played_voice_notes: Rc::new(positive(&data, "playedVoiceNotes").collect()),
            accepted_chats: chat_times(&data, "acceptedChats"),
            deleted_chats: chat_times(&data, "deletedChats"),
            unread_activity: Rc::new(unread_activity),
            requests_seeded: flag("requestsSeeded"),
            seeded: flag("seeded"),
        })
    }

    fn write(&self, local: &Local) -> Json {
        let number = |n: &i64| Json::from(*n);
        Json::object([
            (
                "recentStickers",
                Json::array(local.recent_stickers.iter().map(RecentSticker::to_json)),
            ),
            (
                "customEmoji",
                Json::array(local.custom_emoji.iter().map(CustomEmoji::to_json)),
            ),
            (
                "conversations",
                write_map(&local.conversations, write_entry),
            ),
            (
                "contactNotes",
                write_map(&local.contact_notes, |n| Json::from(n.as_str())),
            ),
            ("reactionUsage", write_map(&local.reaction_usage, number)),
            (
                "backfillRequested",
                write_map(&local.backfill_requested, number),
            ),
            (
                "playedVoiceNotes",
                write_map(&local.played_voice_notes, number),
            ),
            ("acceptedChats", write_map(&local.accepted_chats, number)),
            ("deletedChats", write_map(&local.deleted_chats, number)),
            (
                "unreadActivity",
                write_map(&local.unread_activity, |times| {
                    Json::array(times.iter().copied())
                }),
            ),
            ("requestsSeeded", Json::from(local.requests_seeded)),
            ("seeded", Json::from(local.seeded)),
        ])
    }
}
