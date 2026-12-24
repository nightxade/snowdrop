// @vitest-environment node
/**
 * The phone removed this computer: when "link again" is offered (only for a refused account), that history stays
 * readable meanwhile, and what linking again does with the same account and with another one.
 */
import { describe, expect, it } from 'vitest';
import { HttpTransport, SignalCliBackend } from '@/core/backend/signal-cli';
import { SELF_NUMBER } from '@/core/backend/signal-cli/fixtures/envelopes';
import { FakeDaemon, flush } from '@/core/backend/signal-cli/testing';
import { directConversationId } from '@/core/domain';
import { makeConversation, makeMessage } from '@/core/domain/testing';
import { ManualScheduler } from '@/core/lib';
import {
  createMemoryStorage,
  MemoryMessageRepository,
  type KeyValueStorage,
} from '@/core/persistence';
import { BackendRegistry, BUILTIN_BACKENDS } from './backends';
import { createSnowdrop, type Snowdrop } from './createSnowdrop';

const PEER = 'aaaaaaaa-0000-4000-8000-000000000001';
const CHAT = directConversationId(PEER);

/** The shell's side: what signal-cli's files say, and the staged link. */
class FakeShell {
  isRefused = false;
  sameAccount = true;
  readonly calls: string[] = [];
  readonly relink = {
    refused: (account: string) => {
      this.calls.push(`refused ${account}`);
      return Promise.resolve(this.isRefused);
    },
    begin: (account: string) => {
      this.calls.push(`begin ${account}`);
      return Promise.resolve();
    },
    complete: () => {
      this.calls.push('complete');
      if (this.sameAccount) this.isRefused = false;
      return Promise.resolve(this.sameAccount);
    },
    cancel: () => {
      this.calls.push('cancel');
      return Promise.resolve();
    },
  };
}

function healthy(): FakeDaemon {
  return new FakeDaemon()
    .reply('listAccounts', [{ number: SELF_NUMBER }])
    .reply('listContacts', [
      { number: '+15550000002', uuid: PEER, name: 'Ada', messageExpirationTime: 0 },
    ])
    .reply('listGroups', [])
    .reply('startLink', { deviceLinkUri: 'sgnl://linkdevice?x' })
    .reply('finishLink', { number: SELF_NUMBER })
    .reply('subscribeReceive', 0);
}

function linkedStorage(): KeyValueStorage {
  return createMemoryStorage({
    'snowdrop.settings': JSON.stringify({
      v: 2,
      data: {
        connection: { backend: 'signal-cli', daemonUrl: '/signal-cli', account: SELF_NUMBER },
      },
    }),
  });
}

function instance(
  daemon: FakeDaemon,
  shell: FakeShell,
  storage: KeyValueStorage,
  repository: MemoryMessageRepository,
) {
  const scheduler = new ManualScheduler(Date.now());
  const builtin = BUILTIN_BACKENDS.find((b) => b.kind === 'signal-cli');
  if (!builtin) throw new Error('no signal-cli');
  const backends = new BackendRegistry([
    {
      ...builtin,
      load: () =>
        Promise.resolve((env) => {
          const transport = new HttpTransport({
            baseUrl: '/signal-cli',
            fetch: daemon.fetch,
            scheduler: env.scheduler,
          });
          return new SignalCliBackend({
            baseUrl: '/signal-cli',
            transport: Object.assign(transport, { relink: shell.relink }),
            account: env.connection.account,
            clock: env.clock,
            scheduler: env.scheduler,
            storage: env.storage,
            onAccountSelected: (account) => {
              env.updateConnection({ account });
            },
          });
        }),
    },
  ]);
  const app = createSnowdrop({ storage, repository, backends, clock: scheduler, scheduler });
  return { app, scheduler };
}

/** Lets `work` finish, skipping the backend's waits. */
async function run<T>(scheduler: ManualScheduler, work: Promise<T>): Promise<T | undefined> {
  let settled = false;
  const done = work
    .catch(() => undefined)
    .finally(() => {
      settled = true;
    });
  while (!(settled as boolean)) {
    await flush();
    await new Promise((resolve) => setTimeout(resolve, 1));
    scheduler.advance(2_000);
  }
  return done;
}

async function until(scheduler: ManualScheduler, check: () => boolean): Promise<void> {
  for (let i = 0; i < 200 && !check(); i++) {
    await flush();
    await new Promise((resolve) => setTimeout(resolve, 1));
    scheduler.advance(2_000);
  }
  expect(check()).toBe(true);
}

async function storedHistory(): Promise<MemoryMessageRepository> {
  const repository = new MemoryMessageRepository();
  await repository.upsertMany([makeMessage({ conversationId: CHAT, body: 'kept' })], {
    backfill: false,
    merge: (_, incoming) => incoming,
  });
  return repository;
}

const session = (app: Snowdrop) => app.stores.session.getState();

/** A first run while linked, so the app has saved what it shows. */
async function usedOnce(storage: KeyValueStorage, repository: MemoryMessageRepository) {
  const { app, scheduler } = instance(healthy(), new FakeShell(), storage, repository);
  await run(scheduler, app.start());
  expect(session(app).phase).toBe('ready');
  app.stores.conversations
    .getState()
    .upsertMany([makeConversation({ id: CHAT, memberIds: [SELF_NUMBER, PEER] })]);
  scheduler.advance(40_000);
  app.flush();
  await app.dispose();
}

describe('link again', () => {
  it('is not offered for an account that only did not load', async () => {
    const daemon = healthy().reply('listAccounts', []);
    const { app, scheduler } = instance(
      daemon,
      new FakeShell(),
      linkedStorage(),
      await storedHistory(),
    );
    await run(scheduler, app.start());
    expect(session(app).error?.kind).toBe('account-unavailable');
    await app.dispose();
  });

  it('is not offered when signal-cli cannot be reached', async () => {
    const daemon = healthy();
    daemon.up = false;
    const shell = new FakeShell();
    const { app, scheduler } = instance(daemon, shell, linkedStorage(), await storedHistory());
    await run(scheduler, app.start());
    expect(session(app).error?.kind).toBe('unreachable');
    await app.dispose();
  });

  it('is offered at once when signal-cli lists no account and has marked ours refused', async () => {
    const storage = linkedStorage();
    const repository = await storedHistory();
    await usedOnce(storage, repository);

    const shell = new FakeShell();
    shell.isRefused = true;
    const daemon = healthy().reply('listAccounts', []);
    const { app, scheduler } = instance(daemon, shell, storage, repository);
    await run(scheduler, app.start());

    expect(session(app).error?.kind).toBe('account-refused');
    expect(daemon.callsTo('listAccounts')).toHaveLength(1);
    // What was there is still shown, and nothing keeps trying.
    expect(session(app).phase).toBe('degraded');
    expect(session(app).retrying).toBe(false);
    expect(app.stores.contacts.getState().byId[PEER]?.name).toBe('Ada');
    expect(app.stores.conversations.getState().byId[CHAT]).toBeDefined();
    await app.dispose();
  });

  it('is offered when snowdrop-daemon answers that our account is not registered', async () => {
    const shell = new FakeShell();
    shell.isRefused = true;
    const refuse = () => ({
      error: { code: -1, message: `User ${SELF_NUMBER} is not registered.` },
    });
    const daemon = healthy().handle('listContacts', refuse).handle('listGroups', refuse);
    const { app, scheduler } = instance(daemon, shell, linkedStorage(), await storedHistory());
    await run(scheduler, app.start());
    expect(session(app).error?.kind).toBe('account-refused');
    await app.dispose();
  });

  it('is offered when the server refuses the account while the app is running', async () => {
    const shell = new FakeShell();
    const { app, scheduler } = instance(healthy(), shell, linkedStorage(), await storedHistory());
    await run(scheduler, app.start());
    shell.isRefused = true;
    await until(scheduler, () => session(app).error?.kind === 'account-refused');
    expect(session(app).phase).toBe('degraded');
    await app.dispose();
  });

  async function refusedInstance(sameAccount: boolean) {
    const storage = linkedStorage();
    const repository = await storedHistory();
    await usedOnce(storage, repository);
    const shell = new FakeShell();
    shell.isRefused = true;
    shell.sameAccount = sameAccount;
    const daemon = healthy();
    daemon.handle('listAccounts', () => ({
      result: shell.isRefused ? [] : [{ number: SELF_NUMBER }],
    }));
    const { app, scheduler } = instance(daemon, shell, storage, repository);
    await run(scheduler, app.start());
    return { app, scheduler, shell, repository };
  }

  it('links the same account again and connects, with nothing lost', async () => {
    const { app, scheduler, shell, repository } = await refusedInstance(true);
    const { uri } = await app.backend.relink.start();
    await app.backend.relink.finish(uri, 'Snowdrop');
    await run(scheduler, app.relinked());

    expect(shell.calls).toContain(`begin ${SELF_NUMBER}`);
    expect(session(app).phase).toBe('ready');
    expect(session(app).error).toBeNull();
    expect(await repository.count(CHAT)).toBe(1);
    await app.dispose();
  });

  it('refuses another account and leaves the app as it was', async () => {
    const { app, shell, repository } = await refusedInstance(false);
    const { uri } = await app.backend.relink.start();
    await expect(app.backend.relink.finish(uri, 'Snowdrop')).rejects.toMatchObject({
      kind: 'wrong-account',
    });
    expect(shell.isRefused).toBe(true);
    expect(session(app).error?.kind).toBe('account-refused');
    expect(app.stores.settings.getState().connection.account).toBe(SELF_NUMBER);
    expect(await repository.count(CHAT)).toBe(1);
    await app.dispose();
  });
});
