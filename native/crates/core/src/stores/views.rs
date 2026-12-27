//! What the sidebar and the rail show, put together from several stores.

use std::cmp::Ordering;
use std::fmt;
use std::rc::Rc;

use icu_collator::options::CollatorOptions;
use icu_collator::{Collator, CollatorBorrowed};
use icu_locale_core::Locale;
use indexmap::IndexMap;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::{Conversation, LocalState, MuteState};
use snowdrop_domain::ids::Millis;

use super::conversations::{Conversations, Unread, is_muted};

/// The local state of every chat, as [`super::local::Local::conversations`] gives it.
pub type LocalById = IndexMap<ConversationId, LocalState>;

/// How one locale orders titles.
pub struct TitleOrder(CollatorBorrowed<'static>);

impl fmt::Debug for TitleOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TitleOrder")
    }
}

impl TitleOrder {
    /// `None` if `locale` is not a locale name.
    pub fn new(locale: &str) -> Option<Self> {
        let locale = Locale::try_from_str(locale).ok()?;
        Collator::try_new((&locale).into(), CollatorOptions::default())
            .ok()
            .map(Self)
    }

    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        self.0.compare(a, b)
    }
}

/// What this device arranged for a chat and the list shows. Drafts are left out: they change with
/// every key and show in no row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Organisation {
    pub pinned: bool,
    pub muted: MuteState,
    pub archived: bool,
    pub marked_unread: bool,
}

impl Organisation {
    pub fn of(local: Option<&LocalState>) -> Self {
        local.map_or_else(Self::default, |l| Self {
            pinned: l.pinned,
            muted: l.muted,
            archived: l.archived,
            marked_unread: l.marked_unread,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub conversation: Rc<Conversation>,
    pub local: Organisation,
}

/// Every chat, archived ones too, the latest activity first.
pub fn conversation_rows(
    conversations: &Conversations,
    local: &LocalById,
    order: &TitleOrder,
) -> Vec<Row> {
    let mut rows: Vec<Row> = conversations
        .all()
        .map(|c| Row {
            conversation: Rc::clone(c),
            local: Organisation::of(local.get(&c.id)),
        })
        .collect();
    rows.sort_by(|a, b| {
        let (a, b) = (&a.conversation, &b.conversation);
        b.last_activity_at
            .cmp(&a.last_activity_at)
            .then_with(|| order.0.compare(&a.title, &b.title))
    });
    rows
}

/// What one chat adds to the badges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attention {
    pub count: u32,
    pub mentions: u32,
    /// Something unread that is not muted: the dot.
    pub has_unread: bool,
}

impl Attention {
    /// Whether the chat shows any indicator at all.
    pub fn is_needed(self) -> bool {
        self.has_unread || self.mentions > 0
    }
}

/// The one rule for every badge, dot and "next unread" stop. Mentions always count. A muted chat
/// adds no count and no dot for what arrived, but one marked unread by hand still shows a dot.
/// An unmuted one with nothing unread counts as one when marked, unless a mention already says so.
pub fn attention_of(unread: Unread, muted: bool, marked_unread: bool) -> Attention {
    let Unread { count, mentions } = unread;
    let marked = marked_unread && mentions == 0;
    let (count, has_unread) = if muted {
        (0, marked)
    } else if count > 0 {
        (count, true)
    } else {
        (u32::from(marked), marked)
    };
    Attention {
        count,
        mentions,
        has_unread,
    }
}

/// The sum over `chats`. Archived ones count for nothing.
pub fn total_unread<'a>(
    conversations: &Conversations,
    local: &LocalById,
    chats: impl IntoIterator<Item = &'a ConversationId>,
    now: Millis,
) -> Attention {
    let mut total = Attention::default();
    for chat in chats {
        let state = Organisation::of(local.get(chat));
        if state.archived {
            continue;
        }
        let one = attention_of(
            conversations.unread(chat),
            is_muted(state.muted, now),
            state.marked_unread,
        );
        total.count += one.count;
        total.mentions += one.mentions;
        total.has_unread |= one.has_unread;
    }
    total
}

/// When the next timed mute ends, which changes [`total_unread`] with no store changing.
pub fn next_mute_end(local: &LocalById, now: Millis) -> Option<Millis> {
    local
        .values()
        .filter_map(|state| match state.muted {
            MuteState::Until(until) if !state.archived && until > now => Some(until),
            _ => None,
        })
        .min()
}

/// The chats among `chats` with something unread or marked unread, muted or not.
pub fn unread_conversations<'a>(
    conversations: &Conversations,
    local: &LocalById,
    chats: impl IntoIterator<Item = &'a ConversationId>,
    include_archived: bool,
) -> Vec<ConversationId> {
    chats
        .into_iter()
        .filter(|chat| {
            let state = Organisation::of(local.get(*chat));
            (include_archived || !state.archived)
                && (conversations.unread(chat).count > 0 || state.marked_unread)
        })
        .cloned()
        .collect()
}
