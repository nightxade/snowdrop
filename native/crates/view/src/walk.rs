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

/// The next chat that wants attention, around the end if need be, wherever it is.
pub(crate) fn step_unread(
    mut order: Vec<(Place, ConversationId)>,
    current: Option<&(Place, ConversationId)>,
    forward: bool,
    wants_attention: impl Fn(&ConversationId) -> bool,
) -> Option<(Place, ConversationId)> {
    if !forward {
        order.reverse();
    }
    let start = current
        .and_then(|current| order.iter().position(|at| at == current))
        .unwrap_or(0);
    order.rotate_left(start);
    order.into_iter().find(|(_, chat)| {
        current.is_none_or(|(_, current)| chat != current) && wants_attention(chat)
    })
}
