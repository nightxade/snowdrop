import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { EmojiPickerPopover } from './EmojiPicker';

afterEach(cleanup);

describe('EmojiPickerPopover', () => {
  it('labels its collection switch as a group', () => {
    render(
      <EmojiPickerPopover
        open
        onOpenChange={vi.fn()}
        onSelect={vi.fn()}
        customContent={<p>mine</p>}
      >
        <button type="button">Open</button>
      </EmojiPickerPopover>,
    );
    const group = screen.getByRole('group', { name: 'Emoji collection' });
    expect(group.querySelectorAll('button')).toHaveLength(2);
  });
});
