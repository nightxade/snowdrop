/** Typing a draft changes nothing the sidebar shows, so its model is not recomputed per keystroke. */
import { act, cleanup } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { ConversationId } from '@/core/domain';
import { selectConversationViews } from '@/core/stores';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { useSidebarModel, type SidebarModel } from './useSidebarModel';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

describe('typing a draft', () => {
  it('leaves the sidebar model and the conversation views as they were', async () => {
    snowdrop = await bootSnowdrop();
    const { stores } = snowdrop;
    const models = new Set<SidebarModel>();
    function Probe() {
      models.add(useSidebarModel());
      return null;
    }
    renderWithSnowdrop(snowdrop, <Probe />);
    const ids = Object.keys(stores.conversations.getState().byId);
    expect(ids.length).toBeGreaterThan(2);
    const id = ids[0] as ConversationId;
    const viewsOf = () =>
      selectConversationViews(
        stores.conversations.getState().byId,
        stores.local.getState().conversations,
      );
    const before = viewsOf();
    const seen = models.size;
    for (let i = 1; i <= 10; i++) {
      act(() => {
        stores.local.getState().setDraft(id, 'x'.repeat(i));
      });
    }
    // Recomputed models over ten keystrokes (it was one per keystroke).
    expect(models.size - seen).toBe(0);
    expect(viewsOf()).toBe(before);
    expect(stores.local.getState().conversations[id]?.draft).toBe('x'.repeat(10));
  });

  it('still changes the views when something they show changes', async () => {
    snowdrop = await bootSnowdrop();
    const { stores } = snowdrop;
    const id = Object.keys(stores.conversations.getState().byId)[0] as ConversationId;
    const viewsOf = () =>
      selectConversationViews(
        stores.conversations.getState().byId,
        stores.local.getState().conversations,
      );
    const before = viewsOf();
    const untouched = before.find((v) => v.id !== id)!;
    act(() => {
      stores.local.getState().setMuted(id, true);
    });
    const after = viewsOf();
    expect(after).not.toBe(before);
    expect(after.find((v) => v.id === id)!.muted).toBe(true);
    // A chat that did not change keeps its view object.
    expect(after.find((v) => v.id === untouched.id)).toBe(untouched);
  });
});
