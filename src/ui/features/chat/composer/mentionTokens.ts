/**
 * Mentions in a plain textarea.
 *
 * The composer shows a mention as readable text ("@Mira Okafor") and keeps
 * a list of the mentions it inserted. On send, every occurrence of a known
 * label becomes Signal's U+FFFC placeholder and its id joins `mentionIds`
 * in document order — exactly what SendService.compose expects. A label the
 * user has edited no longer matches and is sent as the text it now is.
 */
import { MENTION_PLACEHOLDER } from '@/core/domain';

export interface MentionToken {
  id: string;
  /** Includes the "@". */
  label: string;
}

/**
 * The id of an entry that holds a place in the per-occurrence list without being a mention: a
 * label typed (or pasted) by hand. It keeps the pairing of the picks after it, and is sent as text.
 */
export const NO_MENTION = '';

/** How many removed mentions are kept to come back by undo, redo, paste or drop. */
export const MAX_STASHED_MENTIONS = 20;

/** A mention whose text went away, with where it stood, kept in case the same text comes back. */
export interface StashedMention {
  token: MentionToken;
  at: number;
}

/** The tokens of a draft with the mentions removed from its text. */
export interface MentionState {
  tokens: readonly MentionToken[];
  stash: readonly StashedMention[];
}

/** What a text change replaced, in the old text (`end` exclusive). */
export interface EditRange {
  start: number;
  end: number;
}

/**
 * What is known about an edit at the time it happens: the exact range a programmatic replace
 * covered, or the field's selection before the user's change and its caret after it.
 */
export type EditHint =
  | { kind: 'range'; start: number; end: number }
  | {
      kind: 'selection';
      start: number;
      end: number;
      caret: number;
      /** The `inputType` of the `beforeinput` that preceded the change, when known. */
      inputType?: string;
    };

/** The kinds of change that may bring a removed mention back: undo, redo, paste and drop. */
const RESTORING_INPUT_TYPES: ReadonlySet<string> = new Set([
  'historyUndo',
  'historyRedo',
  'insertFromPaste',
  'insertFromDrop',
]);

/**
 * Whether the change may restore a mention that was removed earlier: only an undo, a redo, a paste
 * or a drop of that text, never typing the same label by hand (that would notify someone the user
 * took out). With no hint, or no known input type, nothing is restored.
 */
export function restoresMentions(hint: EditHint | undefined): boolean {
  return (
    hint?.kind === 'selection' &&
    hint.inputType !== undefined &&
    RESTORING_INPUT_TYPES.has(hint.inputType)
  );
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/gu, '\\$&');
}

/** Replaces known mention labels with placeholders; returns the ids in order. */
export function encodeMentions(
  text: string,
  tokens: readonly MentionToken[],
): { text: string; mentionIds: string[] } {
  // Ids per label in token order: the n-th occurrence of a label takes the n-th id, so two people
  // who share a name keep their own mentions.
  const byLabel = new Map<string, string[]>();
  for (const t of tokens) {
    if (t.label.length <= 1) continue;
    const ids = byLabel.get(t.label);
    if (ids) ids.push(t.id);
    else byLabel.set(t.label, [t.id]);
  }
  if (byLabel.size === 0) return { text, mentionIds: [] };
  // Longest first so "@Sam Lee" wins over "@Sam"; a label must end at a word boundary.
  const labels = [...byLabel.keys()].sort((a, b) => b.length - a.length).map(escapeRegExp);
  const pattern = new RegExp(`(?:${labels.join('|')})(?![\\p{L}\\p{N}_])`, 'gu');
  const mentionIds: string[] = [];
  const used = new Map<string, number>();
  const out = text.replace(pattern, (label) => {
    const ids = byLabel.get(label) as string[];
    const n = used.get(label) ?? 0;
    used.set(label, n + 1);
    // Past the last id (a label pasted by something that did not go through the draft) the last
    // id is reused. A "no token" entry is a typed occurrence: it stays the text it is.
    const id = ids[Math.min(n, ids.length - 1)] as string;
    if (id === NO_MENTION) return label;
    mentionIds.push(id);
    return MENTION_PLACEHOLDER;
  });
  return { text: out, mentionIds };
}

interface Occurrence {
  label: string;
  start: number;
  end: number;
}

/** Where known labels occur in `text`, longest label first at a place, ending at a word boundary. */
function occurrences(text: string, labels: ReadonlySet<string>): Occurrence[] {
  if (labels.size === 0) return [];
  const sorted = [...labels].sort((a, b) => b.length - a.length).map(escapeRegExp);
  const pattern = new RegExp(`(?:${sorted.join('|')})(?![\\p{L}\\p{N}_])`, 'gu');
  return [...text.matchAll(pattern)].map((m) => ({
    label: m[0],
    start: m.index,
    end: m.index + m[0].length,
  }));
}

function fits(prev: string, next: string, start: number, end: number): boolean {
  if (start < 0 || end < start || end > prev.length) return false;
  const rest = prev.length - end;
  return (
    next.length >= start + rest &&
    next.startsWith(prev.slice(0, start)) &&
    next.endsWith(prev.slice(end))
  );
}

/**
 * The range of `prev` the change to `next` replaced, from what the field knew when it happened;
 * undefined when the hint does not fit the two texts (then the caller diffs them instead).
 */
export function resolveEditRange(
  prev: string,
  next: string,
  hint: EditHint | undefined,
): EditRange | undefined {
  if (!hint) return undefined;
  let start = hint.start;
  let end = hint.end;
  if (hint.kind === 'selection' && start === end) {
    // No selection: typing or pasting at the caret, Backspace before it, Delete after it.
    const caret = hint.caret;
    if (caret < start) start = caret;
    else if (caret === start && prev.length > next.length)
      end = start + (prev.length - next.length);
  }
  return fits(prev, next, start, end) ? { start, end } : undefined;
}

/** The common-prefix/suffix guess at what changed, for edits whose real range is unknown. */
function diffRange(prev: string, next: string): EditRange {
  let prefix = 0;
  const shortest = Math.min(prev.length, next.length);
  while (prefix < shortest && prev[prefix] === next[prefix]) prefix++;
  let suffix = 0;
  while (
    suffix < shortest - prefix &&
    prev[prev.length - 1 - suffix] === next[next.length - 1 - suffix]
  ) {
    suffix++;
  }
  return { start: prefix, end: prev.length - suffix };
}

function groupByLabel(tokens: readonly MentionToken[]): Map<string, MentionToken[]> {
  const groups = new Map<string, MentionToken[]>();
  for (const t of tokens) {
    const group = groups.get(t.label);
    if (group) group.push(t);
    else groups.set(t.label, [t]);
  }
  return groups;
}

function flatten(groups: ReadonlyMap<string, readonly MentionToken[]>): MentionToken[] {
  return [...groups.values()].flat();
}

function sameList<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

/** The newest `MAX_STASHED_MENTIONS`. */
function bounded(stash: StashedMention[]): StashedMention[] {
  return stash.length > MAX_STASHED_MENTIONS ? stash.slice(-MAX_STASHED_MENTIONS) : stash;
}

/**
 * The mentions of a draft after its text changed from `prev` to `next`. Tokens are kept in the
 * order of their label's occurrences (the n-th occurrence of a label is the n-th entry with that
 * label; a typed occurrence holds its place as a "no token" entry), so a mention deleted or edited
 * in the text loses its own token and the people still mentioned keep theirs.
 *
 * `range` is what the edit really replaced in `prev` (the textarea's selection); without it the
 * change is guessed by diffing the texts. A removed token is stashed with where it stood; when its
 * label comes back by an undo, a redo, a paste or a drop (`restore`, see `restoresMentions`) the
 * stashed token is restored in place of a plain occurrence; typed text never restores one.
 * Nothing is restored by a pick (see `pickMention`).
 */
export function reconcileMentions(
  prev: string,
  next: string,
  state: MentionState,
  range?: EditRange,
  restore = false,
): MentionState {
  if (prev === next) return state;
  const groups = groupByLabel(state.tokens);
  const labels = new Set(
    [...state.tokens, ...state.stash.map((s) => s.token)]
      .filter((t) => t.label.length > 1)
      .map((t) => t.label),
  );
  if (labels.size === 0) return state;
  const changed = range && fits(prev, next, range.start, range.end) ? range : diffRange(prev, next);
  const shift = next.length - prev.length;
  const nextOccurrences = occurrences(next, labels);
  const stillThere = new Set(nextOccurrences.map((o) => `${o.label}@${o.start}`));
  const carried = new Map<string, MentionToken>();
  const stash = [...state.stash];
  const seen = new Map<string, number>();
  for (const o of occurrences(prev, labels)) {
    const n = seen.get(o.label) ?? 0;
    seen.set(o.label, n + 1);
    const entry = groups.get(o.label)?.[n] ?? { id: NO_MENTION, label: o.label };
    const touched = o.start < changed.end && o.end > changed.start;
    const moved = o.end <= changed.start ? o.start : o.start + shift;
    if (!touched && stillThere.has(`${o.label}@${moved}`)) {
      carried.set(`${o.label}@${moved}`, entry);
    } else if (entry.id !== NO_MENTION) {
      const at = o.start < changed.start ? o.start : o.start >= changed.end ? moved : changed.start;
      stash.push({ token: entry, at });
    }
  }
  const rebuilt = new Map<string, MentionToken[]>();
  for (const label of labels) if (groups.has(label)) rebuilt.set(label, []);
  for (const o of nextOccurrences) {
    let entry = carried.get(`${o.label}@${o.start}`);
    if (!entry) {
      // New text. If it is a label that was removed and this is an undo/paste, put its token back (the nearest one).
      let best = -1;
      for (let i = 0; restore && i < stash.length; i++) {
        const s = stash[i] as StashedMention;
        if (s.token.label !== o.label) continue;
        if (
          best === -1 ||
          Math.abs(s.at - o.start) < Math.abs((stash[best] as StashedMention).at - o.start)
        ) {
          best = i;
        }
      }
      entry =
        best === -1
          ? { id: NO_MENTION, label: o.label }
          : (stash.splice(best, 1)[0] as StashedMention).token;
    }
    const group = rebuilt.get(o.label);
    if (group) group.push(entry);
    else rebuilt.set(o.label, [entry]);
  }
  // A label with only "no token" entries has nothing to keep in step.
  for (const [label, group] of rebuilt) {
    if (group.every((t) => t.id === NO_MENTION)) rebuilt.delete(label);
  }
  // Labels that did not move keep their token objects, so an untouched list is the same list.
  const tokens = flatten(rebuilt);
  const keptTokens = sameList(tokens, state.tokens) ? state.tokens : tokens;
  const keptStash = bounded(stash);
  if (keptTokens === state.tokens && sameList(keptStash, state.stash)) return state;
  return { tokens: keptTokens, stash: keptStash };
}

/** The tokens left after the text changed from `prev` to `next` (see `reconcileMentions`). */
export function pruneMentions(
  prev: string,
  next: string,
  tokens: readonly MentionToken[],
  range?: EditRange,
): MentionToken[] {
  if (prev === next || tokens.length === 0) return [...tokens];
  return [...reconcileMentions(prev, next, { tokens, stash: [] }, range).tokens];
}

/**
 * Adds a pick to the tokens: one token per occurrence, however often the same person is
 * mentioned. `text` already holds the inserted label at `at`; its index among the tokens with
 * that label is the number of occurrences of the label that start before `at`, so a pick placed
 * before an earlier one still lines up with its own occurrence. If the text change already gave
 * the new occurrence an entry (a "no token" one, or a stashed token that came back), the pick
 * takes that entry's place, and a token that came back returns to the stash.
 */
export function pickMention(
  state: MentionState,
  token: MentionToken,
  text: string,
  at: number,
): MentionState {
  if (token.label.length <= 1) return { tokens: [...state.tokens, token], stash: state.stash };
  const labels = new Set(state.tokens.filter((t) => t.label.length > 1).map((t) => t.label));
  labels.add(token.label);
  const all = occurrences(text, labels).filter((o) => o.label === token.label);
  const before = all.filter((o) => o.start < at).length;
  const groups = groupByLabel(state.tokens);
  const entries = [...(groups.get(token.label) ?? [])];
  const stash = [...state.stash];
  if (entries.length >= all.length && entries.length > before) {
    const replaced = entries[before] as MentionToken;
    if (replaced.id !== NO_MENTION && replaced.id !== token.id) stash.push({ token: replaced, at });
    entries[before] = token;
  } else {
    // Occurrences typed before this one hold their places.
    while (entries.length < before) entries.push({ id: NO_MENTION, label: token.label });
    entries.splice(before, 0, token);
  }
  groups.set(token.label, entries);
  return { tokens: flatten(groups), stash: bounded(stash) };
}

/** `pickMention` for the tokens alone. */
export function insertToken(
  tokens: readonly MentionToken[],
  token: MentionToken,
  text: string,
  at: number,
): MentionToken[] {
  return [...pickMention({ tokens, stash: [] }, token, text, at).tokens];
}
