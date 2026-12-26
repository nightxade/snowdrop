/**
 * `StorageGate` routes a desktop boot by `StorageStatus.state`
 * (docs/agents/ENCRYPTION.md, "UX"). A fake `StorageAdmin` stands in for
 * src/platform/tauri, in the style of DownloadSignalCli.test.tsx's
 * `fakeAdmin()`.
 */
import 'fake-indexeddb/auto';
import { IDBFactory } from 'fake-indexeddb';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { StorageAdmin, StorageStatus } from '@/core/backend';
import { toBase64 } from '@/core/persistence';
import { IpcValidationError } from '@/platform/tauri/ipc';
import { StorageGate } from './StorageGate';

const closeHandshake = vi.hoisted(() => ({ registered: 0, unregistered: 0 }));
vi.mock('./platform', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  installFlushBeforeClose: () => {
    closeHandshake.registered++;
    return () => {
      closeHandshake.unregistered++;
    };
  },
}));

afterEach(cleanup);
// A fresh IndexedDB per test: a repository left open by one test would
// otherwise block the needsSetup cache discard (and later opens) in the next.
beforeEach(() => {
  globalThis.indexedDB = new IDBFactory();
});

const needsSetup: StorageStatus = {
  state: 'needsSetup',
  reason: null,
  hasRecovery: false,
  hasPassphrase: false,
  hasKeyring: false,
  keyringBackend: 'secret-service',
  legacyPlaintext: false,
  vaultDisabled: false,
  restartRequired: false,
};

const locked: StorageStatus = {
  ...needsSetup,
  state: 'locked',
  reason: 'keyringLocked',
  hasRecovery: true,
};
const unavailable: StorageStatus = {
  ...needsSetup,
  state: 'unavailable',
  reason: 'alreadyRunning',
};
const unlocked: StorageStatus = { ...needsSetup, state: 'unlocked' };
const restartRequired: StorageStatus = { ...needsSetup, restartRequired: true };

const randomKeyBase64 = () => toBase64(crypto.getRandomValues(new Uint8Array(32)));

function fakeAdmin(overrides: Partial<StorageAdmin> = {}): StorageAdmin {
  return {
    status: () => Promise.resolve(needsSetup),
    keyringStatus: () =>
      Promise.resolve({ available: true, hasSecret: false, backend: 'secret-service' }),
    setup: () => Promise.resolve(unlocked),
    unlock: () => Promise.resolve(unlocked),
    createRecovery: () => Promise.resolve({ code: 'AAAA', status: unlocked }),
    confirmRecovery: () => Promise.resolve(unlocked),
    removeRecovery: () => Promise.resolve(unlocked),
    setPassphrase: () => Promise.resolve(unlocked),
    enrollKeyring: () => Promise.resolve(unlocked),
    webcacheKey: () => Promise.resolve(randomKeyBase64()),
    encryptExport: () => Promise.resolve(''),
    eraseAll: () => Promise.resolve({ status: needsSetup, failures: [] }),
    signOut: () => Promise.resolve({ status: unlocked, failures: [] }),
    restart: () => Promise.resolve(),
    ...overrides,
  };
}

describe('StorageGate: routes every state', () => {
  it('unregisters the close handshake on unmount, so a remount never doubles it', () => {
    const before = { ...closeHandshake };
    const { unmount } = render(
      <StorageGate admin={fakeAdmin()}>{() => <div>never</div>}</StorageGate>,
    );
    expect(closeHandshake.registered).toBe(before.registered + 1);
    unmount();
    expect(closeHandshake.unregistered).toBe(before.unregistered + 1);
  });

  it('a malformed storage reply is reported as such, never as a signal-cli problem', async () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    render(
      <StorageGate
        admin={fakeAdmin({
          status: () =>
            Promise.reject(new IpcValidationError('storage_status: expected an object')),
        })}
      >
        {() => <div>never</div>}
      </StorageGate>,
    );
    expect(await screen.findByText(/storage_status: expected an object/u)).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/signal-cli/iu);
    consoleError.mockRestore();
  });

  it('needsSetup shows the setup wizard', async () => {
    render(
      <StorageGate admin={fakeAdmin({ status: () => Promise.resolve(needsSetup) })}>
        {() => <div>never</div>}
      </StorageGate>,
    );
    expect(await screen.findByRole('heading', { name: 'Protect your data' })).toBeTruthy();
  });

  it('locked shows the unlock screen, themed by its reason', async () => {
    render(
      <StorageGate admin={fakeAdmin({ status: () => Promise.resolve(locked) })}>
        {() => <div>never</div>}
      </StorageGate>,
    );
    expect(await screen.findByRole('heading', { name: /Your keyring is locked/u })).toBeTruthy();
  });

  it('unavailable shows an explanatory screen', async () => {
    render(
      <StorageGate admin={fakeAdmin({ status: () => Promise.resolve(unavailable) })}>
        {() => <div>never</div>}
      </StorageGate>,
    );
    expect(await screen.findByRole('heading', { name: /Snowdrop is already open/u })).toBeTruthy();
  });

  it('unlocked fetches the web cache key and renders the children with real persistence', async () => {
    const children = vi.fn(
      (
        persistence: { storage: unknown; repository: unknown },
        _registerFlusher: (flusher: () => Promise<void>) => void,
      ) => <div data-testid="booted">{typeof persistence.storage}</div>,
    );
    render(
      <StorageGate admin={fakeAdmin({ status: () => Promise.resolve(unlocked) })}>
        {children}
      </StorageGate>,
    );
    expect(await screen.findByTestId('booted')).toBeTruthy();
    expect(children).toHaveBeenCalledTimes(1);
    const [persistence, registerFlusher] = children.mock.calls[0]!;
    expect(persistence.storage).toBeTruthy();
    expect(persistence.repository).toBeTruthy();
    // The close-handshake registration hook (task 3): always passed, so the
    // booted app can plug its real flush into the gate's one registration.
    expect(typeof registerFlusher).toBe('function');
  });

  it('restartRequired shows a calm restart screen, no matter the state, and restarts on click', async () => {
    const restart = vi.fn().mockResolvedValue(undefined);
    render(
      <StorageGate admin={fakeAdmin({ status: () => Promise.resolve(restartRequired), restart })}>
        {() => <div>never</div>}
      </StorageGate>,
    );
    expect(
      await screen.findByRole('heading', { name: /Restart Snowdrop to finish/u }),
    ).toBeTruthy();
    expect(screen.queryByRole('heading', { name: 'Protect your data' })).toBeNull();

    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Restart Snowdrop' }));
    });
    await waitFor(() => {
      expect(restart).toHaveBeenCalledTimes(1);
    });
  });

  it('Start fresh that leaves something behind names it on the restart screen', async () => {
    const restart = vi.fn().mockResolvedValue(undefined);
    const locked = {
      ...needsSetup,
      state: 'locked' as const,
      reason: 'keyringSecretMissing' as const,
    };
    const eraseAll = () =>
      Promise.resolve({
        status: restartRequired,
        failures: ['~/snowdrop/vault: Permission denied'],
      });
    render(
      <StorageGate admin={fakeAdmin({ status: () => Promise.resolve(locked), eraseAll, restart })}>
        {() => <div>never</div>}
      </StorageGate>,
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Start fresh…' }));
    fireEvent.change(await screen.findByLabelText('Type ERASE to confirm'), {
      target: { value: 'ERASE' },
    });
    fireEvent.click(screen.getByRole('button', { name: 'Erase and start fresh' }));
    expect(await screen.findByText('~/snowdrop/vault: Permission denied')).toBeTruthy();
    expect(screen.getByRole('heading', { name: /Restart Snowdrop to finish/u })).toBeTruthy();
    expect(restart).not.toHaveBeenCalled();
  });

  it('failed shows the error detail behind a disclosure, and retries boot on click', async () => {
    const webcacheKey = vi
      .fn()
      .mockRejectedValueOnce(new Error('keyring secret missing'))
      .mockResolvedValue(randomKeyBase64());
    render(
      <StorageGate admin={fakeAdmin({ status: () => Promise.resolve(unlocked), webcacheKey })}>
        {() => <div data-testid="booted">ready</div>}
      </StorageGate>,
    );
    expect(
      await screen.findByRole('heading', { name: /couldn.t open its encrypted storage/u }),
    ).toBeTruthy();
    // The raw detail lives behind the "Details" disclosure, not the calm
    // lede paragraph (collapsed <details> content is still in the DOM —
    // see StorageSetup.test.tsx's note on the same pattern — so this checks
    // containment, not a query miss).
    const detail = screen.getByText('keyring secret missing');
    expect(detail.closest('details')).toBeTruthy();
    expect(screen.getByRole('alert').textContent).not.toContain('keyring secret missing');
    fireEvent.click(screen.getByText('Details'));
    expect(screen.getByText('keyring secret missing')).toBeTruthy();

    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    });
    expect(await screen.findByTestId('booted')).toBeTruthy();
    expect(webcacheKey).toHaveBeenCalledTimes(2);
  });
});

describe('StorageGate: re-routes when a screen reports a new status', () => {
  it('finishing setup (skip the recovery key) boots the app', async () => {
    const status = vi.fn().mockResolvedValue(needsSetup);
    render(
      <StorageGate admin={fakeAdmin({ status, setup: () => Promise.resolve(unlocked) })}>
        {() => <div data-testid="booted">ready</div>}
      </StorageGate>,
    );
    await screen.findByText(/The key is kept in/u);
    await act(async () => {
      fireEvent.click(screen.getAllByRole('button', { name: 'Continue' })[0]!);
      await Promise.resolve();
    });
    act(() => {
      fireEvent.click(screen.getByRole('button', { name: 'Skip for now' }));
    });
    expect(await screen.findByTestId('booted')).toBeTruthy();
  });

  it('retrying from the unavailable screen can boot the app once storage is unlocked', async () => {
    const status = vi.fn().mockResolvedValueOnce(unavailable).mockResolvedValueOnce(unlocked);
    render(
      <StorageGate admin={fakeAdmin({ status })}>
        {() => <div data-testid="booted">ready</div>}
      </StorageGate>,
    );
    await screen.findByRole('heading', { name: /Snowdrop is already open/u });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
      await Promise.resolve();
    });
    expect(await screen.findByTestId('booted')).toBeTruthy();
  });
});
