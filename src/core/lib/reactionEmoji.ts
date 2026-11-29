/**
 * What may stand as a reaction: one emoji and nothing else, as Signal sends
 * it. Anything longer or mixed with text is free text from a sender, which
 * would paint over the conversation, so it is dropped wherever a reaction
 * comes in (live, synced, phone history).
 */
import { graphemes } from './text';

/** Longest reaction, in UTF-16 units (a family or flag-with-tags sequence is under 30). */
export const MAX_REACTION_UNITS = 32;

/**
 * One grapheme that is an emoji: a pictograph with its modifiers and ZWJ
 * parts, a flag (two regional indicators), or a keycap. Bare digits, `#` and
 * `*` are emoji components in Unicode but plain text on their own, so they
 * only count with the keycap. A text-style pictograph (a bare ❤) counts, as
 * phones send it that way.
 *
 * No lookbehind: JavaScriptCore (WebKitGTK) does not match one on a property
 * escape after a surrogate pair.
 */
const EMOJI_GRAPHEME =
  /^(?:\p{Extended_Pictographic}(?:\p{Emoji_Component}|\p{Extended_Pictographic})*|\p{Regional_Indicator}{2}|[0-9#*]️?⃣)$/u;

export function isReactionEmoji(text: string): boolean {
  if (text.length === 0 || text.length > MAX_REACTION_UNITS) return false;
  const parts = graphemes(text);
  return parts.length === 1 && EMOJI_GRAPHEME.test(parts[0] as string);
}
