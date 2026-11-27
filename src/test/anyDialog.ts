import { screen, waitFor } from '@testing-library/react';
import { expect } from 'vitest';

/** A dialog or an alertdialog (a confirm that asks about something destructive is the latter). */
export function findAnyDialog(options: { name?: string | RegExp } = {}): Promise<HTMLElement> {
  return waitFor(() => {
    const found =
      screen.queryByRole('dialog', options) ?? screen.queryByRole('alertdialog', options);
    if (!found) throw new Error('no dialog');
    return found;
  });
}

/** Neither a dialog nor an alertdialog is open. */
export function expectNoDialog(): void {
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.queryByRole('alertdialog')).toBeNull();
}
