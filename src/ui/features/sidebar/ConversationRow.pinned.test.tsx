import { act, cleanup } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { MockBackend } from '@/core/backend/mock';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { ConversationList } from './ConversationList';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

const li = (id: string) =>
  document.querySelector<HTMLElement>(`button[data-conversation-id="${id}"]`)!.closest('li')!;

describe('a pinned sidebar row', () => {
  it('carries a decorative pin icon, and the row announces "pinned" instead; an unpinned row has neither', async () => {
    snowdrop = await bootSnowdrop();
    const mock = (await snowdrop.backendReady) as MockBackend;
    const ines = mock.world.conversationIds.get('dm-ines')!;
    const priya = mock.world.conversationIds.get('dm-priya')!;
    renderWithSnowdrop(snowdrop, <ConversationList />);
    const label = (id: string) => li(id).querySelector('button')!.getAttribute('aria-label')!;
    const pins = (id: string) => li(id).querySelectorAll('svg.lucide-pin');

    expect(pins(ines)).toHaveLength(0);
    expect(label(ines)).not.toMatch(/pinned/u);

    act(() => {
      snowdrop!.stores.local.getState().setPinned(ines, true);
    });
    await settle(snowdrop);
    expect(pins(ines)).toHaveLength(1);
    // The icon says nothing to a screen reader; the row's name does.
    expect(pins(ines)[0]?.getAttribute('aria-hidden')).toBe('true');
    expect(label(ines)).toMatch(/, pinned$/u);
    expect(li(ines).hasAttribute('data-pinned')).toBe(true);
    // Only the pinned row.
    expect(pins(priya)).toHaveLength(0);
    expect(label(priya)).not.toMatch(/pinned/u);

    act(() => {
      snowdrop!.stores.local.getState().setPinned(ines, false);
    });
    await settle(snowdrop);
    expect(pins(ines)).toHaveLength(0);
    expect(label(ines)).not.toMatch(/pinned/u);
  });
});
