import { waitFor, within, type BoundFunctions, type queries } from '@testing-library/react';

const shadowOfBar = () => document.querySelector('[data-probation-host]')?.shadowRoot ?? null;

/** Queries inside the trial bar's shadow root (the page's own queries can't see in). Throws without a bar. */
export function inBar(): BoundFunctions<typeof queries> {
  const root = shadowOfBar();
  if (!root) throw new Error('no trial bar');
  return within(root as unknown as HTMLElement);
}

/** The bar's alert dialog with this name, or null (also while the bar isn't there). */
export function queryBar(name: string): HTMLElement | null {
  const root = shadowOfBar();
  return root ? within(root as unknown as HTMLElement).queryByRole('alertdialog', { name }) : null;
}

/** The bar's alert dialog with this name, once it is there. */
export async function findBar(name: string): Promise<HTMLElement> {
  return waitFor(() => {
    const bar = queryBar(name);
    if (!bar) throw new Error(`no "${name}" bar`);
    return bar;
  });
}
