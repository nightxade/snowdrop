import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  CommandPalette,
  CommandPaletteInput,
  CommandPaletteList,
  CommandPaletteRows,
} from './CommandPalette';

afterEach(cleanup);

function Palette({ onSelect }: { onSelect: (value: string) => void }) {
  return (
    <CommandPalette label="Things">
      <CommandPaletteInput placeholder="Search" />
      <CommandPaletteList label="Results">
        <CommandPaletteRows
          rows={['one', 'two'].map((value) => ({
            type: 'item' as const,
            key: value,
            value,
            onSelect: () => {
              onSelect(value);
            },
            children: value,
          }))}
        />
      </CommandPaletteList>
    </CommandPalette>
  );
}

describe('CommandPalette: picking a row with the pointer', () => {
  it('picks it and leaves focus in the search field, so typing carries on there', async () => {
    const onSelect = vi.fn();
    render(<Palette onSelect={onSelect} />);
    const input = screen.getByPlaceholderText('Search');
    input.focus();
    await userEvent.click(screen.getByRole('option', { name: 'two' }));
    expect(onSelect).toHaveBeenCalledExactlyOnceWith('two');
    expect(document.activeElement).toBe(input);
    await userEvent.keyboard('ab');
    expect((input as HTMLInputElement).value).toBe('ab');
  });

  it('does not let the row’s mouse-down move focus off the search field', () => {
    render(<Palette onSelect={vi.fn()} />);
    // fireEvent returns false when the event's default was prevented.
    expect(fireEvent.mouseDown(screen.getByRole('option', { name: 'one' }))).toBe(false);
  });
});
