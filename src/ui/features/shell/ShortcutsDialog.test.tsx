import { act, cleanup, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { CoreCommand } from '@/core/commands';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { ShortcutsDialog } from './ShortcutsDialog';

let app: Snowdrop | null = null;
afterEach(async () => {
  cleanup();
  await app?.dispose();
  app = null;
});

async function open() {
  app = await bootSnowdrop();
  renderWithSnowdrop(app, <ShortcutsDialog onClose={() => undefined} />);
  await settle(app);
  return app;
}

/** The keycaps of one row, each alternative as its own "Ctrl+Shift+…" string. */
function combosOf(title: string): string[] {
  const dialog = screen.getByRole('dialog', { name: 'Keyboard shortcuts' });
  const row = within(dialog)
    .getAllByText(title)
    .map((dt) => dt.closest('div'))
    .find((el) => el !== null);
  expect(row, `a row titled ${title}`).toBeTruthy();
  const keys = row!.querySelector('dd')!;
  // Each alternative is a span.combo of <kbd> keycaps.
  return [...keys.querySelectorAll(':scope > span')].map((combo) =>
    [...combo.querySelectorAll('kbd')].map((k) => k.textContent).join('+'),
  );
}

describe('keyboard shortcuts dialog: zoom', () => {
  it('shows Zoom in with its other ways of typing it, Zoom out and reset', async () => {
    await open();
    expect(combosOf('Zoom in')).toEqual(['Ctrl+=', 'Ctrl++', 'Ctrl+Shift++']);
    expect(combosOf('Zoom out')).toEqual(['Ctrl+-']);
    expect(combosOf('Reset zoom to 100%')).toEqual(['Ctrl+0']);
  });

  it('lists Ctrl + wheel as a way to zoom', async () => {
    await open();
    expect(combosOf('Zoom with the mouse wheel or a pinch')).toEqual(['Ctrl+wheel']);
  });

  it('shows only the rebound key once Zoom in is rebound (the aliases stop working then)', async () => {
    const snowdrop = await open();
    act(() => {
      snowdrop.stores.settings.getState().setKeybind(CoreCommand.ZoomIn, 'Mod+Shift+Z');
    });
    await settle(snowdrop);
    expect(combosOf('Zoom in')).toEqual(['Ctrl+Shift+Z']);
    expect(combosOf('Zoom out')).toEqual(['Ctrl+-']);
  });
});
