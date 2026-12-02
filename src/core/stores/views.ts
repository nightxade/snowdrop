/**
 * View models that combine several stores. Memoised on the identities of
 * their inputs so they're safe to use as React selectors without churn.
 */
import type { ConversationId, ConversationView } from '@/core/domain';
import { isMuted, type ConversationsState, type UnreadState } from './conversations';
import { DEFAULT_LOCAL_CONVERSATION, type LocalState } from './local';

type ById = ConversationsState['byId'];
type LocalById = LocalState['conversations'];

const viewsCache = new WeakMap<ById, WeakMap<LocalById, ConversationView[]>>();
const organisationCache = new WeakMap<LocalById, LocalById>();
let lastOrganisation: LocalById = {};
let lastViews: ConversationView[] = [];

const sameFields = (a: object, b: object): boolean => {
  const keys = Object.keys(a) as (keyof typeof a)[];
  return keys.length === Object.keys(b).length && keys.every((k) => Object.is(a[k], b[k]));
};

/**
 * The local state of every conversation without the drafts, which change on every keystroke and
 * show in no view (read a draft through `localSelectors.draft`). An entry that did not change keeps
 * its identity, and so does the whole map when nothing but drafts changed: a hook that selects this
 * re-renders (and recomputes) only for what the views show.
 */
export function localOrganisation(local: LocalById): LocalById {
  const cached = organisationCache.get(local);
  if (cached) return cached;
  const next: LocalById = {};
  let reused = true;
  let size = 0;
  for (const [id, state] of Object.entries(local)) {
    const { draft: _draft, draftMentions: _mentions, ...rest } = state;
    // A chat with only a draft is, to the views, a chat with nothing local.
    if (sameFields(rest, DEFAULT_LOCAL_CONVERSATION)) continue;
    size++;
    const previous = lastOrganisation[id as ConversationId];
    const entry = previous && sameFields(previous, rest) ? previous : rest;
    if (entry !== previous) reused = false;
    next[id as ConversationId] = entry;
  }
  const result = reused && size === Object.keys(lastOrganisation).length ? lastOrganisation : next;
  lastOrganisation = result;
  organisationCache.set(local, result);
  return result;
}

/**
 * Every conversation with its local state (drafts apart, see `localOrganisation`), most recent
 * activity first (archived included). A conversation whose own state did not change keeps its view
 * object, and the list keeps its identity when no view changed.
 */
export function selectConversationViews(byId: ById, local: LocalById): ConversationView[] {
  const organisation = localOrganisation(local);
  let inner = viewsCache.get(byId);
  if (!inner) {
    inner = new WeakMap();
    viewsCache.set(byId, inner);
  }
  let views = inner.get(organisation);
  if (!views) {
    const previous = new Map(lastViews.map((v) => [v.id, v]));
    views = Object.values(byId)
      .map((c) => {
        const view = { ...c, ...(organisation[c.id] ?? DEFAULT_LOCAL_CONVERSATION) };
        const old = previous.get(c.id);
        return old && sameFields(old, view) ? old : view;
      })
      .sort((a, b) => b.lastActivityAt - a.lastActivityAt || a.title.localeCompare(b.title));
    if (views.length === lastViews.length && views.every((v, i) => v === lastViews[i]))
      views = lastViews;
    inner.set(organisation, views);
    lastViews = views;
  }
  return views;
}

export function selectConversationView(
  byId: ById,
  local: LocalById,
  id: ConversationId,
): ConversationView | undefined {
  const conversation = byId[id];
  return conversation
    ? { ...conversation, ...(local[id] ?? DEFAULT_LOCAL_CONVERSATION) }
    : undefined;
}

/** What one conversation contributes to the badges (see `attentionOf`). */
export interface Attention extends UnreadState {
  /** Something unread that isn't muted: the unread dot. */
  hasUnread: boolean;
}

/**
 * The one rule for "does this conversation want attention", used by every
 * badge, dot and "next unread" stop. Mentions always count, muted or not. A
 * muted conversation adds no unread count and no dot for what arrived in it,
 * but one the user marked unread by hand still shows that mark (a dot, in the
 * row's muted styling) and adds no count. One that is not muted and has
 * nothing unread counts as one when marked (unless a mention already says so).
 */
export function attentionOf(
  unread: UnreadState | undefined,
  muted: boolean,
  markedUnread: boolean,
): Attention {
  const mentions = unread?.mentions ?? 0;
  if (muted) return { count: 0, mentions, hasUnread: markedUnread && mentions === 0 };
  const count = unread?.count ?? 0;
  if (count > 0) return { count, mentions, hasUnread: true };
  if (markedUnread && mentions === 0) return { count: 1, mentions, hasUnread: true };
  return { count: 0, mentions, hasUnread: false };
}

/** Whether the conversation shows any indicator at all (a dot, a count or a mention). */
export function needsAttention(attention: Attention): boolean {
  return attention.hasUnread || attention.mentions > 0;
}

/**
 * Sum of unread across conversations; muted ones don't add to the count
 * (mentions always do). A conversation the user marked unread that has
 * nothing unread counts as one. Archived conversations count for nothing,
 * as in Signal Desktop's badge.
 */
export function totalUnread(
  unread: ConversationsState['unread'],
  local: LocalById,
  ids: readonly ConversationId[],
  now: number,
): Attention {
  let count = 0;
  let mentions = 0;
  let hasUnread = false;
  for (const id of ids) {
    const state = local[id] ?? DEFAULT_LOCAL_CONVERSATION;
    if (state.archived) continue;
    const one = attentionOf(unread[id], isMuted(state.muted, now), state.markedUnread === true);
    count += one.count;
    mentions += one.mentions;
    if (one.hasUnread) hasUnread = true;
  }
  return { count, mentions, hasUnread };
}

/** The earliest future moment a timed mute ends (ms), or null: when `totalUnread` changes on its own. */
export function nextMuteEnd(local: LocalById, now: number): number | null {
  let next: number | null = null;
  for (const state of Object.values(local)) {
    if (state.archived || typeof state.muted === 'boolean') continue;
    if (state.muted.until > now && (next === null || state.muted.until < next))
      next = state.muted.until;
  }
  return next;
}

/**
 * The conversations among `ids` with something unread (or marked unread),
 * muted or not. Archived ones are included only when asked: Signal Desktop's
 * "mark all as read" for a chat folder clears them too, but offers the action
 * only when a chat that can be counted (not archived) is unread.
 */
export function unreadConversationIds(
  unread: ConversationsState['unread'],
  local: LocalById,
  ids: readonly ConversationId[],
  { includeArchived = false }: { includeArchived?: boolean } = {},
): ConversationId[] {
  return ids.filter((id) => {
    const state = local[id] ?? DEFAULT_LOCAL_CONVERSATION;
    if (state.archived && !includeArchived) return false;
    return (unread[id]?.count ?? 0) > 0 || state.markedUnread === true;
  });
}
