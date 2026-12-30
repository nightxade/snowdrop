//! Going from chat to chat with the keyboard.

use snowdrop_core::stores::ui::Place;
use snowdrop_domain::ConversationId;

/// The chat after or before `current`, stopping at the ends. Without a current one it is the
/// first or the last.
pub(crate) fn step<'a>(
    order: &[&'a ConversationId],
    current: Option<&ConversationId>,
    forward: bool,
) -> Option<&'a ConversationId> {
    let at = order.iter().position(|chat| Some(*chat) == current);
    let next = match (at, forward) {
        (Some(at), true) => (at + 1).min(order.len() - 1),
        (Some(at), false) => at.saturating_sub(1),
        (None, true) => 0,
        (None, false) => order.len().checked_sub(1)?,
    };
    order.get(next).copied()
}

/// The next chat that wants attention, around the end if need be, wherever it is. With none open
/// in the place on screen, the place's own come first.
pub(crate) fn step_unread(
    mut order: Vec<(Place, ConversationId)>,
    on_screen: &Place,
    current: Option<&ConversationId>,
    forward: bool,
    wants_attention: impl Fn(&ConversationId) -> bool,
) -> Option<(Place, ConversationId)> {
    if !forward {
        order.reverse();
    }
    let is_start = |(place, chat): &(Place, ConversationId)| {
        place == on_screen && current.is_none_or(|current| chat == current)
    };
    let start = order.iter().position(is_start).unwrap_or(0);
    order.rotate_left(start);
    let mut others = order.into_iter().filter(|(_, chat)| Some(chat) != current);
    others.find(|(_, chat)| wants_attention(chat))
}
