//! Where backfilled messages that are not older than everything stored go: the history that
//! arrives after this computer was linked again was sent between what is stored and what has come
//! in since.
//!
//! Nothing stored is renumbered or reordered. A message goes where the fewest stored messages are
//! on the wrong side of it by send time (one sender's wrong clock therefore doesn't drag others to
//! it), and takes a seq between its two neighbours, or a new highest one past the end.

use std::collections::{BTreeMap, HashMap};

use snowdrop_domain::{ConversationId, Message, MessageId, Seq};

use crate::HistoryError;
use crate::rows::{Ctx, From};

/// Room left between two messages placed in one gap; small enough to nest later pages under them.
const STEP: f64 = 1.0 / (1u32 << 20) as f64;
/// How many stored messages older than all to be placed end the walk back through a timeline.
const MARGIN: usize = 8;
const WALK: usize = 64;

/// The seqs of those `fresh` messages (new to the store) that go between or after what is stored;
/// the rest are older than everything in their chat, and are numbered below as any backfill is.
pub(crate) fn plan(
    ctx: &mut Ctx<'_>,
    fresh: &[&Message],
    highest: f64,
) -> Result<HashMap<MessageId, f64>, HistoryError> {
    let mut max = highest;
    let mut plan = HashMap::new();
    // In the order first seen, which is the order new highest seqs are handed out in.
    let mut chats: Vec<(&ConversationId, Vec<&Message>)> = Vec::new();
    let mut places = HashMap::new();
    for &message in fresh {
        let at = *places
            .entry(&message.conversation_id)
            .or_insert(chats.len());
        match chats.get_mut(at) {
            Some((_, list)) => list.push(message),
            None => chats.push((&message.conversation_id, vec![message])),
        }
    }
    for (chat, messages) in chats {
        let Some(oldest) = ctx.page(chat, From::Oldest, 1)?.pop() else {
            continue;
        };
        let later: Vec<&Message> = messages
            .into_iter()
            .filter(|m| m.sent_at >= oldest.sent_at)
            .collect();
        let Some(earliest) = later.iter().map(|m| m.sent_at).min() else {
            continue;
        };
        let mut tail = ctx.page(chat, From::Newest, WALK)?;
        while !(tail.len() >= MARGIN && tail[..MARGIN].iter().all(|m| m.sent_at < earliest)) {
            let Some(before) = tail.first().and_then(|m| m.seq) else {
                break;
            };
            let mut older = ctx.page(chat, From::Before(before), WALK)?;
            if older.is_empty() {
                break;
            }
            older.append(&mut tail);
            tail = older;
        }
        let stored: Vec<(i64, Option<f64>)> = tail
            .iter()
            .map(|m| (m.sent_at, m.seq.map(Seq::get)))
            .collect();
        let sent: Vec<i64> = later.iter().map(|m| m.sent_at).collect();
        let seqs = place(&stored, &sent, || {
            max += 1.0;
            max
        });
        plan.extend(later.iter().zip(seqs).map(|(m, seq)| (m.id.clone(), seq)));
    }
    Ok(plan)
}

/// The seq for each of `fresh` (send times, in input order), none older than the oldest stored one.
///
/// `tail` is the newest end of the chat as stored, `(sent_at, seq)` in seq order, reaching back
/// past everything in `fresh`; `append` hands out a new highest seq.
fn place(tail: &[(i64, Option<f64>)], fresh: &[i64], mut append: impl FnMut() -> f64) -> Vec<f64> {
    let mut by_time: Vec<usize> = (0..fresh.len()).collect();
    by_time.sort_by_key(|&i| fresh[i]);
    // Position in `tail` to the messages going just before it, in position order.
    let mut gaps: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in by_time {
        let sent = fresh[index];
        // cost(k): stored before position k sent later, plus stored from k on sent no later.
        let mut cost = tail.iter().filter(|m| m.0 <= sent).count();
        let (mut best, mut at) = (cost, 0);
        for (i, m) in tail.iter().enumerate() {
            if m.0 <= sent {
                cost -= 1;
            } else {
                cost += 1;
            }
            if cost <= best {
                (best, at) = (cost, i + 1);
            }
        }
        gaps.entry(at).or_default().push(index);
    }
    let mut seqs = vec![0.0; fresh.len()];
    for (at, indexes) in gaps {
        let before = at.checked_sub(1).and_then(|i| tail[i].1);
        let Some(after) = tail.get(at).and_then(|m| m.1) else {
            for index in indexes {
                seqs[index] = append();
            }
            continue;
        };
        let count = indexes.len();
        let step = STEP.min((after - before.unwrap_or(after - 1.0)) / number(count + 1));
        for (i, index) in indexes.into_iter().enumerate() {
            seqs[index] = after - number(count - i) * step;
        }
    }
    seqs
}

/// A batch's size as a float.
fn number(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}
