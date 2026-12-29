/**
 * The demo banner: shown only while the mock backend is
 * running, and its button leaves the demo directly — no confirm dialog,
 * since clicking it is already the explicit intent.
 */
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { AppError } from '@/core/lib';
import { DemoBanner } from './DemoBanner';

afterEach(cleanup);

function fakeApp(
  kind: 'mock' | 'signal-cli',
  options: Partial<Record<'update' | 'reload' | 'pushToast', ReturnType<typeof vi.fn>>> = {},
): AppServices {
  const update = options.update ?? vi.fn();
  const reload = options.reload ?? vi.fn(() => Promise.resolve());
  const ui = { setSigningOut: vi.fn(), pushToast: options.pushToast ?? vi.fn() };
  return {
    backend: { kind },
    stores: {
      settings: { getState: () => ({ update, connection: { backend: 'mock', account: null } }) },
      ui: { getState: () => ui },
    },
    admin: {
      reload,
      persist: vi.fn(() => Promise.resolve()),
      clearAccountData: vi.fn(() => Promise.resolve()),
      resumePersistence: vi.fn(),
    },
  } as unknown as AppServices;
}

describe('DemoBanner', () => {
  it('shows the demo notice while the mock backend is running', () => {
    render(
      <SnowdropContextProvider value={fakeApp('mock')}>
        <DemoBanner />
      </SnowdropContextProvider>,
    );
    const banner = screen.getByRole('status');
    expect(banner.textContent).toContain("You're exploring the demo — nothing here is real.");
    expect(screen.getByRole('button', { name: 'Use your Signal account' })).toBeTruthy();
  });

  it('renders nothing once a real backend is running', () => {
    render(
      <SnowdropContextProvider value={fakeApp('signal-cli')}>
        <DemoBanner />
      </SnowdropContextProvider>,
    );
    expect(screen.queryByRole('status')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Use your Signal account' })).toBeNull();
  });

  it('leaves the demo directly on click: backend cleared, then reload — no dialog', async () => {
    const order: string[] = [];
    const update = vi.fn(() => {
      order.push('update');
    });
    const reload = vi.fn(() => {
      order.push('reload');
      return Promise.resolve();
    });
    render(
      <SnowdropContextProvider value={fakeApp('mock', { update, reload })}>
        <DemoBanner />
      </SnowdropContextProvider>,
    );

    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Use your Signal account' }));
    });
    // leaveDemo is loaded on demand (a dynamic import), so give it a tick.
    await waitFor(
      () => {
        expect(reload).toHaveBeenCalledTimes(1);
      },
      { timeout: 10_000 },
    );

    expect(update).toHaveBeenCalledWith('connection', { backend: null });
    expect(order).toEqual(['update', 'reload']);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('says so when leaving fails', async () => {
    const pushToast = vi.fn();
    const app = fakeApp('mock', {
      reload: vi.fn(() => Promise.reject(new AppError('io', 'The disk is full.'))),
      pushToast,
    });
    render(
      <SnowdropContextProvider value={app}>
        <DemoBanner />
      </SnowdropContextProvider>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Use your Signal account' }));
    await waitFor(() => {
      expect(pushToast).toHaveBeenCalledWith({
        message: 'Couldn’t leave the demo: The disk is full.',
        kind: 'error',
        source: 'core',
      });
    });
  });
});
