/**
 * Where backfilled messages that are NOT older than everything stored go: the history that arrives after
 * this computer was linked again was sent between what is stored and what has come in since.
 *
 * Nothing stored is renumbered or reordered. A message goes where the fewest stored messages are on the wrong
 * side of it by send time (one sender's wrong clock therefore doesn't drag others to it), and takes a seq
 * between its two neighbours, or a new highest one past the end.
 */

import type { ConversationId, Message, MessageId } from '@/core/domain';
import type { PageQuery } from './MessageRepository';

/** Room left between two messages placed in one gap; small enough to nest later pages under them. */
const STEP = 2 ** -20;

/** How many stored messages older than all to be placed end the walk back through a timeline. */
export const PLACE_MARGIN = 8;
const WALK = 64;

interface Stored {
  sentAt: number;
  seq?: number | undefined;
}

type Page = (conversationId: ConversationId, query: PageQuery) => Promise<Message[]>;

/**
 * The seqs of those `fresh` messages (new to the repository) that go between or after what is stored; the
 * rest are older than everything in their conversation, and are numbered below as any backfill is.
 */
export async function planBackfill(
  page: Page,
  fresh: readonly Message[],
  highestSeq: number,
): Promise<Map<MessageId, number>> {
  let max = highestSeq;
  const plan = new Map<MessageId, number>();
  const byConversation = new Map<ConversationId, Message[]>();
  for (const message of fresh) {
    const list = byConversation.get(message.conversationId);
    if (list) list.push(message);
    else byConversation.set(message.conversationId, [message]);
  }
  for (const [conversationId, messages] of byConversation) {
    const [oldest] = await page(conversationId, { after: -Infinity, limit: 1 });
    if (!oldest) continue;
    const later = messages.filter((m) => m.sentAt >= oldest.sentAt);
    if (later.length === 0) continue;
    const earliest = Math.min(...later.map((m) => m.sentAt));
    let tail = await page(conversationId, { limit: WALK });
    const reachesBack = () =>
      tail.length >= PLACE_MARGIN && tail.slice(0, PLACE_MARGIN).every((m) => m.sentAt < earliest);
    while (!reachesBack()) {
      const before = tail[0]?.seq;
      const older = before === undefined ? [] : await page(conversationId, { before, limit: WALK });
      if (older.length === 0) break;
      tail = [...older, ...tail];
    }
    const seqs = placeBackfill(tail, later, () => ++max);
    later.forEach((m, i) => {
      const seq = seqs[i];
      if (seq !== undefined) plan.set(m.id, seq);
    });
  }
  return plan;
}

/**
 * The seq for each of `fresh` (in input order), none older than the oldest stored message.
 *
 * `tail` is the newest end of the conversation as stored, in seq order, reaching back past everything in
 * `fresh`; `append` hands out a new highest seq.
 */
export function placeBackfill(
  tail: readonly Stored[],
  fresh: readonly Stored[],
  append: () => number,
): number[] {
  const bySentAt = fresh
    .map((m, index) => ({ sentAt: m.sentAt, index }))
    .sort((a, b) => a.sentAt - b.sentAt);
  const gaps = new Map<number, number[]>();
  for (const { sentAt, index } of bySentAt) {
    // cost(k): stored before position k that were sent later, plus stored from k on that were sent no later.
    let cost = tail.filter((m) => m.sentAt <= sentAt).length;
    let best = cost;
    let at = 0;
    tail.forEach((m, i) => {
      cost += m.sentAt <= sentAt ? -1 : 1;
      if (cost <= best) {
        best = cost;
        at = i + 1;
      }
    });
    const gap = gaps.get(at);
    if (gap) gap.push(index);
    else gaps.set(at, [index]);
  }
  const seqs = new Array<number>(fresh.length);
  // Ascending positions, so what is appended keeps its order.
  for (const [at, indexes] of [...gaps].sort(([a], [b]) => a - b)) {
    const before = tail[at - 1]?.seq;
    const after = tail[at]?.seq;
    if (after === undefined) {
      for (const index of indexes) seqs[index] = append();
      continue;
    }
    const step = Math.min(STEP, (after - (before ?? after - 1)) / (indexes.length + 1));
    indexes.forEach((index, i) => {
      seqs[index] = after - (indexes.length - i) * step;
    });
  }
  return seqs;
}
