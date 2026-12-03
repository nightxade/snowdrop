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
    // Past the last id (a label typed or pasted without a pick) the last id is reused.
    mentionIds.push(ids[Math.min(n, ids.length - 1)] as string);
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

/**
 * The tokens left after the text changed from `prev` to `next`. Tokens are kept in the order of
 * their label's occurrences (the n-th occurrence of a label is the n-th token with that label), so
 * a mention deleted or edited in the text must lose its own token: the people still mentioned keep
 * theirs, and one picked later is not mistaken for the one removed.
 */
export function pruneMentions(
  prev: string,
  next: string,
  tokens: readonly MentionToken[],
): MentionToken[] {
  if (prev === next || tokens.length === 0) return [...tokens];
  const labels = new Set(tokens.filter((t) => t.label.length > 1).map((t) => t.label));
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
  const changedEnd = prev.length - suffix;
  const shift = next.length - prev.length;
  const stillThere = new Set(occurrences(next, labels).map((o) => `${o.label}@${o.start}`));
  const dropped = new Map<string, Set<number>>();
  const seen = new Map<string, number>();
  for (const o of occurrences(prev, labels)) {
    const n = seen.get(o.label) ?? 0;
    seen.set(o.label, n + 1);
    const touched = o.start < changedEnd && o.end > prefix;
    const moved = o.end <= prefix ? o.start : o.start + shift;
    if (touched || !stillThere.has(`${o.label}@${moved}`)) {
      const set = dropped.get(o.label) ?? new Set<number>();
      set.add(n);
      dropped.set(o.label, set);
    }
  }
  const index = new Map<string, number>();
  return tokens.filter((t) => {
    if (t.label.length <= 1) return true;
    const n = index.get(t.label) ?? 0;
    index.set(t.label, n + 1);
    return !dropped.get(t.label)?.has(n);
  });
}

/**
 * Adds a pick to the tokens: one token per occurrence, however often the same person is
 * mentioned. `text` already holds the inserted label at `at`; its index among the tokens with
 * that label is the number of occurrences of the label that start before `at`, so a pick placed
 * before an earlier one still lines up with its own occurrence.
 */
export function insertToken(
  tokens: readonly MentionToken[],
  token: MentionToken,
  text: string,
  at: number,
): MentionToken[] {
  if (token.label.length <= 1) return [...tokens, token];
  const before = occurrences(text, new Set([token.label])).filter((o) => o.start < at).length;
  const next = [...tokens];
  let seen = 0;
  for (let i = 0; i < next.length; i++) {
    if (next[i]?.label !== token.label) continue;
    if (seen === before) {
      next.splice(i, 0, token);
      return next;
    }
    seen++;
  }
  next.push(token);
  return next;
}
