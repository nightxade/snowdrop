import { describe, expect, it } from 'vitest';
import { MENTION_PLACEHOLDER } from '@/core/domain';
import {
  encodeMentions,
  insertToken,
  MAX_STASHED_MENTIONS,
  NO_MENTION,
  pickMention,
  pruneMentions,
  reconcileMentions,
  resolveEditRange,
  restoresMentions,
  type MentionState,
  type MentionToken,
} from '../composer/mentionTokens';

const A: MentionToken = { id: 'A', label: '@Sam' };
const B: MentionToken = { id: 'B', label: '@Sam' };
const none = (label: string): MentionToken => ({ id: NO_MENTION, label });

/** Applies a text change the way a draft does, with the range the field knew. */
function edit(
  state: MentionState,
  prev: string,
  start: number,
  end: number,
  insert: string,
  withRange = true,
  restore = false,
): { state: MentionState; text: string } {
  const text = prev.slice(0, start) + insert + prev.slice(end);
  return {
    state: reconcileMentions(prev, text, state, withRange ? { start, end } : undefined, restore),
    text,
  };
}
const ids = (text: string, state: MentionState) => encodeMentions(text, state.tokens).mentionIds;
const empty: MentionState = { tokens: [], stash: [] };

describe('mentions through edits', () => {
  it('drops the token of the first of two same-named people when its text is selected and deleted', () => {
    const out = edit({ tokens: [A, B], stash: [] }, '@Sam @Sam', 0, 5, '');
    expect(out.text).toBe('@Sam');
    expect(out.state.tokens).toEqual([B]);
    expect(ids(out.text, out.state)).toEqual(['B']);
  });

  it('drops the second when its text is selected and deleted', () => {
    const out = edit({ tokens: [A, B], stash: [] }, '@Sam @Sam', 4, 9, '');
    expect(out.state.tokens).toEqual([A]);
  });

  it('takes the real range through pruneMentions too', () => {
    expect(pruneMentions('@Sam @Sam', '@Sam', [A, B], { start: 0, end: 5 })).toEqual([B]);
    expect(pruneMentions('@Sam @Sam', '@Sam', [A, B], { start: 4, end: 9 })).toEqual([A]);
  });

  it('ignores a range that does not fit the two texts', () => {
    expect(pruneMentions('@Sam @Sam', '@Sam', [A, B], { start: 0, end: 2 })).toEqual([A]);
  });

  it('brings a mention back when its deletion is undone', () => {
    let { state, text } = edit({ tokens: [A], stash: [] }, 'hi @Sam x', 3, 7, '');
    expect(state.tokens).toEqual([]);
    ({ state, text } = edit(state, text, 3, 3, '@Sam', true, true));
    expect(text).toBe('hi @Sam x');
    expect(ids(text, state)).toEqual(['A']);
    expect(state.stash).toEqual([]);
  });

  it('brings it back when the text is restored without a known range', () => {
    let out = edit({ tokens: [A], stash: [] }, 'hi @Sam x', 3, 7, '', false);
    out = edit(out.state, out.text, 3, 3, '@Sam', false, true);
    expect(ids(out.text, out.state)).toEqual(['A']);
  });

  it('keeps the mention through cut and paste elsewhere', () => {
    let out = edit({ tokens: [A], stash: [] }, '@Sam hello', 0, 4, '');
    expect(out.state.tokens).toEqual([]);
    out = edit(out.state, out.text, out.text.length, out.text.length, ' @Sam', true, true);
    expect(out.text).toBe(' hello @Sam');
    expect(ids(out.text, out.state)).toEqual(['A']);
  });

  it('keeps the mention when a letter is typed after it and taken back', () => {
    let out = edit({ tokens: [A], stash: [] }, '@Sam', 4, 4, 'a');
    expect(out.state.tokens).toEqual([]);
    out = edit(out.state, out.text, 4, 5, '', true, true);
    expect(out.text).toBe('@Sam');
    expect(ids(out.text, out.state)).toEqual(['A']);
  });

  it('restores the stashed token nearest to where the text comes back', () => {
    const tokens = [A, B];
    let out = edit({ tokens, stash: [] }, '@Sam @Sam', 0, 9, '');
    expect(out.state.stash.map((s) => s.token.id)).toEqual(['A', 'B']);
    out = edit(out.state, out.text, 0, 0, '@Sam', true, true);
    expect(out.state.tokens).toEqual([A]);
    expect(out.state.stash.map((s) => s.token.id)).toEqual(['B']);
  });

  it('does not bring a removed mention back when its label is typed by hand', () => {
    let { state, text } = edit({ tokens: [A], stash: [] }, 'hi @Sam x', 3, 7, '');
    ({ state, text } = edit(state, text, 3, 3, '@Sam'));
    expect(text).toBe('hi @Sam x');
    expect(ids(text, state)).toEqual([]);
    expect(state.stash.map((s) => s.token.id)).toEqual(['A']);
  });

  it('brings it back only for undo, redo, paste and drop', () => {
    const kinds = (inputType: string) =>
      restoresMentions({ kind: 'selection', start: 0, end: 0, caret: 0, inputType });
    for (const t of ['historyUndo', 'historyRedo', 'insertFromPaste', 'insertFromDrop'])
      expect(kinds(t)).toBe(true);
    for (const t of ['insertText', 'insertCompositionText', 'insertReplacementText'])
      expect(kinds(t)).toBe(false);
    expect(restoresMentions(undefined)).toBe(false);
    expect(restoresMentions({ kind: 'selection', start: 0, end: 0, caret: 0 })).toBe(false);
    expect(restoresMentions({ kind: 'range', start: 0, end: 0 })).toBe(false);
  });

  it('puts a replaced mention back when the same label is pasted over it', () => {
    const out = edit({ tokens: [A], stash: [] }, 'hi @Sam', 3, 7, '@Sam', true, true);
    expect(ids(out.text, out.state)).toEqual(['A']);
  });

  it('holds the place of a typed occurrence, so a later pick keeps its person', () => {
    // "@Sam"(A), a typed "@Sam", then B picked after it; the typed one is deleted.
    let out = edit({ tokens: [A], stash: [] }, '@Sam ', 5, 5, '@Sam ');
    expect(out.state.tokens).toEqual([A, none('@Sam')]);
    let text = `${out.text}@Sam `;
    const picked = pickMention(out.state, B, text, 10);
    expect(picked.tokens).toEqual([A, none('@Sam'), B]);
    expect(ids(text, picked)).toEqual(['A', 'B']);
    // Deleting the typed one drops its own entry, not B's.
    out = edit(picked, text, 5, 10, '');
    text = out.text;
    expect(text).toBe('@Sam @Sam ');
    expect(out.state.tokens).toEqual([A, B]);
    expect(ids(text, out.state)).toEqual(['A', 'B']);
  });

  it('sends a typed occurrence as text, whatever its place', () => {
    const tokens = [A, none('@Sam'), B];
    expect(encodeMentions('@Sam @Sam @Sam', tokens)).toEqual({
      text: `${MENTION_PLACEHOLDER} @Sam ${MENTION_PLACEHOLDER}`,
      mentionIds: ['A', 'B'],
    });
  });

  it('pads the places of occurrences typed before a label was ever picked', () => {
    // "@Sam" typed by hand first (nothing tracked), then Sam picked after it.
    const text = '@Sam @Sam ';
    const picked = pickMention(empty, A, text, 5);
    expect(picked.tokens).toEqual([none('@Sam'), A]);
    expect(ids(text, picked)).toEqual(['A']);
    expect(insertToken([], A, text, 5)).toEqual([none('@Sam'), A]);
  });

  it('never gives a pick a stashed token', () => {
    // A was deleted; the same person is picked afresh at the same place.
    let out = edit({ tokens: [A], stash: [] }, 'hi @Sam', 3, 7, '');
    // The pick's own text change restores the stash first, then the pick takes the entry's place.
    out = edit(out.state, out.text, 3, 3, '@Sam ', true, true);
    expect(out.state.tokens).toEqual([A]);
    const picked = pickMention(out.state, B, out.text, 3);
    expect(picked.tokens).toEqual([B]);
    expect(ids(out.text, picked)).toEqual(['B']);
    // The token that had come back is stashed again.
    expect(picked.stash.map((s) => s.token.id)).toEqual(['A']);
  });

  it('keeps the stash bounded', () => {
    let state: MentionState = empty;
    let text = '';
    for (let i = 0; i < MAX_STASHED_MENTIONS + 5; i++) {
      const token = { id: `u${i}`, label: `@P${i}` };
      const next = `${text}${token.label} `;
      state = pickMention(state, token, next, text.length);
      text = next;
    }
    const out = edit(state, text, 0, text.length, 'x');
    expect(out.state.stash).toHaveLength(MAX_STASHED_MENTIONS);
    expect(out.state.stash.at(-1)?.token.id).toBe(`u${MAX_STASHED_MENTIONS + 4}`);
  });

  it('leaves an unrelated edit alone, returning the same state', () => {
    const state = { tokens: [A], stash: [] };
    expect(reconcileMentions('@Sam hi', '@Sam hi there', state, { start: 7, end: 7 })).toBe(state);
  });
});

describe('resolveEditRange', () => {
  it('uses the selection that was replaced', () => {
    expect(
      resolveEditRange('@Sam @Sam', '@Sam', { kind: 'selection', start: 0, end: 5, caret: 0 }),
    ).toEqual({ start: 0, end: 5 });
  });
  it('reads Backspace, Delete and typing at a caret', () => {
    expect(resolveEditRange('ab', 'a', { kind: 'selection', start: 2, end: 2, caret: 1 })).toEqual({
      start: 1,
      end: 2,
    });
    expect(
      resolveEditRange('abc', 'ac', { kind: 'selection', start: 1, end: 1, caret: 1 }),
    ).toEqual({ start: 1, end: 2 });
    expect(
      resolveEditRange('ac', 'abc', { kind: 'selection', start: 1, end: 1, caret: 2 }),
    ).toEqual({ start: 1, end: 1 });
  });
  it('gives up when the hint does not fit', () => {
    expect(
      resolveEditRange('abc', 'xyz', { kind: 'selection', start: 1, end: 1, caret: 2 }),
    ).toBeUndefined();
    expect(resolveEditRange('a', 'b', undefined)).toBeUndefined();
  });
});
