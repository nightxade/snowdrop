//! Keeping the sidebar's preview of a chat true.

use std::collections::HashSet;
use std::rc::Rc;

use snowdrop_domain::{ConversationId, Message, MessageId};

use super::App;
use crate::error::Result;

/// Takes messages that are no longer in the history out of the rest of the app: the loaded window,
/// the unread count, and the preview, where the newest that remains takes over.
pub async fn take_out(app: &App, gone: &[Message]) -> Result<()> {
    let stores = &app.stores;
    let me = app.self_id();
    let ids: HashSet<&MessageId> = gone.iter().map(|m| &m.id).collect();
    let mut chats: Vec<&ConversationId> = gone.iter().map(|m| &m.conversation_id).collect();
    chats.sort_unstable();
    chats.dedup();
    for chat in &chats {
        let here: Vec<MessageId> = gone
            .iter()
            .filter(|m| m.conversation_id == **chat)
            .map(|m| m.id.clone())
            .collect();
        stores.messages.update(|m| m.remove(chat, &here));
    }
    if let Some(me) = me {
        let take_off = |m: &Message| stores.conversations.update(|c| c.apply_removal(m, &me));
        gone.iter().for_each(take_off);
    }
    for chat in chats {
        let shown = shown(app, chat).filter(|id| ids.contains(id));
        if let Some(shown) = shown {
            replace(app, chat, &shown).await?;
        }
    }
    Ok(())
}

fn shown(app: &App, chat: &ConversationId) -> Option<MessageId> {
    let conversations = app.stores.conversations.get();
    conversations.last_message(chat).map(|m| m.id.clone())
}

/// `gone` is no longer in the history: where it was the preview, the newest that remains is.
pub async fn replace(app: &App, chat: &ConversationId, gone: &MessageId) -> Result<()> {
    let next = newest(app, chat).await?;
    let conversations = &app.stores.conversations;
    conversations.update(|c| c.replace_latest(chat, gone, next));
    Ok(())
}

/// A send has settled in its real place, which can be before a reply that came meanwhile, even if
/// a copy of it synced from the server was shown as the newest.
pub async fn settle_after_send(app: &App, sent: &Message) -> Result<()> {
    let chat = &sent.conversation_id;
    let shows_it = shown(app, chat).as_ref() == Some(&sent.id);
    if shows_it
        && let Some(newest) = newest(app, chat).await?
        && newest.id != sent.id
    {
        let conversations = &app.stores.conversations;
        conversations.update(|c| c.replace_latest(chat, &sent.id, Some(newest)));
    }
    Ok(())
}

/// A message changed (an edit, a deletion for everyone, or one of these taken back): its preview
/// changes too, unless the preview has moved on.
pub fn follow(app: &App, chat: &ConversationId, id: &MessageId, change: impl FnOnce(&mut Message)) {
    let conversations = &app.stores.conversations;
    let shown = conversations.get().last_message(chat).cloned();
    if let Some(mut shown) = shown.filter(|m| m.id == *id) {
        change(Rc::make_mut(&mut shown));
        conversations.update(|c| c.note_latest(shown));
    }
}

pub(super) async fn newest(app: &App, chat: &ConversationId) -> Result<Option<Rc<Message>>> {
    let chat = chat.clone();
    let newest = app.archive.run(move |h| h.latest_preview(&chat)).await?;
    Ok(newest.map(Rc::new))
}
