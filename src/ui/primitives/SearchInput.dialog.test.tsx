/**
 * A search field with text takes Escape for itself (clears), inside any dialog; Radix would otherwise
 * close the dialog first, as it listens for Escape before the field does. A full-screen dialog is not
 * closed by a click beside it either.
 */
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { FullScreenDialog } from './FullScreenDialog';
import { Modal } from './Modal';
import { SearchInput } from './SearchInput';

afterEach(cleanup);

function Field() {
  const [value, setValue] = useState('');
  return <SearchInput aria-label="Find" value={value} onValueChange={setValue} />;
}

const escape = () => {
  fireEvent.keyDown(screen.getByLabelText('Find'), { key: 'Escape' });
};

describe.each([
  [
    'a Modal',
    (onOpenChange: () => void) => (
      <Modal open onOpenChange={onOpenChange} title="Pick">
        <Field />
      </Modal>
    ),
  ],
  [
    'a full-screen dialog',
    (onOpenChange: () => void) => (
      <FullScreenDialog open onOpenChange={onOpenChange} title="Pick">
        <Field />
      </FullScreenDialog>
    ),
  ],
])('Escape in a search field inside %s', (_name, dialog) => {
  it('clears a field that holds text first, and only the next Escape closes', () => {
    const onOpenChange = vi.fn();
    render(dialog(onOpenChange));
    const field = screen.getByLabelText<HTMLInputElement>('Find');
    fireEvent.change(field, { target: { value: 'abc' } });
    field.focus();
    escape();
    expect(field.value).toBe('');
    expect(onOpenChange).not.toHaveBeenCalled();
    escape();
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });
});

describe('a full-screen dialog', () => {
  it('stays open when the page beside it is clicked (the TUI shell leaves a margin)', async () => {
    const onOpenChange = vi.fn();
    render(
      <FullScreenDialog open onOpenChange={onOpenChange} title="Pick">
        <Field />
      </FullScreenDialog>,
    );
    // Radix arms its outside-click listener on the next tick.
    await new Promise((resolve) => setTimeout(resolve, 10));
    fireEvent.pointerDown(document.body, { pointerType: 'mouse' });
    fireEvent.mouseDown(document.body);
    fireEvent.click(document.body);
    expect(onOpenChange).not.toHaveBeenCalled();
  });
});
