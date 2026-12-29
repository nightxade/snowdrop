import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import { CoreCommand } from '@/core/commands';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { KeybindsPage } from './KeybindsPage';

let app: Snowdrop;
afterEach(async () => {
  cleanup();
  await app.dispose();
});

const overrides = () => app.stores.settings.getState().keybinds;

async function withChanges() {
  app = await bootSnowdrop();
  act(() => {
    app.stores.settings.getState().setKeybind(CoreCommand.QuickSwitcher, 'Mod+Shift+J');
    app.stores.settings.getState().setKeybind(CoreCommand.NewMessage, 'Mod+Shift+U');
  });
  renderWithSnowdrop(app, <KeybindsPage />);
}

it('Reset all asks first, with Cancel focused, and Cancel changes nothing', async () => {
  await withChanges();
  fireEvent.click(screen.getByRole('button', { name: 'Reset all' }));
  const dialog = await screen.findByRole('alertdialog', { name: 'Reset all shortcuts?' });
  expect(Object.keys(overrides())).toHaveLength(2);
  expect(document.activeElement?.textContent).toBe('Cancel');
  fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
  await waitFor(() => {
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });
  expect(Object.keys(overrides())).toHaveLength(2);
});

it('confirming Reset all puts every shortcut back to its default', async () => {
  await withChanges();
  fireEvent.click(screen.getByRole('button', { name: 'Reset all' }));
  fireEvent.click(
    within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Reset all' }),
  );
  await waitFor(() => {
    expect(overrides()).toEqual({});
  });
});

it('resetting one shortcut stays a single click (it is one local change)', async () => {
  await withChanges();
  fireEvent.click(screen.getByRole('button', { name: 'Reset Open quick switcher to default' }));
  expect(screen.queryByRole('alertdialog')).toBeNull();
  expect(Object.keys(overrides())).toEqual([CoreCommand.NewMessage]);
});

it.each([
  ['a browser', null, true],
  ['the desktop app', {} as NonNullable<Snowdrop['desktop']>, false],
])('in %s, a shortcut browsers keep: warned about?', async (_where, desktop, warned) => {
  app = await bootSnowdrop();
  act(() => {
    app.stores.settings.getState().setKeybind(CoreCommand.NewMessage, 'Mod+T');
  });
  renderWithSnowdrop({ ...app, desktop }, <KeybindsPage />);
  expect(screen.queryByText(/Your browser probably keeps this shortcut/u) !== null).toBe(warned);
});
