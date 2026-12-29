/** Where a cursor may rest, and the range a Visual selection covers. Pure. */
import type { Range } from './motions';
import { TextModel } from './text';
import type { VimState } from './types';

/** Clamps grapheme index `i` to a position a Normal-mode cursor may rest on. */
export function clampNormal(m: TextModel, i: number): number {
  const line = m.lineOf(Math.max(0, Math.min(m.n, i)));
  return Math.max(m.lineStart(line), Math.min(i, m.lineLast(line)));
}

/** The nearest UTF-16 offset a Normal-mode cursor may rest on. */
export function normalOffset(text: string, offset: number): number {
  const m = new TextModel(text);
  return m.offset(clampNormal(m, m.indexAt(offset)));
}

/** Grapheme range covered by the Visual selection (whole lines in Visual Line). */
export function visualRange(m: TextModel, s: VimState): Range {
  const a = m.indexAt(s.anchor);
  const c = m.indexAt(s.cursor);
  if (s.mode === 'visual-line') {
    const [l1, l2] = visualLines(m, s);
    return { from: m.lineStart(l1), to: m.lineEnd(l2) };
  }
  return { from: Math.min(a, c), to: Math.min(m.n, Math.max(a, c) + 1) };
}

/**
 * The first and last line of the Visual selection. Told by its two ends and not by the range they
 * cover: on an empty last line there is no character to cover.
 */
export function visualLines(m: TextModel, s: VimState): [number, number] {
  const a = m.lineOf(m.indexAt(s.anchor));
  const c = m.lineOf(m.indexAt(s.cursor));
  return [Math.min(a, c), Math.max(a, c)];
}

export function toNormal(s: VimState, m: TextModel, at: number): VimState {
  return { ...s, mode: 'normal', cursor: m.offset(clampNormal(m, at)), pending: [] };
}
