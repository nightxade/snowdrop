import { act, cleanup, render } from '@testing-library/react';
import { createElement, type FunctionComponent } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { SnowdropProvider } from '@/app/SnowdropProvider';
import { makeMessage } from '@/core/domain/testing';
import { bootSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { TooltipProvider } from '@/ui/primitives';

let snowdrop: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await snowdrop?.dispose();
  snowdrop = null;
});

const FOCUSABLE = 'a[href], button, input, select, textarea, [tabindex]:not([tabindex="-1"])';

describe('message decorations are not tab stops', () => {
  it('shows a note badge and a keyword chip with no focusable element, their text in the row', async () => {
    snowdrop = await bootSnowdrop();
    const sd = snowdrop;
    await act(async () => {
      await sd.plugins.setEnabled('note-badge', true);
      sd.stores.settings.getState().setPluginSetting('keyword-alerts', 'keywords', 'lunch');
      await sd.plugins.setEnabled('keyword-alerts', true);
    });
    sd.stores.local.getState().setNote('ana', 'she/her, met at the crag');
    const message = makeMessage({ authorId: 'ana', body: 'lunch at noon?' });
    const entries = sd.registries.messageDecorations.list();
    expect(entries.map((e) => e.id)).toEqual(expect.arrayContaining(['note-badge', 'keyword']));
    const view = render(
      <SnowdropProvider snowdrop={sd}>
        <TooltipProvider>
          <div>
            {entries
              .filter((e) => e.id === 'note-badge' || e.id === 'keyword')
              .map((e) =>
                createElement(e.component as FunctionComponent<{ message: typeof message }>, {
                  key: e.id,
                  message,
                }),
              )}
          </div>
        </TooltipProvider>
      </SnowdropProvider>,
    );
    await settle(sd);
    const badge = view.container.querySelector('[data-snowdrop="note-badge"]');
    const chip = view.container.querySelector('[data-keyword-hit]');
    expect(badge).not.toBeNull();
    expect(chip).not.toBeNull();
    expect(view.container.querySelectorAll(FOCUSABLE)).toHaveLength(0);
    expect(badge?.textContent).toContain('Your note: she/her, met at the crag');
    expect(chip?.textContent).toContain('Matches your keyword lunch');
  });
});
