// @vitest-environment node
/**
 * The phone removes this computer from the account: what Snowdrop does with what it has stored, and
 * what decides whether the link screen can show again.
 */
import { describe, expect, it } from 'vitest';
import { SELF_ACI, SELF_NUMBER } from '@/core/backend/signal-cli/fixtures/envelopes';
import { FakeDaemon, flush } from '@/core/backend/signal-cli/testing';
import { makeMessage } from '@/core/domain/testing';
import { directConversationId } from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import {
  createMemoryStorage,
  MemoryMessageRepository,
  type KeyValueStorage,
} from '@/core/persistence';
import { createSnowdrop } from './createSnowdrop';
import { screenFor } from './routing';

const PEER = 'aaaaaaaa-0000-4000-8000-000000000001';
const CHAT = directConversationId(PEER);

/** Storage as a linked install has it: signal-cli chosen, `account` remembered. */
function settings(account: string | null): KeyValueStorage {
  return createMemoryStorage({
    'snowdrop.settings': JSON.stringify({
      v: 2,
      data: { connection: { backend: 'signal-cli', daemonUrl: '/signal-cli', account } },
    }),
  });
}

async function storedHistory(): Promise<MemoryMessageRepository> {
  const repository = new MemoryMessageRepository();
  await repository.upsertMany([makeMessage({ conversationId: CHAT, body: 'kept' })], {
    backfill: false,
    merge: (_, incoming) => incoming,
  });
  return repository;
}

/** Starts the app and lets every bounded retry of the account run out. */
async function start(
  daemon: FakeDaemon,
  storage: KeyValueStorage,
  repository: MemoryMessageRepository,
) {
  const scheduler = new ManualScheduler(Date.now());
  const app = createSnowdrop({
    storage,
    fetch: daemon.fetch,
    repository,
    clock: scheduler,
    scheduler,
  });
  let settled = false;
  const started = app
    .start()
    .catch((error: unknown) => error)
    .finally(() => {
      settled = true;
    });
  // The backend module loads for real, so wait in real time while the retry delays are skipped.
  while (!(settled as boolean)) {
    await flush();
    await new Promise((resolve) => setTimeout(resolve, 1));
    scheduler.advance(2_000);
  }
  await started;
  return app;
}

const screen = (phase: Parameters<typeof screenFor>[0]) =>
  screenFor(phase, { chosen: true, matches: true, backend: 'signal-cli', desktop: true });

describe('the phone removed this device (signal-cli)', () => {
  // What signal-cli 0.14.8 answers after a restart once the server refused it: no accounts.
  const removed = () => new FakeDaemon().reply('listAccounts', []);

  it('erases nothing, and never offers the link screen while an account is remembered', async () => {
    const storage = settings(SELF_ACI);
    const repository = await storedHistory();
    const daemon = removed();
    const app = await start(daemon, storage, repository);

    const session = app.stores.session.getState();
    expect(session.error?.kind).toBe('account-unavailable');
    expect(screen(session.phase)).toBe('shell');
    expect(daemon.callsTo('startLink')).toHaveLength(0);
    expect(await repository.count(CHAT)).toBe(1);
    expect(app.stores.settings.getState().connection.account).toBe(SELF_ACI);
    await app.dispose();
  });

  it('offers the link screen once no account is remembered, with the history still there', async () => {
    const repository = await storedHistory();
    const app = await start(removed(), settings(null), repository);

    expect(screen(app.stores.session.getState().phase)).toBe('connection-setup');
    expect(await repository.count(CHAT)).toBe(1);
    await app.dispose();
  });

  // The message store is one per install, not per account: whatever makes the link screen reachable
  // without signing out has to refuse or clear for a different account.
  it('would show the stored history under a different account linked without signing out', async () => {
    const other = 'bbbbbbbb-0000-4000-8000-000000000002';
    const repository = await storedHistory();
    const daemon = new FakeDaemon()
      .reply('listAccounts', [{ number: '+15550009999', aci: other }])
      .reply('listContacts', [])
      .reply('listGroups', []);
    const app = await start(daemon, settings(null), repository);

    expect(other).not.toBe(SELF_ACI);
    expect(await repository.count(CHAT)).toBe(1);
    await app.dispose();
  });
});

describe('the phone removed this device (snowdrop-daemon)', () => {
  // The daemon keeps the account listed and refuses every call for it (its EQUIVALENCE.md, 17).
  it('fails to connect, erases nothing and offers no link screen', async () => {
    const storage = settings(SELF_ACI);
    const repository = await storedHistory();
    const refuse = () => ({
      error: { code: -1, message: `User ${SELF_NUMBER} is not registered.` },
    });
    const daemon = new FakeDaemon()
      .reply('listAccounts', [{ number: SELF_NUMBER, aci: SELF_ACI }])
      .handle('listContacts', refuse)
      .handle('listGroups', refuse);
    const app = await start(daemon, storage, repository);

    const session = app.stores.session.getState();
    expect(session.error?.kind).toBe('unregistered');
    expect(screen(session.phase)).toBe('shell');
    expect(await repository.count(CHAT)).toBe(1);
    await app.dispose();
  });
});
