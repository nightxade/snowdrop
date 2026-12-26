//! The line for a contact whose profile name changed. Only a change from a name already held to a
//! different one counts: learning a name for the first time says nothing happened.

use icu_normalizer::ComposingNormalizerBorrowed;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::{ConversationKind, Millis};
use snowdrop_domain::message::{MessageKind, MessageStatus};
use snowdrop_domain::text::{is_space, strip_bidi_controls};
use snowdrop_domain::timeline_lines::profile_change_text;
use snowdrop_domain::{ContactId, ConversationId, Message, MessageId};

/// Names are compared as people see them: composed, trimmed, inner space collapsed.
fn normalise(name: Option<&str>) -> String {
    let composed = ComposingNormalizerBorrowed::new_nfc().normalize(name.unwrap_or_default());
    let words: Vec<&str> = composed.split(is_space).filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// FNV-1a over UTF-16 units: short and stable, so ids never carry the names.
fn digest(text: &str) -> String {
    let hash = text.encode_utf16().fold(0x811c_9dc5_u32, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    });
    format!("{hash:x}")
}

/// The direct chat with them, then every group they share with the user.
fn chats_with<'a>(
    who: &ContactId,
    conversations: impl IntoIterator<Item = &'a Conversation> + Clone,
) -> Vec<ConversationId> {
    let direct = ConversationId::direct(who);
    let own = conversations.clone().into_iter().filter(|c| c.id == direct);
    let groups = conversations
        .into_iter()
        .filter(|c| c.kind == ConversationKind::Group && !c.left && c.member_ids.contains(who));
    own.chain(groups).map(|c| c.id.clone()).collect()
}

pub fn contact_change_lines<'a>(
    previous: Option<&Contact>,
    next: &Contact,
    conversations: impl IntoIterator<Item = &'a Conversation> + Clone,
    self_id: Option<&ContactId>,
    now: Millis,
) -> Vec<Message> {
    let Some(previous) = previous else {
        return Vec::new();
    };
    if next.is_self || self_id == Some(&next.id) {
        return Vec::new();
    }
    let before = normalise(previous.profile_name.as_deref());
    let after = normalise(next.profile_name.as_deref());
    // A listing older than the one held (a stale cache answering late) is no change.
    let stale = next
        .avatar_version
        .zip(previous.avatar_version)
        .is_some_and(|(next, previous)| next < previous);
    if before.is_empty() || after.is_empty() || before == after || stale {
        return Vec::new();
    }
    let saved = (Some(&next.name) != next.profile_name.as_ref()
        && Some(&next.name) != next.number.as_ref())
    .then(|| strip_bidi_controls(&next.name));
    let text = profile_change_text(
        &strip_bidi_controls(&before),
        &strip_bidi_controls(&after),
        saved.as_deref(),
    );
    // The id depends on the chat, the two names and the profile's own update time, never on when
    // it was noticed: the same change seen again is the same line.
    let tag = format!("profile-name:{}", digest(&format!("{before}\0{after}")));
    let id_at = next.avatar_version.unwrap_or(0);
    chats_with(&next.id, conversations)
        .into_iter()
        .map(|chat| Message {
            id: MessageId::system(&next.id, id_at, &format!("{tag}:{chat}")),
            status: MessageStatus::Sent,
            kind: MessageKind::System,
            system_text: Some(text.clone()),
            previewless: true,
            ..Message::new(chat, next.id.clone(), now)
        })
        .collect()
}
