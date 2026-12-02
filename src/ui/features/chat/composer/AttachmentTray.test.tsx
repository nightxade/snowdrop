import { cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { TooltipProvider } from '@/ui/primitives/Tooltip';
import { AttachmentTray, type PendingAttachment } from './AttachmentTray';

afterEach(cleanup);

const tray = (attachments: PendingAttachment[]) =>
  render(
    <TooltipProvider>
      <AttachmentTray attachments={attachments} onRemove={() => undefined} />
    </TooltipProvider>,
  );

const staged = (name: string, type: string): PendingAttachment => ({
  id: name,
  file: new File(['x'], name, { type }),
  previewUrl: `blob:${name}`,
});

describe('<AttachmentTray />', () => {
  it('shows an image it can show as its picture', () => {
    const view = tray([staged('a.png', 'image/png')]);
    expect(view.container.querySelector('img')?.getAttribute('src')).toBe('blob:a.png');
  });

  it('falls back to the file tile for an image the webview cannot decode (HEIC)', () => {
    const view = tray([staged('p.heic', 'image/heic'), staged('b.png', 'image/png')]);
    const images = view.container.querySelectorAll('img');
    expect(images).toHaveLength(2);
    fireEvent.error(images[0]!);
    // The broken one is now a file tile (an icon, no picture); the other keeps its picture.
    const after = view.container.querySelectorAll('img');
    expect(after).toHaveLength(1);
    expect(after[0]?.getAttribute('src')).toBe('blob:b.png');
    expect(view.container.querySelectorAll('li')[0]?.querySelector('svg')).not.toBeNull();
    expect(view.getByText('p.heic')).toBeTruthy();
  });
});
