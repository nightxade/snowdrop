import { renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useEditHint } from './useEditHint';

const nextTask = () => new Promise<void>((r) => setTimeout(r, 0));

function field() {
  const el = document.createElement('textarea');
  el.value = 'hello';
  document.body.append(el);
  el.setSelectionRange(1, 3);
  return el;
}

const beforeInput = (el: HTMLTextAreaElement, inputType: string) =>
  el.dispatchEvent(new InputEvent('beforeinput', { inputType, cancelable: true }));

describe('useEditHint', () => {
  it('hands over where the selection was for the change that follows', () => {
    const el = field();
    const { result } = renderHook(() => useEditHint(el));
    beforeInput(el, 'insertFromPaste');
    expect(result.current(el)).toMatchObject({ start: 1, end: 3, inputType: 'insertFromPaste' });
    expect(result.current(el)).toBeUndefined();
  });

  it('forgets a hint whose input never came (the browser event was cancelled)', async () => {
    const el = field();
    const { result } = renderHook(() => useEditHint(el));
    beforeInput(el, 'historyUndo');
    await nextTask();
    // A later change made from code is not that edit.
    expect(result.current(el)).toBeUndefined();
  });
});
