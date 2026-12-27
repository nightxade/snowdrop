//! What waits in the chats that are not open.

use snowdrop_core::services::Stores;
use snowdrop_core::stores::conversations::is_muted;
use snowdrop_domain::conversation::MuteState;
use snowdrop_domain::ids::Millis;

/// Whether another chat than the open one has something new, or was marked as unread. In a muted
/// one only mentions count.
pub fn waits_elsewhere(stores: &Stores, now: Millis) -> bool {
    let (ui, chats, local) = (
        stores.ui.get(),
        stores.conversations.get(),
        stores.local.get(),
    );
    chats.all().any(|chat| {
        if ui.selected() == Some(&chat.id) {
            return false;
        }
        let state = local.conversation(&chat.id);
        let muted = state.map_or(MuteState::Unmuted, |state| state.muted);
        let is_marked = state.is_some_and(|state| state.marked_unread);
        let unread = chats.unread(&chat.id);
        unread.mentions > 0 || (!is_muted(muted, now) && (unread.count > 0 || is_marked))
    })
}
