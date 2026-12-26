// @vitest-environment node
import { describe, expect, it, vi } from 'vitest';
import {
  directConversationId,
  groupConversationId,
  messageId,
  systemMessageId,
  type ConnectionStatus,
} from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import { createMemoryStorage, MemoryMessageRepository } from '@/core/persistence';
import { SyncService } from '@/core/services';
import { createStores, selectMessageRequestState } from '@/core/stores';
import type { BackendEvents } from '../types';
import type { AttachmentStager, Thumbnailer } from './attachments';
import { SignalCliError } from './errors';
import {
  ALICE,
  ALICE_NUMBER,
  BOB,
  BOB_NUMBER,
  dataMessage,
  fixtures,
  groupInfo,
  receive,
  GROUP_ID,
  SELF_ACI,
  SELF_NUMBER,
  T0,
} from './fixtures/envelopes';
import { DIRECTORY_TTL_MS } from './directory';
import { HttpTransport } from './httpTransport';
import { SignalCliBackend } from './SignalCliBackend';
import { peersStorageKey } from './storageKeys';
import { FakeDaemon, flush } from './testing';
import type {
  EventSubscription,
  EventSubscriptionOptions,
  RpcParams,
  RpcReply,
  SignalCliTransport,
  TransportCallOptions,
} from './transport';

const GROUP = groupConversationId(GROUP_ID);

const contact = (uuid: string, number: string, name: string, extra: object = {}) => ({
  number,
  uuid,
  username: null,
  name,
  givenName: null,
  familyName: null,
  nickName: null,
  nickGivenName: null,
  nickFamilyName: null,
  note: null,
  color: null,
  isArchived: false,
  isBlocked: false,
  isHidden: false,
  messageExpirationTime: 0,
  profileSharing: true,
  unregistered: false,
  profile: {
    lastUpdateTimestamp: T0,
    givenName: name.split(' ')[0],
    familyName: null,
    about: null,
    aboutEmoji: null,
    hasAvatar: false,
    mobileCoinAddress: null,
  },
  ...extra,
});

const group = (overrides: object = {}) => ({
  id: GROUP_ID,
  name: 'Climbing Club',
  description: 'Weekend sends',
  isMember: true,
  isBlocked: false,
  messageExpirationTime: 0,
  members: [
    { number: SELF_NUMBER, uuid: SELF_ACI, isAdmin: true },
    { number: ALICE_NUMBER, uuid: ALICE, isAdmin: false },
  ],
  pendingMembers: [],
  requestingMembers: [],
  admins: [{ number: SELF_NUMBER, uuid: SELF_ACI }],
  banned: [],
  permissionAddMember: 'EVERY_MEMBER',
  permissionEditDetails: 'EVERY_MEMBER',
  permissionSendMessage: 'EVERY_MEMBER',
  groupInviteLink: null,
  isTerminated: false,
  ...overrides,
});

function daemonWithAccount() {
  const groups = [group()];
  const contacts = [
    contact(SELF_ACI, SELF_NUMBER, 'Me Myself'),
    contact(ALICE, ALICE_NUMBER, 'Alice Liddell', { messageExpirationTime: 3600 }),
    contact(BOB, BOB_NUMBER, 'Bob Ross'),
  ];
  const daemon = new FakeDaemon()
    .reply('listAccounts', [{ number: SELF_NUMBER, aci: SELF_ACI }])
    .handle('listContacts', () => ({ result: contacts }))
    .handle('listGroups', (params) => ({
      result: params.groupId
        ? groups.filter((g) => (params.groupId as string[]).includes(g.id))
        : groups,
    }))
    .reply('send', { timestamp: T0 + 1000, results: [] })
    .reply('sendReaction', { timestamp: 1, results: [] })
    .reply('remoteDelete', { timestamp: 1, results: [] })
    .reply('sendAdminDelete', { timestamp: 1, results: [] })
    .reply('sendPinMessage', { timestamp: 1, results: [] })
    .reply('sendUnpinMessage', { timestamp: 1, results: [] })
    .reply('sendPollCreate', { timestamp: T0 + 2000, results: [] })
    .reply('sendPollVote', { timestamp: 1, results: [] })
    .reply('sendPollTerminate', { timestamp: 1, results: [] })
    .reply('sendTyping', {})
    .reply('sendReceipt', { timestamp: 1, results: [] })
    .reply('updateGroup', { timestamp: 1, results: [] })
    .reply('updateContact', {})
    .reply('sendMessageRequestResponse', { timestamp: 1, results: [] })
    .reply('block', {})
    .reply('unblock', {})
    .reply('quitGroup', { timestamp: 1, results: [] })
    .reply('sendSyncRequest', {})
    .reply('getAttachment', { data: 'aGVsbG8=' })
    .reply('requestAttachmentBackfill', { accepted: true });
  return { daemon, groups, contacts };
}

function setup(
  options: {
    account?: string;
    daemon?: FakeDaemon;
    thumbnailer?: Thumbnailer;
    stager?: AttachmentStager;
    /** The fake daemon stands in for one that sends signal-cli's patched notifications (socket mode). */
    deliversNotifications?: boolean;
  } = {},
) {
  const made = options.daemon
    ? { daemon: options.daemon, groups: [], contacts: [] }
    : daemonWithAccount();
  const scheduler = new ManualScheduler(T0 + 1000);
  const storage = createMemoryStorage();
  const onAccountSelected = vi.fn();
  const debug = vi.fn();
  const backend = new SignalCliBackend({
    baseUrl: '/signal-cli',
    account: options.account ?? null,
    fetch: made.daemon.fetch,
    clock: scheduler,
    scheduler,
    random: () => 0,
    storage,
    onAccountSelected,
    debug,
    ...(options.thumbnailer ? { thumbnailer: options.thumbnailer } : {}),
    ...(options.stager ? { stager: options.stager } : {}),
    ...(options.deliversNotifications === undefined
      ? {}
      : { deliversNotifications: options.deliversNotifications }),
  });
  const statuses: ConnectionStatus[] = [];
  backend.on('status', (s) => statuses.push(s));
  return { ...made, scheduler, storage, backend, statuses, onAccountSelected, debug };
}

function collect<E extends keyof BackendEvents>(backend: SignalCliBackend, event: E) {
  const events: BackendEvents[E][] = [];
  backend.on(event, (p) => events.push(p));
  return events;
}

async function connected(options: Parameters<typeof setup>[0] = {}) {
  const s = setup(options);
  await s.backend.connect();
  await flush();
  return s;
}

/**
 * Wraps a `FakeDaemon`-backed `HttpTransport` with a `restart()`: the HTTP
 * transport itself has none (restarting a daemon the user runs isn't
 * Snowdrop's job), but the desktop transport does — this stands in for it
 * so `SignalCliBackend`'s account recovery (`resolveAccount`) can be tested
 * without the whole Tauri IPC layer.
 */
class RestartingTransport implements SignalCliTransport {
  restartCalls = 0;
  private readonly inner: HttpTransport;

  constructor(
    daemon: FakeDaemon,
    private readonly onRestart: () => void,
  ) {
    this.inner = new HttpTransport({ baseUrl: '/signal-cli', fetch: daemon.fetch });
  }

  get resumeScope(): string {
    return this.inner.resumeScope;
  }

  get description(): string {
    return this.inner.description;
  }

  check(options: TransportCallOptions): Promise<void> {
    return this.inner.check(options);
  }

  request(
    method: string,
    params: RpcParams | undefined,
    options: TransportCallOptions,
  ): Promise<RpcReply> {
    return this.inner.request(method, params, options);
  }

  subscribe(options: EventSubscriptionOptions): EventSubscription {
    return this.inner.subscribe(options);
  }

  restart(): Promise<void> {
    this.restartCalls++;
    this.onRestart();
    return Promise.resolve();
  }
}

describe('SignalCliBackend: connection', () => {
  it('checks the daemon, selects the account and subscribes to its events', async () => {
    const { backend, daemon, statuses, onAccountSelected } = await connected();
    expect(statuses).toEqual(['connecting', 'online']);
    expect(backend.getStatus()).toBe('online');
    expect(backend.account).toBe(SELF_ACI);
    expect(onAccountSelected).toHaveBeenCalledWith(SELF_ACI);
    expect(daemon.streamUrls).toEqual([
      `/signal-cli/api/v1/events?account=${encodeURIComponent(SELF_ACI)}`,
    ]);
    expect(daemon.callsTo('listContacts')[0]).toEqual({ allRecipients: true, account: SELF_ACI });
    await backend.disconnect();
    expect(backend.getStatus()).toBe('offline');
    expect(daemon.lastStream!.closed).toBe(true);
  });

  it('prefers the configured account (by number) in multi-account daemons', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('listAccounts', [
      { number: '+15559999999', aci: 'other-aci' },
      { number: SELF_NUMBER, aci: SELF_ACI },
    ]);
    const { backend, onAccountSelected } = await connected({ daemon, account: SELF_NUMBER });
    // signal-cli 0.14.11 began to list the ACI. What Snowdrop keeps for the account is stored under
    // the name it had, so it keeps that name.
    expect(backend.account).toBe(SELF_NUMBER);
    expect(onAccountSelected).not.toHaveBeenCalled();
    await backend.disconnect();
  });

  it('fails with no-account when nothing is linked yet', async () => {
    const daemon = new FakeDaemon().reply('listAccounts', []);
    const { backend, statuses } = setup({ daemon });
    await expect(backend.connect()).rejects.toMatchObject({ kind: 'no-account' });
    expect(statuses.at(-1)).toBe('error');
  });

  it('recovers a previously-linked account signal-cli failed to load, by restarting and rechecking', async () => {
    // Simulates signal-cli's MultiAccountManager dropping the account after
    // a transient failure checking it against the server on startup: it
    // answers `listAccounts` with none, until something gives it a fresh
    // process (`restart`).
    let loaded = false;
    const daemon = new FakeDaemon()
      .handle('listAccounts', () => ({
        result: loaded ? [{ number: SELF_NUMBER, aci: SELF_ACI }] : [],
      }))
      .handle('listContacts', () => ({ result: [] }))
      .handle('listGroups', () => ({ result: [] }));
    const scheduler = new ManualScheduler(T0 + 1000);
    const transport = new RestartingTransport(daemon, () => {
      loaded = true;
    });
    const backend = new SignalCliBackend({
      baseUrl: '/signal-cli',
      account: SELF_NUMBER, // this device has linked before
      transport,
      clock: scheduler,
      scheduler,
      random: () => 0,
      storage: createMemoryStorage(),
    });
    const connectPromise = backend.connect();
    await flush();
    // The first (empty) listAccounts queued a restart-and-recheck, 2s out —
    // never an immediate "no-account".
    expect(scheduler.pending).toBe(1);
    scheduler.advance(2_000);
    await flush();
    await connectPromise;
    expect(transport.restartCalls).toBe(1);
    expect(backend.getStatus()).toBe('online');
    expect(backend.account).toBe(SELF_NUMBER);
    await backend.disconnect();
  });

  it('gives up as account-unavailable, never no-account, once the bounded backoff is exhausted', async () => {
    const daemon = new FakeDaemon().reply('listAccounts', []);
    const scheduler = new ManualScheduler(T0 + 1000);
    const transport = new RestartingTransport(daemon, () => {
      // Restarting never helps in this scenario (e.g. the account is really gone).
    });
    const backend = new SignalCliBackend({
      baseUrl: '/signal-cli',
      account: SELF_NUMBER,
      transport,
      clock: scheduler,
      scheduler,
      random: () => 0,
      storage: createMemoryStorage(),
    });
    const connectPromise = backend.connect().catch((e: unknown) => e);
    // The documented schedule: 2s, 5s, 15s, 30s — one restart at each step.
    for (const ms of [2_000, 5_000, 15_000, 30_000]) {
      await flush();
      scheduler.advance(ms);
    }
    await flush();
    const error = await connectPromise;
    expect(error).toMatchObject({ kind: 'account-unavailable' });
    expect(transport.restartCalls).toBe(4);
    expect(backend.getStatus()).toBe('error');
  });

  it('fails with unreachable when the daemon is down', async () => {
    const daemon = new FakeDaemon();
    daemon.up = false;
    const { backend } = setup({ daemon });
    const error: unknown = await backend.connect().catch((e: unknown) => e);
    expect(error).toBeInstanceOf(SignalCliError);
    expect((error as SignalCliError).kind).toBe('unreachable');
    expect(backend.getStatus()).toBe('error');
  });

  it('reconnects the stream, resuming from the last event id in memory', async () => {
    const { backend, daemon, scheduler, statuses } = await connected();
    daemon.lastStream!.push(
      `id:run-5\nevent:receive\ndata:${JSON.stringify(fixtures.typingStarted)}\n\n`,
    );
    await flush();
    daemon.lastStream!.end();
    await flush();
    expect(statuses.at(-1)).toBe('connecting');
    scheduler.advance(1000);
    await flush();
    expect(daemon.lastStream!.headers.get('Last-Event-ID')).toBe('run-5');
    expect(statuses.at(-1)).toBe('online');
    await backend.disconnect();
  });

  it("connect() while the stream waits to retry skips the wait (the UI's Retry)", async () => {
    const { backend, daemon, statuses } = await connected();
    const first = daemon.lastStream;
    first!.end();
    await flush();
    expect(statuses.at(-1)).toBe('connecting');
    // No scheduler advance: the retry timer has not fired.
    await backend.connect();
    await flush();
    expect(daemon.lastStream).not.toBe(first);
    expect(statuses.at(-1)).toBe('online');
    await backend.disconnect();
  });

  it('persists the resume position only when acknowledged, after the events', async () => {
    const { backend, daemon, scheduler, storage } = await connected();
    const order: string[] = [];
    backend.on('message', (m) => order.push(`message:${m.sentAt}`));
    backend.on('checkpoint', (c) => order.push(`checkpoint:${c.cursor}`));
    daemon.lastStream!.push(
      `id:run-7\nevent:receive\ndata:${JSON.stringify(fixtures.dmText)}\n\n` +
        `id:run-8\nevent:receive\ndata:"not an envelope"\n\n`,
    );
    await flush();
    await backend.idle();
    expect(order).toEqual([`message:${T0}`, 'checkpoint:run-7', 'checkpoint:run-8']);
    const key = `snowdrop.signal-cli.cursor.http.${SELF_ACI}`;
    // Not acknowledged ⇒ a reload would re-deliver (never lose) these events.
    expect(storage.getItem(key)).toBeNull();
    backend.acknowledge('run-7');
    expect(storage.getItem(key)).toBe('run-7');
    await backend.disconnect();

    const again = new SignalCliBackend({
      baseUrl: '/signal-cli',
      fetch: daemon.fetch,
      storage,
      scheduler,
    });
    await again.connect();
    await flush();
    expect(daemon.lastStream!.headers.get('Last-Event-ID')).toBe('run-7');
    await again.disconnect();
  });

  it('maps a receiveCaughtUp SSE event to the caughtUp backend event', async () => {
    const { backend, daemon } = await connected();
    const caughtUp = collect(backend, 'caughtUp');
    const order: string[] = [];
    backend.on('caughtUp', () => order.push('caughtUp'));
    backend.on('checkpoint', (c) => order.push(`checkpoint:${c.cursor}`));
    daemon.lastStream!.push(
      `id:run-9\nevent:receiveCaughtUp\ndata:${JSON.stringify({ account: SELF_ACI })}\n\n`,
    );
    await flush();
    await backend.idle();
    expect(caughtUp).toEqual([{ seq: 0 }]);
    // No envelope to apply, but the event still advances (and can be acknowledged
    // for) the resume position like any other.
    expect(order).toEqual(['caughtUp', 'checkpoint:run-9']);
    await backend.disconnect();
  });

  it('maps a receiveCatchingUp SSE event to the catchingUp backend event, in order', async () => {
    const { backend, daemon } = await connected();
    const order: string[] = [];
    backend.on('catchingUp', () => order.push('catchingUp'));
    backend.on('caughtUp', () => order.push('caughtUp'));
    backend.on('checkpoint', (c) => order.push(`checkpoint:${c.cursor}`));
    daemon.lastStream!.push(
      `id:run-8\nevent:receiveCatchingUp\ndata:${JSON.stringify({ account: SELF_ACI })}\n\n`,
    );
    daemon.lastStream!.push(
      `id:run-9\nevent:receiveCaughtUp\ndata:${JSON.stringify({ account: SELF_ACI })}\n\n`,
    );
    await flush();
    await backend.idle();
    expect(order).toEqual(['catchingUp', 'checkpoint:run-8', 'caughtUp', 'checkpoint:run-9']);
    await backend.disconnect();
  });

  it('reports the catching-up signal only on build 21 or later', async () => {
    for (const [version, expected] of [
      ['0.14.8-snowdrop-history.20', false],
      ['0.14.8-snowdrop-history.21', true],
      ['0.14.8', false],
    ] as const) {
      const { daemon } = daemonWithAccount();
      daemon.reply('version', { version });
      const { backend } = await connected({ daemon, deliversNotifications: true });
      expect(backend.capabilities.features.has('catchingUpSignal')).toBe(expected);
      await backend.disconnect();
      expect(backend.capabilities.features.has('catchingUpSignal')).toBe(false);
    }
  });

  it('reports the ordered catching-up signal only on build 23 or later', async () => {
    for (const [version, expected] of [
      ['0.14.8-snowdrop-history.22', false],
      ['0.14.8-snowdrop-history.23', true],
      ['0.14.8', false],
    ] as const) {
      const { daemon } = daemonWithAccount();
      daemon.reply('version', { version });
      const { backend } = await connected({ daemon, deliversNotifications: true });
      expect(backend.capabilities.features.has('orderedCatchingUp')).toBe(expected);
      await backend.disconnect();
      expect(backend.capabilities.features.has('orderedCatchingUp')).toBe(false);
    }
  });

  it('does not offer the catching-up signals over HTTP, whose event stream never sends them', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.30' });
    const { backend } = await connected({ daemon });
    const { features } = backend.capabilities;
    expect(features.has('catchingUpSignal')).toBe(false);
    expect(features.has('orderedCatchingUp')).toBe(false);
    // Other build-dependent features are untouched.
    expect(features.has('readSync')).toBe(true);
    await backend.disconnect();
  });

  it('can connect again after the stream failed fatally', async () => {
    const { daemon } = daemonWithAccount();
    daemon.eventStatuses = [400];
    const { backend, statuses } = await connected({ daemon });
    expect(statuses.at(-1)).toBe('error');
    await backend.connect();
    await flush();
    expect(statuses.at(-1)).toBe('online');
    expect(daemon.streams).toHaveLength(1);
    await backend.disconnect();
  });

  it('reports an error status when the stream is refused (e.g. unknown account)', async () => {
    const { daemon } = daemonWithAccount();
    daemon.eventStatuses = [400];
    const { backend, statuses } = await connected({ daemon });
    expect(statuses.at(-1)).toBe('error');
    await backend.disconnect();
  });

  it('detects custom-emoji support from the connected daemon version string', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.11' });
    const { backend } = await connected({ daemon });
    expect(backend.capabilities.features.has('customEmojiDelivery')).toBe(true);
    await backend.disconnect();
    // A fresh connect to a daemon that doesn't support it drops back to false.
    expect(backend.capabilities.features.has('customEmojiDelivery')).toBe(false);
  });

  it('treats a missing or unsupported version as no custom-emoji support', async () => {
    const { daemon } = daemonWithAccount();
    // No 'version' handler configured: FakeDaemon answers method-not-found.
    const { backend } = await connected({ daemon });
    expect(backend.capabilities.features.has('customEmojiDelivery')).toBe(false);
    await backend.disconnect();
  });

  it('detects attachment-backfill support from the connected daemon version string (patches/signal-cli 0014)', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.14' });
    const { backend } = await connected({ daemon });
    expect(backend.capabilities.features.has('attachmentBackfill')).toBe(true);
    await backend.disconnect();
    // A fresh connect to a daemon that doesn't support it drops back to false.
    expect(backend.capabilities.features.has('attachmentBackfill')).toBe(false);
  });

  it('treats an older patched build as no attachment-backfill support', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.13' });
    const { backend } = await connected({ daemon });
    expect(backend.capabilities.features.has('attachmentBackfill')).toBe(false);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: attachment backfill (patches/signal-cli 0014)', () => {
  it('sends requestAttachmentBackfill with the DM recipient, author, timestamp and attachment ids', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.14' });
    const { backend } = await connected({ daemon });
    const conversationId = directConversationId(ALICE);

    await backend.requestAttachmentBackfill(conversationId, ALICE, T0, ['att-1', 'att-2']);

    expect(daemon.callsTo('requestAttachmentBackfill')).toEqual([
      {
        recipient: ALICE,
        targetAuthor: ALICE,
        // A 64-bit timestamp travels as a decimal string, like other int64 RPC fields.
        targetTimestamp: String(T0),
        attachmentIds: ['att-1', 'att-2'],
        account: SELF_ACI,
      },
    ]);
    await backend.disconnect();
  });

  it('sends the group id instead of a recipient for a group conversation', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.14' });
    const { backend } = await connected({ daemon });

    await backend.requestAttachmentBackfill(GROUP, ALICE, T0, ['att-1']);

    const [call] = daemon.callsTo('requestAttachmentBackfill');
    expect(call).toMatchObject({
      groupId: GROUP_ID,
      targetAuthor: ALICE,
      targetTimestamp: String(T0),
    });
    expect(call).not.toHaveProperty('recipient');
    await backend.disconnect();
  });

  it('is a no-op against a daemon that does not support it', async () => {
    const { daemon } = daemonWithAccount();
    // No 'version' handler: the attachmentBackfill feature is absent.
    const { backend } = await connected({ daemon });

    await backend.requestAttachmentBackfill(directConversationId(ALICE), ALICE, T0, ['att-1']);

    expect(daemon.callsTo('requestAttachmentBackfill')).toEqual([]);
    await backend.disconnect();
  });

  it('maps an attachmentBackfill SSE event to the backend event', async () => {
    const { backend, daemon } = await connected();
    const events = collect(backend, 'attachmentBackfill');
    daemon.lastStream!.push(
      `id:run-10\nevent:attachmentBackfill\ndata:${JSON.stringify({
        targetAuthor: ALICE,
        targetTimestamp: T0,
        status: 'ready',
        attachmentIds: ['att-1', 'att-2'],
      })}\n\n`,
    );
    await flush();
    await backend.idle();
    expect(events).toEqual([
      {
        targetAuthorId: ALICE,
        targetSentAt: T0,
        status: 'ready',
        attachmentIds: ['att-1', 'att-2'],
      },
    ]);
    await backend.disconnect();
  });

  it('ignores a malformed attachmentBackfill event instead of crashing the stream', async () => {
    const { backend, daemon } = await connected();
    const events = collect(backend, 'attachmentBackfill');
    daemon.lastStream!.push(`id:run-11\nevent:attachmentBackfill\ndata:${JSON.stringify({})}\n\n`);
    await flush();
    await backend.idle();
    expect(events).toEqual([]);
    await backend.disconnect();
  });

  it('survives an attachmentBackfill event whose data is not JSON, and reads the next one', async () => {
    const { backend, daemon } = await connected();
    const events = collect(backend, 'attachmentBackfill');
    const statuses: string[] = [];
    backend.on('status', (s) => statuses.push(s));
    const opened = daemon.streams.length;
    daemon.lastStream!.push('id:run-12\nevent:attachmentBackfill\ndata:{not json\n\n');
    daemon.lastStream!.push(
      `id:run-13\nevent:attachmentBackfill\ndata:${JSON.stringify({
        targetAuthor: ALICE,
        targetTimestamp: 5,
        status: 'ready',
        attachmentIds: ['a'],
      })}\n\n`,
    );
    await flush();
    await backend.idle();
    expect(events).toHaveLength(1);
    expect(daemon.streams.length).toBe(opened);
    expect(statuses).toEqual([]);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: group re-checks', () => {
  it('a daemon failure on a scheduled group re-check is not an unhandled rejection', async () => {
    const unhandled: unknown[] = [];
    const onUnhandled = (reason: unknown) => unhandled.push(reason);
    process.on('unhandledRejection', onUnhandled);
    const { backend, daemon, scheduler } = await connected();
    daemon.handle('listGroups', () => ({ error: { code: -32603, message: 'boom' } }));
    scheduler.advance(5_000);
    await flush();
    await flush();
    process.off('unhandledRejection', onUnhandled);
    expect(unhandled).toEqual([]);
    expect(daemon.callsTo('listGroups').length).toBeGreaterThan(1);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: directory', () => {
  it('lists self, contacts and groups, and only shows a DM once it has activity', async () => {
    const { backend } = await connected();
    expect(await backend.getSelf()).toMatchObject({
      id: SELF_ACI,
      number: SELF_NUMBER,
      isSelf: true,
    });
    const contacts = await backend.listContacts();
    expect(contacts.map((c) => c.name)).toEqual(['Alice Liddell', 'Bob Ross']);

    // Alice and Bob both have profileSharing (Signal's "you've chatted, or
    // accepted their message request"), but neither has any recorded local
    // activity yet, so neither DM is listed — only the group (which we're a
    // current member of, regardless of whether anyone has written in it).
    const before = await backend.listConversations();
    expect(before).toEqual([
      {
        id: GROUP,
        kind: 'group',
        title: 'Climbing Club',
        description: 'Weekend sends',
        memberIds: [SELF_ACI, ALICE],
        adminIds: [SELF_ACI],
        expireTimerSec: 0,
        lastActivityAt: 0,
        pendingMemberIds: [],
        requestingMemberIds: [],
        bannedIds: [],
        permissions: {
          addMember: 'every-member',
          editDetails: 'every-member',
          sendMessages: 'every-member',
        },
      },
    ]);

    // A brand-new incoming message from a contact with no prior activity
    // (Alice) still creates/shows her chat; Bob (still no activity) does not.
    const updates = collect(backend, 'conversationUpdated');
    await backend.ingest(fixtures.dmText);
    expect(updates).toEqual([
      expect.objectContaining({
        id: directConversationId(ALICE),
        title: 'Alice Liddell',
        expireTimerSec: 3600,
      }),
    ]);
    const after = await backend.listConversations();
    expect(after.map((c) => c.id)).toEqual([GROUP, directConversationId(ALICE)]);
    expect(after.find((c) => c.id === directConversationId(ALICE))?.lastActivityAt).toBeGreaterThan(
      0,
    );
    await backend.disconnect();
  });

  it('(regression) folds group member and admin ids to the form DM history uses', async () => {
    const s = setup();
    // Alice's DM history lives under her number (from before her ACI was known).
    s.storage.setItem(
      `snowdrop.signal-cli.peers.${SELF_ACI}`,
      JSON.stringify({ peers: { [ALICE_NUMBER]: T0 }, aliases: {} }),
    );
    s.groups[0] = group({
      members: [
        { number: SELF_NUMBER, uuid: SELF_ACI, isAdmin: true },
        { number: ALICE_NUMBER, uuid: ALICE, isAdmin: true },
      ],
      admins: [
        { number: SELF_NUMBER, uuid: SELF_ACI },
        { number: ALICE_NUMBER, uuid: ALICE },
      ],
    });
    await s.backend.connect();
    await flush();
    await s.backend.listContacts();

    const [conv] = await s.backend.listConversations();
    expect(conv?.memberIds).toEqual([SELF_ACI, ALICE_NUMBER]);
    expect(conv?.adminIds).toEqual([SELF_ACI, ALICE_NUMBER]);
    await s.backend.disconnect();
  });

  it('diffs group updates into conversationUpdated + a system line', async () => {
    const { backend, groups } = await connected();
    groups[0] = group({
      name: 'Crux Collective',
      members: [...group().members, { number: BOB_NUMBER, uuid: BOB, isAdmin: false }],
    });
    const updates = collect(backend, 'conversationUpdated');
    const messages = collect(backend, 'message');
    await backend.ingest(fixtures.groupUpdate);
    expect(updates[0]).toMatchObject({ id: GROUP, title: 'Crux Collective' });
    expect(messages).toEqual([
      expect.objectContaining({
        id: systemMessageId(BOB, T0 + 80, 'group'),
        kind: 'system',
        systemText:
          'Bob Ross changed the group name to "Crux Collective". Bob Ross joined the group.',
      }),
    ]);
    await backend.disconnect();
  });

  it('re-lists contacts after a contacts sync and announces changes', async () => {
    const { backend, contacts } = await connected();
    contacts[2] = contact(BOB, BOB_NUMBER, 'Robert Ross');
    const updated = collect(backend, 'contactUpdated');
    await backend.ingest(fixtures.contactsSync);
    expect(updated.map((c) => c.name)).toEqual(['Robert Ross']);
    await backend.disconnect();
  });

  it('re-lists contacts after the phone asks for our profile to be fetched again, and announces our own change', async () => {
    const { backend, contacts, scheduler } = await connected();
    const updated = collect(backend, 'contactUpdated');
    const fetchLatest = receive('self', { syncMessage: {} });
    // Twice, a profile edit apart: neither may be answered with the listing the other already read.
    for (const [name, [given, family]] of [
      ['Ada Lovelace', ['Ada', 'Lovelace']],
      ['Ada King', ['Ada', 'King']],
    ] as const) {
      contacts[0] = contact(SELF_ACI, SELF_NUMBER, name, {
        name: null,
        profile: {
          lastUpdateTimestamp: T0,
          givenName: given,
          familyName: family,
          about: 'Hello',
          aboutEmoji: '🙂',
          hasAvatar: false,
          mobileCoinAddress: null,
        },
      });
      await backend.ingest(fetchLatest);
      scheduler.advance(30_000);
      await flush();
      expect(updated.at(-1)).toMatchObject({ id: SELF_ACI, isSelf: true, profileName: name });
    }
    await backend.disconnect();
  });

  it('re-lists groups too (not just contacts) after a contacts/groups sync, announcing new ones', async () => {
    const { backend, groups, daemon } = await connected();
    const NEW_GROUP_ID = 'bmV3Z3JvdXA=';
    groups.push(
      group({
        id: NEW_GROUP_ID,
        name: 'New Group',
        members: [{ number: SELF_NUMBER, uuid: SELF_ACI, isAdmin: true }],
        admins: [{ number: SELF_NUMBER, uuid: SELF_ACI }],
      }),
    );
    const updates = collect(backend, 'conversationUpdated');
    const before = daemon.callsTo('listGroups').length;
    // A GROUPS_SYNC lands just as plausibly as a CONTACTS_SYNC right after
    // linking; either bypasses the cache TTL for both lists.
    await backend.ingest(fixtures.groupsSync);
    expect(daemon.callsTo('listGroups')).toHaveLength(before + 1);
    expect(updates).toContainEqual(
      expect.objectContaining({ id: groupConversationId(NEW_GROUP_ID), title: 'New Group' }),
    );
    await backend.disconnect();
  });

  it('keeps re-checking groups post-connect while the count is still changing, then stops', async () => {
    const { backend, groups, daemon, scheduler } = await connected();
    const before = daemon.callsTo('listGroups').length;
    // 5s check: a new group showed up, so the chain keeps going.
    groups.push(
      group({
        id: 'bmV3MQ==',
        name: 'New 1',
        members: [{ number: SELF_NUMBER, uuid: SELF_ACI, isAdmin: true }],
      }),
    );
    scheduler.advance(5_000);
    await flush();
    expect(daemon.callsTo('listGroups')).toHaveLength(before + 1);
    // 20s check: another new group, still changing.
    groups.push(
      group({
        id: 'bmV3Mg==',
        name: 'New 2',
        members: [{ number: SELF_NUMBER, uuid: SELF_ACI, isAdmin: true }],
      }),
    );
    scheduler.advance(15_000);
    await flush();
    expect(daemon.callsTo('listGroups')).toHaveLength(before + 2);
    // 60s check: nothing new this time -> the chain stops.
    scheduler.advance(40_000);
    await flush();
    expect(daemon.callsTo('listGroups')).toHaveLength(before + 3);
    // The 180s check never happens.
    scheduler.advance(120_000);
    await flush();
    expect(daemon.callsTo('listGroups')).toHaveLength(before + 3);
    await backend.disconnect();
  });

  it('(regression) keeps checking while there are no groups yet, so a late sync still lands', async () => {
    const { backend, groups, daemon, scheduler } = await connected();
    // Freshly linked: the phone's sync hasn't arrived, so no groups at first.
    groups.splice(0);
    const updates = collect(backend, 'conversationUpdated');
    const before = daemon.callsTo('listGroups').length;
    scheduler.advance(5_000);
    await flush();
    scheduler.advance(15_000);
    await flush();
    // Two empty checks in a row must not end the chain.
    expect(daemon.callsTo('listGroups')).toHaveLength(before + 2);
    groups.push(
      group({
        id: 'bGF0ZQ==',
        name: 'Late Group',
        members: [{ number: SELF_NUMBER, uuid: SELF_ACI, isAdmin: true }],
      }),
    );
    scheduler.advance(40_000);
    await flush();
    expect(updates).toContainEqual(
      expect.objectContaining({ id: groupConversationId('bGF0ZQ=='), title: 'Late Group' }),
    );
    await backend.disconnect();
  });

  it('never lists an empty profileSharing contact as a DM, however it got that flag', async () => {
    const HIDDEN = 'c3333333-3333-4333-8333-333333333333';
    const GONE = 'd4444444-4444-4444-8444-444444444444';
    const daemon = new FakeDaemon()
      .reply('listAccounts', [{ number: SELF_NUMBER, aci: SELF_ACI }])
      .handle('listGroups', () => ({ result: [] }))
      .handle('listContacts', () => ({
        result: [
          contact(SELF_ACI, SELF_NUMBER, 'Me Myself'),
          // All profileSharing: true (the contact() fixture default) — a
          // group co-member, an accepted request, a plain synced contact —
          // none of them has ever exchanged a message with this device.
          contact(ALICE, ALICE_NUMBER, 'Alice Liddell'),
          contact(BOB, BOB_NUMBER, 'Bob Ross', { isBlocked: true }),
          contact(HIDDEN, '+15550003333', 'Hidden Helen', { isHidden: true }),
          contact(GONE, '+15550004444', 'Gone Gary', { unregistered: true }),
        ],
      }));
    const { backend } = setup({ daemon });
    await backend.connect();
    await flush();
    expect(await backend.listConversations()).toEqual([]);
    await backend.disconnect();
  });

  it('lists a contact as soon as it has live activity, deduping an alias already tracked', async () => {
    const s = setup();
    // Alice's recorded activity lives under her number (DirectPeers, see peers.ts).
    s.storage.setItem(
      `snowdrop.signal-cli.peers.${SELF_ACI}`,
      JSON.stringify({ peers: { [ALICE_NUMBER]: T0 }, aliases: {} }),
    );
    await s.backend.connect();
    await flush();
    const convs = await s.backend.listConversations();
    const aliceConvs = convs.filter(
      (c) => c.kind === 'direct' && c.memberIds.includes(ALICE_NUMBER),
    );
    expect(aliceConvs).toHaveLength(1);
    expect(aliceConvs[0]).toMatchObject({ lastActivityAt: T0 });
    await s.backend.disconnect();
  });

  it('syncContactsAndGroups asks the daemon to resend contacts/groups and force-re-lists', async () => {
    const { backend, daemon } = await connected();
    const beforeGroups = daemon.callsTo('listGroups').length;
    const beforeContacts = daemon.callsTo('listContacts').length;
    await backend.syncContactsAndGroups();
    expect(daemon.callsTo('sendSyncRequest')).toHaveLength(1);
    expect(daemon.callsTo('listGroups').length).toBeGreaterThan(beforeGroups);
    expect(daemon.callsTo('listContacts').length).toBeGreaterThan(beforeContacts);
    await backend.disconnect();
  });

  it('applies DM timer changes to an already-active conversation', async () => {
    const { backend } = await connected();
    // Alice must already be a real DM: a timer change alone must not
    // announce (and so list) one that isn't (see the next test).
    await backend.ingest(fixtures.dmText);
    const updates = collect(backend, 'conversationUpdated');
    await backend.ingest(fixtures.expirationDm);
    expect(updates.at(-1)).toMatchObject({
      id: directConversationId(ALICE),
      expireTimerSec: 604_800,
    });
    await backend.disconnect();
  });

  it('a timer change alone never announces (or lists) a DM with no other activity', async () => {
    const { backend } = await connected();
    const updates = collect(backend, 'conversationUpdated');
    await backend.ingest(fixtures.expirationDm);
    expect(updates).toEqual([]);
    expect(
      (await backend.listConversations()).find((c) => c.id === directConversationId(ALICE)),
    ).toBeUndefined();
    await backend.disconnect();
  });
});

describe('SignalCliBackend: commands', () => {
  it('sends with styles, mentions, quote and attachments; reports partial failures', async () => {
    const { backend, daemon } = await connected();
    daemon.reply('send', {
      timestamp: T0 + 5000,
      results: [
        {
          recipientAddress: { uuid: ALICE, number: ALICE_NUMBER, username: null },
          groupId: GROUP_ID,
          type: 'SUCCESS',
        },
        {
          recipientAddress: { uuid: BOB, number: BOB_NUMBER, username: null },
          groupId: GROUP_ID,
          type: 'IDENTITY_FAILURE',
        },
      ],
    });
    const result = await backend.send({
      conversationId: GROUP,
      body: 'hi ￼',
      ranges: [
        { start: 0, length: 2, style: 'bold' },
        { start: 3, length: 1, mentionId: ALICE },
      ],
      quote: { authorId: ALICE, sentAt: T0, text: 'hello there' },
      attachments: [{ fileName: 'a.txt', contentType: 'text/plain', data: new Blob(['hi']) }],
    });
    expect(daemon.callsTo('send').at(-1)).toEqual({
      account: SELF_ACI,
      groupId: GROUP_ID,
      message: 'hi ￼',
      textStyle: ['0:2:BOLD'],
      mention: [`3:1:${ALICE}`],
      attachment: ['data:text/plain;filename=a.txt;base64,aGk='],
      quoteTimestamp: T0,
      quoteAuthor: ALICE,
      quoteMessage: 'hello there',
    });
    expect(result).toMatchObject({
      sentAt: T0 + 5000,
      recipientFailures: [{ recipientId: BOB, reason: 'untrusted-identity' }],
      attachments: [
        // Only images keep a (thumbnail) preview; never the full file.
        {
          id: expect.stringMatching(/^local:/u) as unknown,
          contentType: 'text/plain',
          fileName: 'a.txt',
          size: 2,
        },
      ],
    });
    await backend.disconnect();
  });

  it('sends a recorded voice note as one MP3 attachment flagged voiceNote, and says so locally', async () => {
    const { backend, daemon } = await connected();
    daemon.reply('send', { timestamp: T0 + 6000, results: [] });
    const result = await backend.send({
      conversationId: directConversationId(ALICE),
      body: '',
      ranges: [],
      attachments: [
        {
          fileName: 'voice-note.mp3',
          contentType: 'audio/mpeg',
          data: new Blob(['hi']),
          voiceNote: true,
        },
      ],
    });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({
      attachment: ['data:audio/mpeg;filename=voice-note.mp3;base64,aGk='],
      voiceNote: true,
    });
    expect(result.attachments).toMatchObject([{ contentType: 'audio/mpeg', voiceNote: true }]);
    // An ordinary file never carries the flag.
    await backend.send({
      conversationId: directConversationId(ALICE),
      body: '',
      ranges: [],
      attachments: [{ fileName: 'a.mp3', contentType: 'audio/mpeg', data: new Blob(['hi']) }],
    });
    expect(daemon.callsTo('send').at(-1)).not.toHaveProperty('voiceNote');
    await backend.disconnect();
  });

  describe('a big file', () => {
    const MB = 1024 * 1024;
    /** A blob that reports `size` without allocating it (reading it is a test failure). */
    const bigBlob = (size: number) => {
      const blob = new Blob(['x']);
      Object.defineProperty(blob, 'size', { value: size });
      Object.defineProperty(blob, 'arrayBuffer', {
        value: () =>
          Promise.reject(new Error('a big staged file must not be read into memory here')),
      });
      return blob;
    };
    const fakeStager = (failStage = false) => {
      const staged: string[] = [];
      const removed: string[] = [];
      const stager: AttachmentStager = {
        stage: (data, fileName) => {
          if (failStage) return Promise.reject(new Error('no RAM folder'));
          const path = `/run/user/1000/snowdrop/outgoing/${'ab'.repeat(16)}/${fileName}`;
          staged.push(`${path}:${data.size}`);
          return Promise.resolve(path);
        },
        remove: (path) => {
          removed.push(path);
          return Promise.resolve();
        },
      };
      return { stager, staged, removed };
    };
    const send = (backend: SignalCliBackend, data: Blob) =>
      backend.send({
        conversationId: directConversationId(ALICE),
        body: '',
        ranges: [],
        attachments: [{ fileName: 'movie.mp4', contentType: 'video/mp4', data }],
      });

    it('goes by path on the desktop: 30 MB, no data URI in the request, file removed after', async () => {
      const { stager, staged, removed } = fakeStager();
      const { backend, daemon } = await connected({ stager });
      daemon.reply('send', { timestamp: T0 + 9000, results: [] });
      const result = await send(backend, bigBlob(30 * MB));
      const call = daemon.callsTo('send').at(-1);
      expect(call?.attachment).toEqual([
        '/run/user/1000/snowdrop/outgoing/' + 'ab'.repeat(16) + '/movie.mp4',
      ]);
      expect(JSON.stringify(call)).not.toContain('data:');
      expect(staged).toHaveLength(1);
      expect(removed).toEqual([(call?.attachment as string[])[0]]);
      expect(result.attachments).toMatchObject([{ fileName: 'movie.mp4', size: 30 * MB }]);
      await backend.disconnect();
    });

    it('removes the staged file when the send fails too', async () => {
      const { stager, removed } = fakeStager();
      const { backend, daemon } = await connected({ stager });
      daemon.handle('send', () => ({ error: { code: -1, message: 'boom' } }));
      await expect(send(backend, bigBlob(30 * MB))).rejects.toThrow();
      expect(removed).toHaveLength(1);
      await backend.disconnect();
    });

    it('removes the staged files when preparing a later file fails', async () => {
      const { stager, removed } = fakeStager();
      const { backend } = await connected({ stager });
      await expect(
        backend.send({
          conversationId: directConversationId(ALICE),
          body: '',
          ranges: [],
          attachments: [
            { fileName: 'a.mp4', contentType: 'video/mp4', data: bigBlob(30 * MB) },
            { fileName: 'b.mp4', contentType: 'video/mp4', data: bigBlob(101 * MB) },
          ],
        }),
      ).rejects.toThrow(/100 MB/u);
      expect(removed.length).toBe(1);
      await backend.disconnect();
    });

    it('keeps a small file inline even on the desktop', async () => {
      const { stager, staged } = fakeStager();
      const { backend, daemon } = await connected({ stager });
      await backend.send({
        conversationId: directConversationId(ALICE),
        body: '',
        ranges: [],
        attachments: [{ fileName: 'a.txt', contentType: 'text/plain', data: new Blob(['hi']) }],
      });
      expect(daemon.callsTo('send').at(-1)?.attachment).toEqual([
        'data:text/plain;filename=a.txt;base64,aGk=',
      ]);
      expect(staged).toHaveLength(0);
      await backend.disconnect();
    });

    it('is refused in the browser with a plain message, before anything is sent', async () => {
      const { backend, daemon } = await connected();
      const before = daemon.callsTo('send').length;
      await expect(send(backend, bigBlob(30 * MB))).rejects.toThrow(
        /"movie\.mp4" is too large to send from the browser/u,
      );
      expect(daemon.callsTo('send')).toHaveLength(before);
      await backend.disconnect();
    });

    it('is refused in the browser, with that message, when the desktop has no folder to stage in', async () => {
      const { stager } = fakeStager(true);
      const { backend } = await connected({ stager });
      await expect(send(backend, bigBlob(30 * MB))).rejects.toThrow(/too large to send/u);
      await backend.disconnect();
    });

    it('goes inline in the browser on a daemon that takes a long line (patch 0030)', async () => {
      const { daemon } = daemonWithAccount();
      daemon.reply('version', { version: '0.14.8-snowdrop-history.30' });
      const { backend } = await connected({ daemon });
      expect(backend.capabilities.features.has('largeRequests')).toBe(true);
      // 20 MB is over the old limit, under the new one; it is read and sent as a data URI.
      const data = new Blob([new Uint8Array(20 * MB)]);
      await send(backend, data);
      const attachment = (daemon.callsTo('send').at(-1)?.attachment as string[])[0];
      expect(attachment?.startsWith('data:video/mp4;filename=movie.mp4;base64,')).toBe(true);
      await backend.disconnect();
    });
  });

  it('prepares the files of one send two at a time, not all at once', async () => {
    let running = 0;
    let most = 0;
    const thumbnailer: Thumbnailer = async () => {
      running++;
      most = Math.max(most, running);
      await new Promise((resolve) => setTimeout(resolve, 5));
      running--;
      return { url: 'data:image/webp;base64,AAAA', width: 2, height: 2 };
    };
    const { backend, daemon } = await connected({ thumbnailer });
    daemon.reply('send', { timestamp: T0 + 7000, results: [] });
    const files = Array.from({ length: 6 }, (_, i) => ({
      fileName: `${i}.png`,
      contentType: 'image/png',
      data: new Blob(['x']),
    }));
    const result = await backend.send({
      conversationId: directConversationId(ALICE),
      body: '',
      ranges: [],
      attachments: files,
    });
    expect(most).toBe(2);
    // Every file still goes out, in order.
    expect(result.attachments).toHaveLength(6);
    expect(result.attachments?.map((a) => a.fileName)).toEqual(files.map((f) => f.fileName));
    expect((daemon.callsTo('send').at(-1)?.attachment as string[]).length).toBe(6);
    await backend.disconnect();
  });

  it('forwards customEmoji on send/edit only when the daemon supports it', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.11' });
    const { backend } = await connected({ daemon });
    const emoji = [{ name: 'party', dataUrl: 'data:image/png;base64,aGk=' }];

    await backend.send({
      conversationId: directConversationId(ALICE),
      body: 'hi :party:',
      ranges: [],
      customEmoji: emoji,
    });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({
      customEmoji: [{ name: 'party', attachment: 'data:image/png;base64,aGk=' }],
    });

    await backend.edit({
      conversationId: directConversationId(ALICE),
      targetSentAt: T0,
      body: 'hi :party: edited',
      ranges: [],
      customEmoji: emoji,
    });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({
      customEmoji: [{ name: 'party', attachment: 'data:image/png;base64,aGk=' }],
    });
    await backend.disconnect();
  });

  it('never forwards customEmoji to a daemon that has not advertised support for it', async () => {
    const { backend, daemon } = await connected();
    await backend.send({
      conversationId: directConversationId(ALICE),
      body: 'hi :party:',
      ranges: [],
      customEmoji: [{ name: 'party', dataUrl: 'data:image/png;base64,aGk=' }],
    });
    expect(daemon.callsTo('send').at(-1)).not.toHaveProperty('customEmoji');
    await backend.disconnect();
  });

  it('throws send-failed when a DM reached nobody, and remembers DM peers on success', async () => {
    const { backend, daemon } = await connected();
    daemon.handle('send', () => ({
      error: {
        code: -1,
        message: 'The user +15550002222 is not registered.',
        data: {
          response: {
            timestamp: 5,
            results: [
              {
                recipientAddress: { uuid: null, number: BOB_NUMBER, username: null },
                type: 'UNREGISTERED_FAILURE',
              },
            ],
          },
        },
      },
    }));
    await expect(
      backend.send({ conversationId: directConversationId(BOB_NUMBER), body: 'x', ranges: [] }),
    ).rejects.toMatchObject({
      kind: 'send-failed',
      recipientFailures: [{ recipientId: BOB_NUMBER, reason: 'unregistered' }],
    });

    daemon.reply('send', { timestamp: 9, results: [] });
    await backend.send({ conversationId: directConversationId(BOB), body: 'x', ranges: [] });
    expect((await backend.listConversations()).map((c) => c.id)).toContain(
      directConversationId(BOB),
    );
    await backend.disconnect();
  });

  it("never sends from a chat keyed by a recycled number to the number's new owner", async () => {
    const { backend, daemon, storage } = setup();
    // ALICE was first known as +N (the chat is keyed by it); the number has since moved to BOB.
    storage.setItem(
      peersStorageKey(SELF_ACI),
      JSON.stringify({
        peers: { [BOB_NUMBER]: 5, [BOB]: 9 },
        aliases: { [ALICE]: BOB_NUMBER, [BOB_NUMBER]: BOB_NUMBER, [BOB]: BOB },
        moved: [BOB_NUMBER],
      }),
    );
    await backend.connect();
    await flush();
    daemon.reply('send', { timestamp: 9, results: [] });
    await backend.send({ conversationId: directConversationId(BOB_NUMBER), body: 'x', ranges: [] });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({ recipient: [ALICE] });
    await backend.send({ conversationId: directConversationId(BOB), body: 'y', ranges: [] });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({ recipient: [BOB] });
    await backend.disconnect();
  });

  it('refuses to send from a moved-number chat whose holder is unknown', async () => {
    const { backend, daemon, storage } = setup();
    storage.setItem(
      peersStorageKey(SELF_ACI),
      JSON.stringify({
        peers: { ['+15550009999']: 5 },
        aliases: { ['+15550009999']: '+15550009999' },
        moved: ['+15550009999'],
      }),
    );
    await backend.connect();
    await flush();
    const before = daemon.callsTo('send').length;
    await expect(
      backend.send({ conversationId: directConversationId('+15550009999'), body: 'x', ranges: [] }),
    ).rejects.toMatchObject({ kind: 'user' });
    expect(daemon.callsTo('send')).toHaveLength(before);
    await backend.disconnect();
  });

  it('edits, reacts, deletes, pins, types, marks read and updates groups with the right params', async () => {
    const { backend, daemon } = await connected();
    const dm = directConversationId(ALICE);
    expect(
      await backend.edit({ conversationId: dm, targetSentAt: T0, body: 'fixed', ranges: [] }),
    ).toEqual({
      sentAt: T0 + 1000,
    });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({
      recipient: [ALICE],
      message: 'fixed',
      editTimestamp: T0,
    });
    // Signal clients take an edit's attachments from the original message: none are sent.
    expect(daemon.callsTo('send').at(-1)).not.toHaveProperty('attachment');

    await backend.react({
      conversationId: dm,
      targetAuthorId: ALICE,
      targetSentAt: T0,
      emoji: '👍',
      remove: true,
    });
    expect(daemon.callsTo('sendReaction')[0]).toEqual({
      account: SELF_ACI,
      recipient: [ALICE],
      emoji: '👍',
      targetAuthor: ALICE,
      targetTimestamp: T0,
      remove: true,
    });

    await backend.deleteForEveryone(GROUP, T0);
    expect(daemon.callsTo('remoteDelete')[0]).toMatchObject({
      groupId: GROUP_ID,
      targetTimestamp: T0,
    });

    await backend.adminDelete(GROUP, { authorId: ALICE, sentAt: T0 });
    expect(daemon.callsTo('sendAdminDelete')[0]).toMatchObject({
      groupId: GROUP_ID,
      targetAuthor: ALICE,
      targetTimestamp: T0,
    });
    await expect(backend.adminDelete(dm, { authorId: ALICE, sentAt: T0 })).rejects.toThrow(
      /only possible in groups/u,
    );

    await backend.pinMessage({
      conversationId: GROUP,
      targetAuthorId: ALICE,
      targetSentAt: T0,
      pin: true,
    });
    expect(daemon.callsTo('sendPinMessage')[0]).toMatchObject({
      pinDuration: -1,
      targetAuthor: ALICE,
    });
    await backend.pinMessage({
      conversationId: GROUP,
      targetAuthorId: ALICE,
      targetSentAt: T0,
      pin: false,
    });
    expect(daemon.callsTo('sendUnpinMessage')[0]).toMatchObject({ targetTimestamp: T0 });

    await backend.setTyping(GROUP, true);
    await backend.setTyping(dm, false);
    await backend.setTyping(directConversationId(SELF_ACI), true);
    expect(daemon.callsTo('sendTyping')).toEqual([
      { account: SELF_ACI, groupId: GROUP_ID, stop: false },
      { account: SELF_ACI, recipient: [ALICE], stop: true },
    ]);

    await backend.markRead(GROUP, [
      { authorId: ALICE, sentAt: 1 },
      { authorId: BOB, sentAt: 2 },
      { authorId: ALICE, sentAt: 3 },
      { authorId: SELF_ACI, sentAt: 4 },
    ]);
    expect(daemon.callsTo('sendReceipt')).toEqual([
      { account: SELF_ACI, recipient: ALICE, targetTimestamp: [1, 3], type: 'read' },
      { account: SELF_ACI, recipient: BOB, targetTimestamp: [2], type: 'read' },
    ]);

    const updates = collect(backend, 'conversationUpdated');
    await backend.updateConversation(GROUP, { title: 'New', expireTimerSec: 86_400 });
    expect(daemon.callsTo('updateGroup')[0]).toEqual({
      account: SELF_ACI,
      groupId: GROUP_ID,
      name: 'New',
      expiration: 86_400,
    });
    expect(updates.at(-1)).toMatchObject({ id: GROUP, title: 'New', expireTimerSec: 86_400 });
    await backend.updateConversation(dm, { expireTimerSec: 60 });
    expect(daemon.callsTo('updateContact')[0]).toMatchObject({ recipient: ALICE, expiration: 60 });
    await backend.disconnect();
  });

  it('links a new device via startLink/finishLink without an account param', async () => {
    const daemon = new FakeDaemon()
      .reply('startLink', { deviceLinkUri: 'sgnl://linkdevice?uuid=X&pub_key=Y' })
      .reply('finishLink', { number: SELF_NUMBER, aci: SELF_ACI });
    const { backend, onAccountSelected } = setup({ daemon });
    const { uri } = await backend.link.start();
    expect(uri).toBe('sgnl://linkdevice?uuid=X&pub_key=Y');
    expect(await backend.link.finish(uri, 'Snowdrop')).toEqual({ accountId: SELF_ACI });
    expect(daemon.callsTo('finishLink')[0]).toEqual({ deviceLinkUri: uri, deviceName: 'Snowdrop' });
    expect(daemon.callsTo('startLink')[0]).toEqual({});
    expect(onAccountSelected).toHaveBeenCalledWith(SELF_ACI);
  });

  describe('aborting a long call', () => {
    const stall = () => new Promise<never>(() => undefined);

    it('ends an aborted send as "may have been sent", and asks nothing twice', async () => {
      const { backend, daemon } = await connected();
      daemon.handle('send', stall);
      const controller = new AbortController();
      const sending = backend.send(
        { conversationId: directConversationId(BOB), body: 'x', ranges: [] },
        { signal: controller.signal },
      );
      await flush();
      expect(daemon.callsTo('send')).toHaveLength(1);
      controller.abort();
      await expect(sending).rejects.toMatchObject({ kind: 'aborted', outcome: 'maybe-sent' });
      await backend.disconnect();
    });

    it('sends nothing when the signal had already fired', async () => {
      const { backend, daemon } = await connected();
      const controller = new AbortController();
      controller.abort();
      await expect(
        backend.send(
          { conversationId: directConversationId(BOB), body: 'x', ranges: [] },
          { signal: controller.signal },
        ),
      ).rejects.toMatchObject({ kind: 'aborted', outcome: 'not-sent' });
      expect(daemon.callsTo('send')).toHaveLength(0);
      await backend.disconnect();
    });

    it('aborts finishLink, which may still have linked, and never selects the account', async () => {
      const daemon = new FakeDaemon().handle('finishLink', stall);
      const { backend, onAccountSelected } = setup({ daemon });
      const controller = new AbortController();
      const finishing = backend.link.finish('sgnl://linkdevice?uuid=X', 'Snowdrop', {
        signal: controller.signal,
      });
      await flush();
      controller.abort();
      await expect(finishing).rejects.toMatchObject({ kind: 'aborted', outcome: 'maybe-sent' });
      expect(onAccountSelected).not.toHaveBeenCalled();
    });

    it('stops one caller waiting for an attachment without cancelling the shared download', async () => {
      const { backend, daemon } = await connected();
      let release!: (reply: { result: unknown }) => void;
      daemon.handle(
        'getAttachment',
        () =>
          new Promise((resolve) => {
            release = resolve;
          }),
      );
      const attachment = { id: 'Zx9.jpg', contentType: 'image/jpeg' };
      const controller = new AbortController();
      const impatient = backend.resolveAttachmentUrl(GROUP, attachment, {
        signal: controller.signal,
      });
      const patient = backend.resolveAttachmentUrl(GROUP, attachment);
      await flush();
      controller.abort();
      await expect(impatient).rejects.toMatchObject({ kind: 'aborted' });
      release({ result: { data: 'aGVsbG8=' } });
      expect(await patient).toMatch(/^blob:/u);
      expect(daemon.callsTo('getAttachment')).toHaveLength(1);
      await backend.disconnect();
    });

    it('aborts an attachment read', async () => {
      const { backend, daemon } = await connected();
      daemon.handle('getAttachment', stall);
      const controller = new AbortController();
      const reading = backend.readAttachmentBlob(
        GROUP,
        { id: 'Zx9.jpg', contentType: 'image/jpeg' },
        { signal: controller.signal },
      );
      await flush();
      controller.abort();
      await expect(reading).rejects.toMatchObject({ kind: 'aborted' });
      await backend.disconnect();
    });
  });

  it('preserves a successful link while reporting a failed history transfer', async () => {
    const daemon = new FakeDaemon().reply('finishLink', {
      number: SELF_NUMBER,
      aci: SELF_ACI,
      historyTransfer: 'FAILED',
    });
    const { backend, onAccountSelected } = setup({ daemon });
    const result = await backend.link.finish('sgnl://linkdevice?uuid=test', 'Snowdrop');
    expect(result.accountId).toBe(SELF_ACI);
    expect(result.historyWarning).toContain('message history could not be imported');
    expect(onAccountSelected).toHaveBeenCalledWith(SELF_ACI);
  });

  it('downloads attachments lazily, once, into cached object URLs', async () => {
    const { backend, daemon } = await connected();
    const attachment = { id: 'Zx9.jpg', contentType: 'image/jpeg' };
    const [a, b] = await Promise.all([
      backend.resolveAttachmentUrl(GROUP, attachment),
      backend.resolveAttachmentUrl(GROUP, attachment),
    ]);
    expect(a).toMatch(/^blob:/u);
    expect(b).toBe(a);
    expect(await backend.resolveAttachmentUrl(GROUP, attachment)).toBe(a);
    expect(daemon.callsTo('getAttachment')).toEqual([{ account: SELF_ACI, id: 'Zx9.jpg' }]);
    expect(await backend.resolveAttachmentUrl(GROUP, { ...attachment, url: 'data:x' })).toBe(
      'data:x',
    );
    await backend.disconnect();
  });
});

describe('SignalCliBackend sticker retry', () => {
  const sticker = {
    packId: 'ab12',
    stickerId: 1,
    backupAttachment: { id: 'history:snapshot:5:sticker:0', contentType: 'image/webp' },
  };
  const fail = () => ({ error: { code: -1, message: 'File not found' } });

  async function stickerBackend(version: string, getSticker: () => RpcReply) {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version });
    daemon.handle('getSticker', getSticker);
    daemon.reply('registerHistoryStickerPack', {});
    const s = await connected({ daemon });
    return { ...s, daemon };
  }

  it('retries once for a live sticker, enough for a daemon that downloads the pack on the first call', async () => {
    let calls = 0;
    const { backend, daemon } = await stickerBackend('0.14.8-snowdrop-history.15', () =>
      ++calls < 2 ? fail() : { result: { data: 'aGVsbG8=' } },
    );
    expect(await backend.resolveStickerUrl({ packId: 'ab12', stickerId: 1 })).toMatch(/^blob:/u);
    expect(daemon.callsTo('getSticker')).toHaveLength(2);
    expect(daemon.callsTo('registerHistoryStickerPack')).toEqual([]);
    await backend.disconnect();
  });

  it('registers a history sticker pack, then gives a pre-0016 daemon its second call', async () => {
    let calls = 0;
    // history.15: unknown pack fails, then the pack download call still fails, then it works.
    const { backend, daemon } = await stickerBackend('0.14.8-snowdrop-history.15', () =>
      ++calls < 3 ? fail() : { result: { data: 'aGVsbG8=' } },
    );
    expect(await backend.resolveStickerUrl(sticker)).toMatch(/^blob:/u);
    expect(daemon.callsTo('getSticker')).toHaveLength(3);
    expect(daemon.callsTo('registerHistoryStickerPack')).toEqual([
      { account: SELF_ACI, id: 'history:snapshot:5:sticker:0' },
    ]);
    await backend.disconnect();
  });

  it('stays bounded and reports the first failure when the sticker never resolves', async () => {
    const { backend, daemon } = await stickerBackend('0.14.8-snowdrop-history.16', fail);
    await expect(backend.resolveStickerUrl(sticker)).rejects.toMatchObject({ code: -1 });
    expect(daemon.callsTo('getSticker')).toHaveLength(3);
    await backend.disconnect();
  });

  it('logs only the stage and kind/code when registration fails, never the id', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const { backend, daemon } = await stickerBackend('0.14.8-snowdrop-history.15', fail);
    daemon.handle('registerHistoryStickerPack', () => ({
      error: { code: -32000, message: 'history:snapshot:5:sticker:0 has no pack key' },
    }));
    await expect(backend.resolveStickerUrl(sticker)).rejects.toBeInstanceOf(SignalCliError);
    // Registration failed: no pointless retries.
    expect(daemon.callsTo('getSticker')).toHaveLength(1);
    const lines = warn.mock.calls.map((c) => String(c[0]));
    expect(lines.some((l) => l.includes('sticker pack registration failed'))).toBe(true);
    for (const line of lines) {
      expect(line).not.toContain('snapshot');
      expect(line).not.toContain('ab12');
    }
    warn.mockRestore();
    await backend.disconnect();
  });

  it('logs why the fetch failed and what registration did, never the ids', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const { backend } = await stickerBackend('0.14.8-snowdrop-history.16', () => ({
      error: { code: -1, message: 'Could not find sticker with ID: 1 in pack ab12' },
    }));
    await expect(backend.resolveStickerUrl({ packId: 'ab12', stickerId: 1 })).rejects.toThrow();
    const lines = warn.mock.calls.map((c) => c.map((part) => JSON.stringify(part)).join(' '));
    const line = lines.find((l) => l.includes('sticker fetch failed'));
    expect(line).toContain('no-backup');
    expect(line).toContain('not-found');
    for (const l of lines) expect(l).not.toContain('ab12');
    warn.mockRestore();
    await backend.disconnect();
  });
});

describe('SignalCliBackend sticker packs', () => {
  const KEY = 'c0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ff';
  const SHARE_URL = `https://signal.art/addstickers/#pack_id=ab12&pack_key=${KEY}`;
  const stickers = [
    { id: 0, emoji: '😀', contentType: 'image/webp' },
    { id: 1, emoji: null, contentType: 'image/webp' },
  ];
  const fetched = (packId: string, title: string, installed = true) => ({
    packId,
    url: SHARE_URL,
    installed,
    title,
    author: 'Someone',
    cover: stickers[1],
    stickers,
  });
  const bare = (packId: string, installed = true) => ({
    packId,
    url: SHARE_URL,
    installed,
    title: '',
    author: '',
    cover: null,
    stickers: [],
  });

  it('lists installed packs, drops the key, and leaves out uninstalled ones', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('listStickerPacks', [
      fetched('bb02', 'Zebras'),
      fetched('aa01', 'Apples'),
      fetched('cc03', 'History only', false),
    ]);
    const { backend } = await connected({ daemon });
    const packs = await backend.listStickerPacks();
    expect(packs.map((p) => p.title)).toEqual(['Apples', 'Zebras']);
    expect(packs[0]).toEqual({
      packId: 'aa01',
      title: 'Apples',
      author: 'Someone',
      cover: { stickerId: 1, emoji: '' },
      stickers: [
        { stickerId: 0, emoji: '😀' },
        { stickerId: 1, emoji: '' },
      ],
    });
    expect(JSON.stringify(packs)).not.toContain(KEY);
    expect(JSON.stringify(packs)).not.toContain('signal.art');
    expect(daemon.callsTo('getSticker')).toEqual([]);
    await backend.disconnect();
  });

  it('downloads an installed pack that was never fetched, then lists it again', async () => {
    const { daemon } = daemonWithAccount();
    let downloaded = false;
    daemon.handle('listStickerPacks', () => ({
      result: downloaded ? [fetched('aa01', 'Apples')] : [bare('aa01')],
    }));
    daemon.handle('getSticker', () => {
      downloaded = true;
      return { result: { data: 'aGVsbG8=' } };
    });
    const { backend } = await connected({ daemon });
    const packs = await backend.listStickerPacks();
    expect(packs.map((p) => p.title)).toEqual(['Apples']);
    expect(daemon.callsTo('getSticker')).toEqual([
      { account: SELF_ACI, packId: 'aa01', stickerId: 0 },
    ]);
    expect(daemon.callsTo('listStickerPacks')).toHaveLength(2);
    await backend.disconnect();
  });

  it('still downloads when the daemon throws after storing the pack (pre-0016)', async () => {
    const { daemon } = daemonWithAccount();
    let downloaded = false;
    daemon.handle('listStickerPacks', () => ({
      result: downloaded ? [fetched('aa01', 'Apples')] : [bare('aa01')],
    }));
    daemon.handle('getSticker', () => {
      downloaded = true;
      return { error: { code: -1, message: 'File not found' } };
    });
    const { backend } = await connected({ daemon });
    expect((await backend.listStickerPacks()).map((p) => p.title)).toEqual(['Apples']);
    await backend.disconnect();
  });

  it('omits a pack it cannot read instead of failing, and never installs anything', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('listStickerPacks', [bare('aa01'), fetched('bb02', 'Zebras')]);
    daemon.handle('getSticker', () => ({ error: { code: -1, message: 'nope' } }));
    const { backend } = await connected({ daemon });
    expect((await backend.listStickerPacks()).map((p) => p.title)).toEqual(['Zebras']);
    expect(daemon.callsTo('addStickerPack')).toEqual([]);
    // A pack that can't be downloaded is tried once per session, not on every open.
    expect((await backend.listStickerPacks()).map((p) => p.title)).toEqual(['Zebras']);
    expect(daemon.callsTo('getSticker')).toHaveLength(1);
    await backend.disconnect();
  });

  it('sends a sticker as packId:stickerId with no text, honouring a quote', async () => {
    const { daemon } = daemonWithAccount();
    const { backend } = await connected({ daemon });
    await backend.send({
      conversationId: GROUP,
      body: '',
      ranges: [],
      sticker: { packId: 'aa01', stickerId: 3, emoji: '😀', url: 'data:ignored' },
      quote: { authorId: ALICE, sentAt: T0, text: 'hi' },
    });
    const [call] = daemon.callsTo('send');
    expect(call).toMatchObject({
      sticker: 'aa01:3',
      message: '',
      quoteTimestamp: T0,
      quoteAuthor: ALICE,
    });
    expect(JSON.stringify(call)).not.toContain('data:ignored');
    expect(call).not.toHaveProperty('attachment');
    await backend.disconnect();
  });

  it('refuses a malformed sticker without calling the daemon', async () => {
    const { daemon } = daemonWithAccount();
    const { backend } = await connected({ daemon });
    await expect(
      backend.send({
        conversationId: GROUP,
        body: '',
        ranges: [],
        sticker: { packId: 'not hex; --message x', stickerId: 1 },
      }),
    ).rejects.toBeInstanceOf(SignalCliError);
    expect(daemon.callsTo('send')).toEqual([]);
    await backend.disconnect();
  });
});

describe('SignalCliBackend sync-only read receipts', () => {
  async function backendAt(version: string) {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version });
    const s = await connected({ daemon });
    return { ...s, daemon };
  }

  it('tells a subscriber once when connecting adds features and once when disconnecting drops them', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.19' });
    const { backend } = setup({ daemon });
    await flush();
    const seen: string[][] = [];
    backend.capabilities.subscribe(() => seen.push([...backend.capabilities.features].sort()));
    await backend.connect();
    await flush();
    expect(seen).toHaveLength(1);
    expect(seen[0]).toEqual(
      expect.arrayContaining(['readSync', 'phonePrivacy', ...SignalCliBackend.FEATURES]),
    );
    await backend.disconnect();
    expect(seen).toHaveLength(2);
    // The version-dependent ones go; the static ones stay.
    expect(seen[1]).toEqual([...SignalCliBackend.FEATURES].sort());
  });

  it('asks signal-cli for syncOnly on a build with patch 0019', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.19');
    expect(backend.capabilities.features.has('readSync')).toBe(true);
    await backend.markRead(GROUP, [{ authorId: ALICE, sentAt: 1 }], { syncOnly: true });
    expect(daemon.callsTo('sendReceipt')).toEqual([
      { account: SELF_ACI, recipient: ALICE, targetTimestamp: [1], type: 'read', syncOnly: true },
    ]);
    await backend.disconnect();
    expect(backend.capabilities.features.has('readSync')).toBe(false);
  });

  it('returns the receipt and sync outcome types from the reply', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.20');
    daemon.reply('sendReceipt', {
      timestamp: 1,
      results: [{ type: 'SUCCESS', recipientAddress: { uuid: ALICE } }],
      sync: 'success',
    });
    expect(await backend.markRead(GROUP, [{ authorId: ALICE, sentAt: 1 }])).toEqual({
      receipt: 'success',
      sync: 'success',
    });
    daemon.reply('sendReceipt', { timestamp: 0, results: [], sync: 'network' });
    expect(
      await backend.markRead(GROUP, [{ authorId: ALICE, sentAt: 1 }], { syncOnly: true }),
    ).toEqual({ receipt: 'none', sync: 'network' });
    await backend.disconnect();
  });

  it('tolerates a build without the sync field, and sends nothing for own messages', async () => {
    const { backend } = await backendAt('0.14.8-snowdrop-history.19');
    expect(await backend.markRead(GROUP, [{ authorId: ALICE, sentAt: 1 }])).toEqual({
      receipt: 'none',
      sync: 'unreported',
    });
    expect(await backend.markRead(GROUP, [{ authorId: SELF_ACI, sentAt: 1 }])).toEqual({
      receipt: 'none',
      sync: 'none',
    });
    await backend.disconnect();
  });

  it('syncs a read of the user’s own message (its reactions were seen), never as a receipt', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.20');
    await backend.markRead(
      GROUP,
      [
        { authorId: SELF_ACI, sentAt: 7 },
        { authorId: ALICE, sentAt: 8 },
        { authorId: SELF_ACI, sentAt: 9 },
      ],
      { syncOnly: true },
    );
    expect(daemon.callsTo('sendReceipt')).toEqual([
      {
        account: SELF_ACI,
        recipient: SELF_ACI,
        targetTimestamp: [7, 9],
        type: 'read',
        syncOnly: true,
      },
      { account: SELF_ACI, recipient: ALICE, targetTimestamp: [8], type: 'read', syncOnly: true },
    ]);
    // Without syncOnly it would be a receipt to oneself: nothing goes out.
    daemon.calls.length = 0;
    await backend.markRead(GROUP, [{ authorId: SELF_ACI, sentAt: 7 }]);
    expect(daemon.callsTo('sendReceipt')).toEqual([]);
    await backend.disconnect();
  });

  it('keeps the other authors’ receipts when one author’s fails, and throws only when all do', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.20');
    daemon.handle('sendReceipt', (params) =>
      params.recipient === BOB
        ? { error: { code: -1, message: 'boom' } }
        : { result: { timestamp: 1, results: [{ type: 'SUCCESS' }], sync: 'success' } },
    );
    const mixed = await backend.markRead(GROUP, [
      { authorId: ALICE, sentAt: 1 },
      { authorId: BOB, sentAt: 2 },
    ]);
    expect(mixed).toMatchObject({
      receipt: 'unknown',
      sync: 'unknown',
      failure: { failed: 1, of: 2 },
    });
    daemon.handle('sendReceipt', () => ({ error: { code: -1, message: 'boom' } }));
    await expect(backend.markRead(GROUP, [{ authorId: ALICE, sentAt: 1 }])).rejects.toThrow();
    await backend.disconnect();
  });

  it('never sends a sync-only read to an older build (it would be a real receipt)', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.18');
    expect(backend.capabilities.features.has('readSync')).toBe(false);
    await backend.markRead(GROUP, [{ authorId: ALICE, sentAt: 1 }], { syncOnly: true });
    expect(daemon.callsTo('sendReceipt')).toEqual([]);
    await backend.markRead(GROUP, [{ authorId: ALICE, sentAt: 1 }]);
    expect(daemon.callsTo('sendReceipt')[0]).not.toHaveProperty('syncOnly');
    await backend.disconnect();
  });
});

describe('SignalCliBackend phone privacy settings', () => {
  async function backendAt(version: string) {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version });
    daemon.reply('getConfiguration', {
      readReceipts: false,
      typingIndicators: null,
      linkPreviews: true,
    });
    daemon.reply('updateConfiguration', {});
    const s = await connected({ daemon });
    return { ...s, daemon };
  }

  it('is only offered on a build with patch 0018, and never after disconnecting', async () => {
    expect(
      (await backendAt('0.14.8-snowdrop-history.17')).backend.capabilities.features.has(
        'phonePrivacy',
      ),
    ).toBe(false);
    expect((await backendAt('0.14.8')).backend.capabilities.features.has('phonePrivacy')).toBe(
      false,
    );
    const { backend } = await backendAt('0.14.8-snowdrop-history.18');
    expect(backend.capabilities.features.has('phonePrivacy')).toBe(true);
    await backend.disconnect();
    expect(backend.capabilities.features.has('phonePrivacy')).toBe(false);
  });

  it('reads the stored values, keeping unknown ones as null', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.18');
    await expect(backend.readPhonePrivacy()).resolves.toEqual({
      readReceipts: false,
      typingIndicators: null,
      linkPreviews: true,
      unidentifiedDeliveryIndicators: null,
    });
    expect(daemon.callsTo('getConfiguration')).toEqual([{ account: SELF_ACI }]);
    await backend.disconnect();
  });

  it('refuses to read or write on a build without the patch, without calling the daemon', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    await expect(backend.readPhonePrivacy()).rejects.toBeInstanceOf(SignalCliError);
    await expect(backend.updatePhonePrivacy({ readReceipts: true })).rejects.toBeInstanceOf(
      SignalCliError,
    );
    expect(daemon.callsTo('getConfiguration')).toEqual([]);
    expect(daemon.callsTo('updateConfiguration')).toEqual([]);
    await backend.disconnect();
  });

  it('sends only the keys that changed', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.18');
    await backend.updatePhonePrivacy({ typingIndicators: false });
    await backend.updatePhonePrivacy({});
    expect(daemon.callsTo('updateConfiguration')).toEqual([
      { account: SELF_ACI, typingIndicators: false },
    ]);
    await backend.disconnect();
  });

  it('maps a receiveConfigurationChanged SSE event to phonePrivacyChanged', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.18');
    const changed = collect(backend, 'phonePrivacyChanged');
    daemon.lastStream!.push(
      `id:run-3\nevent:receiveConfigurationChanged\ndata:${JSON.stringify({ account: SELF_ACI })}\n\n`,
    );
    await flush();
    await backend.idle();
    expect(changed).toEqual([undefined]);
    await backend.disconnect();
  });
});

describe('SignalCliBackend updateProfile', () => {
  const profileOf = (givenName: string, familyName: string | null) => ({
    lastUpdateTimestamp: T0,
    givenName,
    familyName,
    about: 'Hello',
    aboutEmoji: '🙂',
    hasAvatar: false,
    mobileCoinAddress: null,
  });

  async function connectedWithProfile() {
    const { daemon, contacts } = daemonWithAccount();
    daemon.reply('updateProfile', {});
    const s = await connected({ daemon });
    // What signal-cli lists once the update has landed.
    contacts[0] = contact(SELF_ACI, SELF_NUMBER, 'Ada Lovelace', {
      name: null,
      profile: profileOf('Ada', 'Lovelace'),
    });
    return { ...s, daemon };
  }

  it('sends every text field and re-lists contacts so self shows the saved profile', async () => {
    const { backend, daemon } = await connectedWithProfile();
    const lists = daemon.callsTo('listContacts').length;
    const self = await backend.updateProfile({
      givenName: ' Ada ',
      familyName: 'Lovelace',
      about: 'Hello',
      aboutEmoji: '🙂',
    });
    expect(daemon.callsTo('updateProfile')).toEqual([
      {
        account: SELF_ACI,
        givenName: 'Ada',
        familyName: 'Lovelace',
        about: 'Hello',
        aboutEmoji: '🙂',
      },
    ]);
    expect(daemon.callsTo('listContacts').length).toBe(lists + 1);
    expect(self).toMatchObject({
      isSelf: true,
      profileGivenName: 'Ada',
      profileFamilyName: 'Lovelace',
      profileName: 'Ada Lovelace',
      about: 'Hello',
      aboutEmoji: '🙂',
    });
    await backend.disconnect();
  });

  it('sends a new photo as an inline data URI, and removeAvatar to remove it', async () => {
    const { backend, daemon } = await connectedWithProfile();
    const text = { givenName: 'Ada', familyName: '', about: '', aboutEmoji: '' };
    await backend.updateProfile({ ...text, avatar: { contentType: 'image/jpeg', base64: 'AAAA' } });
    await backend.updateProfile({ ...text, avatar: null });
    await backend.updateProfile(text);
    const [add, remove, keep] = daemon.callsTo('updateProfile');
    expect(add).toMatchObject({ avatar: 'data:image/jpeg;filename=avatar;base64,AAAA' });
    expect(add).not.toHaveProperty('removeAvatar');
    expect(remove).toMatchObject({ removeAvatar: true });
    expect(remove).not.toHaveProperty('avatar');
    expect(keep).not.toHaveProperty('avatar');
    expect(keep).not.toHaveProperty('removeAvatar');
    await backend.disconnect();
  });

  it('refuses an empty first name or over-long text without calling the daemon', async () => {
    const { backend, daemon } = await connectedWithProfile();
    const ok = { givenName: 'Ada', familyName: '', about: '', aboutEmoji: '' };
    for (const bad of [
      { ...ok, givenName: '   ' },
      { ...ok, givenName: 'x'.repeat(27) },
      { ...ok, familyName: 'é'.repeat(65) },
      { ...ok, about: 'x'.repeat(141) },
      { ...ok, about: '🙂'.repeat(129) },
      { ...ok, aboutEmoji: '🙂🙂' },
    ]) {
      await expect(backend.updateProfile(bad)).rejects.toBeInstanceOf(SignalCliError);
    }
    expect(daemon.callsTo('updateProfile')).toEqual([]);
    await backend.disconnect();
  });
});

describe('SignalCliBackend installing a sticker pack from a sticker', () => {
  const KEY = 'c0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ffeec0ff';
  const stickers = [
    { id: 0, emoji: '😀', contentType: 'image/webp' },
    { id: 1, emoji: null, contentType: 'image/webp' },
  ];
  const pack = (packId: string, installed: boolean, withStickers = true) => ({
    packId,
    url: `https://signal.art/addstickers/#pack_id=${packId}&pack_key=${KEY}`,
    installed,
    title: withStickers ? 'Winter' : '',
    author: withStickers ? 'Someone' : '',
    cover: withStickers ? stickers[1] : null,
    stickers: withStickers ? stickers : [],
  });
  const live = { packId: 'ab12', stickerId: 1 };
  const history = {
    packId: 'ab12',
    stickerId: 1,
    backupAttachment: { id: 'history:snapshot:5:sticker:0', contentType: 'image/webp' },
  };

  async function backendAt(version: string) {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version });
    daemon.reply('getSticker', { data: 'aGVsbG8=' });
    daemon.reply('registerHistoryStickerPack', {});
    daemon.reply('installKnownStickerPack', { installed: true });
    const s = await connected({ daemon });
    return { ...s, daemon };
  }

  it('only offers installing on a build with patch 0017', async () => {
    expect(
      (await backendAt('0.14.8-snowdrop-history.16')).backend.capabilities.features.has(
        'stickerPackInstall',
      ),
    ).toBe(false);
    expect(
      (await backendAt('0.14.8')).backend.capabilities.features.has('stickerPackInstall'),
    ).toBe(false);
    const { backend } = await backendAt('0.14.8-snowdrop-history.17');
    expect(backend.capabilities.features.has('stickerPackInstall')).toBe(true);
    await backend.disconnect();
    expect(backend.capabilities.features.has('stickerPackInstall')).toBe(false);
  });

  it('shows an uninstalled pack with its stickers and its install state, never the key', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    daemon.reply('listStickerPacks', [pack('ab12', false), pack('cd34', true)]);
    const details = await backend.getStickerPack(live);
    expect(details).toEqual({
      packId: 'ab12',
      title: 'Winter',
      author: 'Someone',
      installed: false,
      cover: { stickerId: 1, emoji: '' },
      stickers: [
        { stickerId: 0, emoji: '😀' },
        { stickerId: 1, emoji: '' },
      ],
    });
    expect(JSON.stringify(details)).not.toContain(KEY);
    expect(JSON.stringify(details)).not.toContain('signal.art');
    expect(daemon.callsTo('installKnownStickerPack')).toEqual([]);
    expect(daemon.callsTo('addStickerPack')).toEqual([]);
    expect((await backend.getStickerPack({ packId: 'cd34', stickerId: 0 })).installed).toBe(true);
    await backend.disconnect();
  });

  it('fetches a pack the account knows but has not downloaded, then lists it', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    let downloaded = false;
    daemon.handle('getSticker', () => {
      downloaded = true;
      return { result: { data: 'aGVsbG8=' } };
    });
    daemon.handle('listStickerPacks', () => ({
      result: [downloaded ? pack('ab12', false) : pack('ab12', false, false)],
    }));
    expect((await backend.getStickerPack(live)).title).toBe('Winter');
    await backend.disconnect();
  });

  it('registers a history sticker’s pack before showing it', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    let registered = false;
    daemon.handle('registerHistoryStickerPack', () => {
      registered = true;
      return { result: {} };
    });
    daemon.handle('getSticker', () =>
      registered
        ? { result: { data: 'aGVsbG8=' } }
        : { error: { code: -1, message: 'Could not find sticker' } },
    );
    daemon.handle('listStickerPacks', () => ({
      result: registered ? [pack('ab12', false)] : [],
    }));
    expect((await backend.getStickerPack(history)).installed).toBe(false);
    expect(daemon.callsTo('registerHistoryStickerPack')).toEqual([
      { account: SELF_ACI, id: 'history:snapshot:5:sticker:0' },
    ]);
    await backend.disconnect();
  });

  it('rejects when the pack cannot be found or fetched', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    daemon.reply('listStickerPacks', []);
    await expect(backend.getStickerPack(live)).rejects.toBeInstanceOf(SignalCliError);
    daemon.reply('listStickerPacks', [pack('ab12', false, false)]);
    daemon.handle('getSticker', () => ({ error: { code: -1, message: 'nope' } }));
    await expect(backend.getStickerPack(live)).rejects.toBeInstanceOf(SignalCliError);
    await expect(
      backend.getStickerPack({ packId: 'not hex; --x', stickerId: 0 }),
    ).rejects.toBeInstanceOf(SignalCliError);
    await backend.disconnect();
  });

  it('installs by pack id alone: the daemon looks the key up itself', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    await backend.installStickerPack(live);
    expect(daemon.callsTo('installKnownStickerPack')).toEqual([
      { account: SELF_ACI, packId: 'ab12' },
    ]);
    expect(daemon.callsTo('registerHistoryStickerPack')).toEqual([]);
    expect(daemon.callsTo('addStickerPack')).toEqual([]);
    expect(JSON.stringify(daemon.callsTo('installKnownStickerPack'))).not.toContain(KEY);
    await backend.disconnect();
  });

  it('registers a history sticker’s pack first, then installs it', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    const order: string[] = [];
    daemon.handle('registerHistoryStickerPack', () => {
      order.push('register');
      return { result: {} };
    });
    daemon.handle('installKnownStickerPack', () => {
      order.push('install');
      return { result: { installed: true } };
    });
    await backend.installStickerPack(history);
    expect(order).toEqual(['register', 'install']);
    await backend.disconnect();
  });

  it('does not install when the history registration fails', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    daemon.handle('registerHistoryStickerPack', () => ({ error: { code: -1, message: 'gone' } }));
    await expect(backend.installStickerPack(history)).rejects.toThrow();
    expect(daemon.callsTo('installKnownStickerPack')).toEqual([]);
    await backend.disconnect();
  });

  it('refuses without calling the daemon on an older build or a malformed id', async () => {
    const old = await backendAt('0.14.8-snowdrop-history.16');
    await expect(old.backend.installStickerPack(live)).rejects.toBeInstanceOf(SignalCliError);
    expect(old.daemon.callsTo('installKnownStickerPack')).toEqual([]);
    await old.backend.disconnect();
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    await expect(
      backend.installStickerPack({ packId: 'x y', stickerId: 0 }),
    ).rejects.toBeInstanceOf(SignalCliError);
    expect(daemon.callsTo('installKnownStickerPack')).toEqual([]);
    await backend.disconnect();
  });

  it('surfaces an install failure to the caller', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    daemon.handle('installKnownStickerPack', () => ({
      error: { code: -3, message: 'Could not install the sticker pack' },
    }));
    await expect(backend.installStickerPack(live)).rejects.toMatchObject({ code: -3 });
    await backend.disconnect();
  });

  it('reads an attachment’s bytes without caching a URL, and refuses a too-big one', async () => {
    const { backend, daemon } = await backendAt('0.14.8-snowdrop-history.17');
    daemon.reply('getAttachment', { data: 'aGVsbG8=' });
    const attachment = { id: 'em1.png', contentType: 'image/png', size: 5 };
    const blob = await backend.readAttachmentBlob(GROUP, attachment, { maxBytes: 100 });
    expect(blob.size).toBe(5);
    expect(blob.type).toBe('image/png');
    await expect(
      backend.readAttachmentBlob(GROUP, { ...attachment, size: 500 }, { maxBytes: 100 }),
    ).rejects.toMatchObject({ kind: 'too-large' });
    // An unadvertised size is checked after the read.
    await expect(
      backend.readAttachmentBlob(
        GROUP,
        { id: 'em2.png', contentType: 'image/png' },
        { maxBytes: 2 },
      ),
    ).rejects.toMatchObject({ kind: 'too-large' });
    expect(daemon.callsTo('getAttachment')).toHaveLength(2);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: delete for me sync (patches/signal-cli 0027)', () => {
  const connectedWith = async (version: string | null) => {
    const { daemon } = daemonWithAccount();
    daemon.reply('sendDeleteForMeSync', {});
    if (version) daemon.reply('version', { version });
    const { backend } = await connected({ daemon });
    return { daemon, backend };
  };

  it('is a feature from build 27 only', async () => {
    const old = await connectedWith('0.14.8-snowdrop-history.26');
    expect(old.backend.capabilities.features.has('deleteSync')).toBe(false);
    await old.backend.disconnect();
    const current = await connectedWith('0.14.8-snowdrop-history.27');
    expect(current.backend.capabilities.features.has('deleteSync')).toBe(true);
    await current.backend.disconnect();
  });

  it('sends the chat and each message as author and sent time', async () => {
    const { daemon, backend } = await connectedWith('0.14.8-snowdrop-history.27');
    await backend.syncDeleteForMe(directConversationId(ALICE), [
      { authorId: ALICE, sentAt: T0 },
      { authorId: SELF_ACI, sentAt: T0 + 1 },
    ]);
    expect(daemon.callsTo('sendDeleteForMeSync')).toEqual([
      {
        recipient: ALICE,
        messages: [
          { author: ALICE, targetTimestamp: T0 },
          { author: SELF_ACI, targetTimestamp: T0 + 1 },
        ],
        account: SELF_ACI,
      },
    ]);
    await backend.disconnect();
  });

  it('addresses a group by its group id', async () => {
    const { daemon, backend } = await connectedWith('0.14.8-snowdrop-history.27');
    await backend.syncDeleteForMe(GROUP, [{ authorId: BOB, sentAt: T0 }]);
    const [call] = daemon.callsTo('sendDeleteForMeSync');
    expect(call).toMatchObject({ groupId: GROUP_ID });
    expect(call).not.toHaveProperty('recipient');
    await backend.disconnect();
  });

  it('does nothing against a daemon without it, or with no messages', async () => {
    const old = await connectedWith(null);
    await old.backend.syncDeleteForMe(directConversationId(ALICE), [
      { authorId: ALICE, sentAt: T0 },
    ]);
    expect(old.daemon.callsTo('sendDeleteForMeSync')).toEqual([]);
    await old.backend.disconnect();
    const current = await connectedWith('0.14.8-snowdrop-history.27');
    await current.backend.syncDeleteForMe(directConversationId(ALICE), []);
    expect(current.daemon.callsTo('sendDeleteForMeSync')).toEqual([]);
    await current.backend.disconnect();
  });

  it('reports a deleteForMe from the user’s own device as a backend event', async () => {
    const { backend, daemon } = await connected();
    const events = collect(backend, 'deleteForMe');
    daemon.lastStream!.push(
      `id:run-20\nevent:receive\ndata:${JSON.stringify(
        receive('self', {
          syncMessage: {
            deleteForMe: {
              messageDeletes: [
                {
                  conversation: { threadServiceId: ALICE },
                  messages: [{ authorServiceId: ALICE, sentTimestamp: T0 }],
                },
              ],
              conversationDeletes: [],
              localOnlyConversationDeletes: [],
            },
          },
        }),
      )}\n\n`,
    );
    await flush();
    await backend.idle();
    expect(events).toEqual([
      {
        messages: [{ conversationId: directConversationId(ALICE), authorId: ALICE, sentAt: T0 }],
        conversations: [],
        serverAt: T0 + 150,
      },
    ]);
    await backend.disconnect();
  });
});

describe('SignalCliBackend + SyncService', () => {
  it('delivers streamed envelopes into the stores end to end', async () => {
    const { backend, daemon, scheduler, storage } = setup();
    const stores = createStores();
    const repository = new MemoryMessageRepository();
    const sync = new SyncService({ backend, repository, stores, clock: scheduler, scheduler });
    await sync.start();
    await flush();
    expect(stores.session.getState().self?.id).toBe(SELF_ACI);
    expect(stores.conversations.getState().byId[GROUP]?.title).toBe('Climbing Club');

    const stream = daemon.lastStream!;
    const send = (payload: unknown, id: string) => {
      stream.push(`id:${id}\nevent:receive\ndata:${JSON.stringify(payload)}\n\n`);
    };
    send(fixtures.dmText, 'r-1');
    send(fixtures.editIncoming, 'r-2');
    send(fixtures.groupMention, 'r-3');
    await flush();
    await backend.idle();
    await sync.idle();

    const dm = directConversationId(ALICE);
    expect(stores.conversations.getState().byId[dm]?.title).toBe('Alice Liddell');
    const stored = await repository.get(messageId(ALICE, T0));
    expect(stored).toMatchObject({ body: 'hello there (edited)', editedAt: T0 + 20 });
    expect(stores.conversations.getState().unread[GROUP]).toMatchObject({ count: 1, mentions: 1 });
    // The sync engine acknowledged the last event after storing it.
    expect(storage.getItem(`snowdrop.signal-cli.cursor.http.${SELF_ACI}`)).toBe('r-3');
    await sync.stop();
    expect(stores.session.getState().link).toBe('offline');
  });

  it('a message the user sent from the phone to a non-contact (sync transcript) accepts that chat', async () => {
    const { backend, contacts, scheduler } = setup();
    // Bob is neither saved nor sharing a profile with the user.
    Object.assign(
      contacts.find((c) => c.uuid === BOB)!,
      {
        name: null,
        profileSharing: false,
      },
    );
    const stores = createStores();
    const repository = new MemoryMessageRepository();
    const sync = new SyncService({ backend, repository, stores, clock: scheduler, scheduler });
    await sync.start();
    await flush();
    const bob = directConversationId(BOB);
    const request = () => selectMessageRequestState(stores, bob);
    await backend.ingest(fixtures.syncSentDm);
    await flush();
    await sync.idle();
    expect(stores.conversations.getState().byId[bob]).toBeDefined();
    expect(request()).toBe('accepted');
    expect(stores.local.getState().acceptedChats[bob]).toBeDefined();
    await sync.stop();
  });

  it('drops a persisted stale peer (no real message anywhere), but keeps one once a real message is seeded', async () => {
    const { backend, storage, scheduler } = setup();
    // Bob: a peer entry persisted by the since-fixed bug that let a system
    // line alone touch and list a DM — no real message anywhere, in the
    // repository or in history (this daemon has none).
    storage.setItem(
      `snowdrop.signal-cli.peers.${SELF_ACI}`,
      JSON.stringify({ peers: { [BOB]: T0 }, aliases: {} }),
    );
    const stores = createStores();
    const repository = new MemoryMessageRepository();
    const sync = new SyncService({ backend, repository, stores, clock: scheduler, scheduler });
    await sync.start();
    await flush();
    expect(stores.conversations.getState().byId[directConversationId(BOB)]).toBeUndefined();

    // Alice: a real message arrives live — the same repository check that
    // dropped Bob confirms her instead, once her message is stored.
    await backend.ingest(fixtures.dmText);
    await flush();
    await sync.idle();
    expect(stores.conversations.getState().byId[directConversationId(ALICE)]).toMatchObject({
      title: 'Alice Liddell',
    });
    await sync.stop();
  });

  it("a system line after a real message never moves its DM up, and doesn't un-drop a stale one", async () => {
    const { backend, scheduler } = setup();
    const stores = createStores();
    const repository = new MemoryMessageRepository();
    const sync = new SyncService({ backend, repository, stores, clock: scheduler, scheduler });
    await sync.start();
    await flush();
    await backend.ingest(fixtures.dmText); // Alice: a real message, sentAt T0.
    await flush();
    await sync.idle();
    const before =
      stores.conversations.getState().byId[directConversationId(ALICE)]?.lastActivityAt;
    expect(before).toBe(T0);
    // A later timer change (sentAt T0 + 70, newer than Alice's real
    // message) is still just a system line: it must not move her up.
    await backend.ingest(fixtures.expirationDm);
    await flush();
    await sync.idle();
    expect(stores.conversations.getState().byId[directConversationId(ALICE)]?.lastActivityAt).toBe(
      before,
    );
    await sync.stop();
  });
});

describe('SignalCliBackend: single-account daemons', () => {
  function singleDaemon() {
    const made = daemonWithAccount();
    made.daemon.handle('listAccounts', () => ({
      error: { code: -32601, message: 'Method not implemented' },
    }));
    return made;
  }

  it('asks for the account when the daemon cannot list accounts', async () => {
    const { daemon } = singleDaemon();
    const { backend } = setup({ daemon });
    await expect(backend.connect()).rejects.toMatchObject({ kind: 'account-required' });
    expect(daemon.streams).toHaveLength(0);
  });

  it('connects without account params and learns our other identifier', async () => {
    const { daemon } = singleDaemon();
    const { backend } = await connected({ daemon, account: SELF_NUMBER });
    expect(backend.account).toBeUndefined();
    expect(daemon.streamUrls).toEqual(['/signal-cli/api/v1/events']);
    const rpcCalls = daemon.calls.filter((c) => c.method !== 'listAccounts');
    expect(rpcCalls.length).toBeGreaterThan(0);
    for (const call of rpcCalls) expect(call.params).not.toHaveProperty('account');

    // Our own sync transcript carries our ACI + number: both are "us".
    const messages = collect(backend, 'message');
    const reactions = collect(backend, 'reaction');
    await backend.ingest(fixtures.syncSentDm);
    await backend.ingest(fixtures.reactionAdd); // targets us by ACI
    expect(messages[0]?.authorId).toBe(SELF_NUMBER);
    expect(reactions[0]?.targetAuthorId).toBe(SELF_NUMBER);
    await backend.send({ conversationId: directConversationId(ALICE), body: 'x', ranges: [] });
    expect(daemon.callsTo('send').at(-1)).not.toHaveProperty('account');
    await backend.disconnect();
  });
});

describe('SignalCliBackend: directory loading', () => {
  it('opens the stream without waiting for a slow listContacts', async () => {
    const { daemon, contacts } = daemonWithAccount();
    let release: () => void = () => undefined;
    daemon.handle(
      'listContacts',
      () =>
        new Promise((resolve) => {
          release = () => {
            resolve({ result: contacts });
          };
        }),
    );
    const { backend } = setup({ daemon });
    const updated = collect(backend, 'contactUpdated');
    await backend.connect();
    await flush();
    expect(backend.getStatus()).toBe('online');
    expect(daemon.streams).toHaveLength(1);
    // Initial sync waits for the same (single) in-flight request.
    const listing = backend.listContacts();
    release();
    expect((await listing).map((c) => c.name)).toEqual(['Alice Liddell', 'Bob Ross']);
    expect(daemon.callsTo('listContacts')).toHaveLength(1);
    expect(updated.map((c) => c.name)).toContain('Alice Liddell');
    await backend.disconnect();
  });

  it('never fails the initial sync because listContacts failed', async () => {
    const { daemon } = daemonWithAccount();
    daemon.handle('listContacts', () => ({ error: { code: -3, message: 'network' } }));
    const { backend } = await connected({ daemon });
    await expect(backend.listContacts()).resolves.toEqual([]);
    await backend.disconnect();
  });

  it('re-lists groups when a message arrives for a group it does not know', async () => {
    const { backend, daemon } = await connected();
    const before = daemon.callsTo('listGroups').length;
    await backend.listConversations();
    expect(daemon.callsTo('listGroups')).toHaveLength(before); // cached (long TTL)
    await backend.ingest(
      receive('alice', {
        dataMessage: dataMessage({
          timestamp: T0 + 3,
          message: 'hi',
          groupInfo: { groupId: 'bmV3', groupName: null, revision: 1, type: 'DELIVER' },
        }),
      }),
    );
    await backend.listConversations();
    expect(daemon.callsTo('listGroups')).toHaveLength(before + 1);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: group change runs', () => {
  it('describes back-to-back updates once, without misattributing them', async () => {
    const { backend, groups } = await connected();
    groups[0] = group({
      name: 'Crux Collective',
      members: [...group().members, { number: BOB_NUMBER, uuid: BOB, isAdmin: false }],
    });
    const messages = collect(backend, 'message');
    const aliceUpdate = receive('alice', {
      dataMessage: dataMessage({ timestamp: T0 + 90, groupInfo: groupInfo('UPDATE') }),
    });
    void backend.ingest(fixtures.groupUpdate);
    await backend.ingest(aliceUpdate);
    expect(messages).toEqual([
      expect.objectContaining({
        id: systemMessageId(ALICE, T0 + 90, 'group'),
        systemText: 'The group name was changed to "Crux Collective". Bob Ross joined the group.',
      }),
    ]);
    await backend.disconnect();
  });

  it('keeps a group UPDATE with text and its system line as two distinct messages', async () => {
    const { backend } = await connected();
    const messages = collect(backend, 'message');
    await backend.ingest(fixtures.groupUpdateWithText);
    expect(messages).toHaveLength(2);
    const [system, content] = messages;
    expect(system).toMatchObject({ id: systemMessageId(BOB, T0 + 95, 'group'), kind: 'system' });
    expect(content).toMatchObject({
      id: messageId(BOB, T0 + 95),
      kind: 'normal',
      body: 'also, bring snacks',
    });
    // Same author and timestamp, but distinct ids: neither was dropped by mergeDuplicate.
    expect(system?.id).not.toBe(content?.id);
    await backend.disconnect();
  });

  it('diffs against the state from when the update arrived, even after a reload', async () => {
    const { backend, groups, scheduler } = await connected();
    groups[0] = group({ name: 'Renamed' });
    const messages = collect(backend, 'message');
    // Queue the update behind a slow contacts sync, then reload groups first.
    const pending = backend.ingest(fixtures.contactsSync);
    void backend.ingest(fixtures.groupUpdate);
    scheduler.advance(DIRECTORY_TTL_MS + 1);
    await backend.listConversations();
    await pending;
    await backend.idle();
    expect(messages.map((m) => m.systemText)).toEqual([
      'Bob Ross changed the group name to "Renamed".',
    ]);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: own changes and edits', () => {
  it('writes local system lines for our own conversation changes', async () => {
    const { backend } = await connected();
    const messages = collect(backend, 'message');
    await backend.updateConversation(GROUP, { title: 'New' });
    await backend.updateConversation(directConversationId(ALICE), { expireTimerSec: 60 });
    expect(messages).toEqual([
      expect.objectContaining({
        id: systemMessageId(SELF_ACI, 1, 'group'),
        kind: 'system',
        systemText: 'You changed the group name to "New".',
      }),
      expect.objectContaining({
        conversationId: directConversationId(ALICE),
        systemText: 'You set disappearing messages to 1 minute.',
      }),
    ]);
    await backend.disconnect();
  });

  it('re-sends the original quote with an edit', async () => {
    const { backend, daemon } = await connected();
    const dm = directConversationId(ALICE);
    const quote = { authorId: ALICE, sentAt: T0, text: 'hello there' };
    const { sentAt } = await backend.send({ conversationId: dm, body: 'hi', ranges: [], quote });
    await backend.edit({ conversationId: dm, targetSentAt: sentAt, body: 'hi!', ranges: [] });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({
      editTimestamp: sentAt,
      quoteTimestamp: T0,
      quoteAuthor: ALICE,
      quoteMessage: 'hello there',
    });
    const other = { authorId: BOB, sentAt: 5, text: 'x' };
    await backend.edit({
      conversationId: dm,
      targetSentAt: 99,
      body: 'y',
      ranges: [],
      quote: other,
    });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({ editTimestamp: 99, quoteAuthor: BOB });
    await backend.disconnect();
  });
});

describe('SignalCliBackend: link preview on an edit', () => {
  it('sends the edited message with its preview, and reports it for the local copy', async () => {
    const { backend, daemon } = await connected();
    const dm = directConversationId(ALICE);
    const result = await backend.edit({
      conversationId: dm,
      targetSentAt: 99,
      body: 'see https://example.org/a',
      ranges: [],
      preview: {
        url: 'https://example.org/a',
        title: 'A page',
        description: 'About it',
        image: { contentType: 'image/png', data: new Blob([new Uint8Array([1, 2, 3])]) },
      },
    });
    expect(daemon.callsTo('send').at(-1)).toMatchObject({
      editTimestamp: 99,
      previewUrl: 'https://example.org/a',
      previewTitle: 'A page',
      previewDescription: 'About it',
      previewImage: expect.stringMatching(/^data:image\/png/u) as unknown,
    });
    expect(result.preview).toMatchObject({ url: 'https://example.org/a', title: 'A page' });

    // No preview on the edit means none goes out (recipients replace the original's).
    const plain = await backend.edit({
      conversationId: dm,
      targetSentAt: 99,
      body: 'no link',
      ranges: [],
    });
    expect(daemon.callsTo('send').at(-1)).not.toHaveProperty('previewUrl');
    expect(plain.preview).toBeUndefined();
    await backend.disconnect();
  });
});

describe('imported phone history', () => {
  it('loads history without emitting arrivals and explicitly starts viewed timers', async () => {
    const { backend, daemon } = setup();
    daemon.reply('getHistoryDirectory', {
      archiveId: 'snapshot',
      entries: [
        { cursor: '1', frame: { recipient: { id: '1', self: {} } } },
        {
          cursor: '2',
          frame: {
            recipient: {
              id: '2',
              contact: {
                aci: Buffer.from(ALICE.replaceAll('-', ''), 'hex').toString('base64'),
                profileGivenName: 'Archived Alice',
              },
            },
          },
        },
        { cursor: '3', frame: { chat: { id: '3', recipientId: '2' } } },
      ],
      nextCursor: '3',
      hasMore: false,
    });
    daemon.reply('getHistoryChat', {
      archiveId: 'snapshot',
      entries: [
        {
          cursor: '4',
          frame: {
            chatItem: {
              chatId: '3',
              authorId: '2',
              dateSent: '1000',
              incoming: { dateReceived: '1001' },
              expiresInMs: '5000',
              standardMessage: { text: { body: 'From the phone' } },
            },
          },
        },
      ],
      nextCursor: '4',
      hasMore: false,
    });
    const arrived = vi.fn();
    backend.on('message', arrived);
    await backend.connect();
    expect((await backend.listContacts()).find((contact) => contact.id === ALICE)?.name).toBe(
      'Alice Liddell',
    );
    const page = await backend.fetchHistory(directConversationId(ALICE), { limit: 50 });
    expect(page.messages[0]).toMatchObject({
      body: 'From the phone',
      historyCursor: 'snapshot:4',
      expiresAfterReadMs: 5000,
    });
    expect(arrived).not.toHaveBeenCalled();
    expect(daemon.callsTo('readHistory')).toEqual([]);
    daemon.reply('readHistory', [{ cursor: '4', expiresAt: '6000', unavailable: false }]);
    expect(
      await backend.readHistory([{ id: messageId(ALICE, 1000), cursor: 'snapshot:4' }]),
    ).toEqual([{ id: messageId(ALICE, 1000), expiresAt: 6000, unavailable: false }]);
    await backend.disconnect();
  });

  it('lists contacts and conversations without history when the directory is unreadable, and says so once', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const { backend, daemon } = setup();
    daemon.reply('getHistoryDirectory', {
      archiveId: 'snapshot',
      entries: [{ cursor: '5', frame: { recipient: { id: '1', self: {} } } }],
      nextCursor: '3', // does not match the last entry
      hasMore: false,
    });
    await backend.connect();
    await expect(backend.listContacts()).resolves.toEqual(expect.any(Array));
    await expect(backend.listConversations()).resolves.toEqual(expect.any(Array));
    await expect(backend.listConversations()).resolves.toEqual(expect.any(Array));
    const lines = warn.mock.calls
      .map((c) => c.map((part) => JSON.stringify(part)).join(' '))
      .filter((l) => l.includes('history unavailable'));
    expect(lines).toHaveLength(1);
    expect(lines[0]).not.toContain('snapshot');
    warn.mockRestore();
    await backend.disconnect();
  });

  it('lists a history-only chat only if it has a real message (not just system entries), carrying the phone archived hint', async () => {
    const CAROL = 'c6666666-6666-4666-8666-666666666666';
    const DINAH = 'd7777777-7777-4777-8777-777777777777';
    const EVAN = 'e8888888-8888-4888-8888-888888888888';
    const recipient = (cursor: string, id: string, aci: string, name: string) => ({
      cursor,
      frame: {
        recipient: {
          id,
          contact: {
            aci: Buffer.from(aci.replaceAll('-', ''), 'hex').toString('base64'),
            profileGivenName: name,
          },
        },
      },
    });
    const daemon = new FakeDaemon()
      .reply('listAccounts', [{ number: SELF_NUMBER, aci: SELF_ACI }])
      .handle('listGroups', () => ({ result: [] }))
      .handle('listContacts', () => ({ result: [] }));
    daemon.reply('getHistoryDirectory', {
      archiveId: 'snapshot',
      entries: [
        { cursor: '1', frame: { recipient: { id: '1', self: {} } } },
        recipient('2', '2', CAROL, 'Carol'),
        recipient('3', '3', DINAH, 'Dinah'),
        // Carol's chat: archived on the phone, and has a message below.
        { cursor: '4', frame: { chat: { id: '10', recipientId: '2', archived: true } } },
        // Dinah's chat: present in the archive, but never had a message.
        { cursor: '5', frame: { chat: { id: '11', recipientId: '3' } } },
        recipient('6', '4', EVAN, 'Evan'),
        // Evan's chat: only a system entry ("joined Signal"), no real message.
        { cursor: '7', frame: { chat: { id: '12', recipientId: '4' } } },
      ],
      nextCursor: '7',
      hasMore: false,
    });
    daemon.handle('getHistoryChat', (params) => ({
      result:
        params.chatId === '10'
          ? {
              archiveId: 'snapshot',
              entries: [
                {
                  cursor: '6',
                  frame: {
                    chatItem: {
                      chatId: '10',
                      authorId: '2',
                      dateSent: '1000',
                      incoming: { dateReceived: '1001' },
                      standardMessage: { text: { body: 'hi' } },
                    },
                  },
                },
              ],
              nextCursor: '6',
              hasMore: false,
            }
          : params.chatId === '12'
            ? {
                archiveId: 'snapshot',
                entries: [
                  {
                    cursor: '9',
                    frame: {
                      chatItem: {
                        chatId: '12',
                        authorId: '4',
                        dateSent: '2000',
                        incoming: { dateReceived: '2001' },
                        updateMessage: { simpleUpdate: { type: 'JOINED_SIGNAL' } },
                      },
                    },
                  },
                ],
                nextCursor: '9',
                hasMore: false,
              }
            : { archiveId: 'snapshot', entries: [], hasMore: false },
    }));
    const { backend } = setup({ daemon });
    await backend.connect();
    await flush();
    const conversations = await backend.listConversations();
    expect(conversations).toEqual([
      expect.objectContaining({
        id: directConversationId(CAROL),
        historyArchived: true,
        lastActivityAt: 1000, // Carol's real message's own dateSent, not 0 or her chat's system entry.
      }),
    ]);
    expect(conversations.find((c) => c.id === directConversationId(DINAH))).toBeUndefined();
    expect(conversations.find((c) => c.id === directConversationId(EVAN))).toBeUndefined();
    // Listing only does the cheap newest-message lookups, never the outgoing scan.
    expect(daemon.callsTo('getHistoryChat').every((c) => c.limit === 8)).toBe(true);
    // That scan is its own call, made on request, and cached.
    expect(await backend.historyHasOutgoing(directConversationId(CAROL))).toBe(false);
    expect(daemon.callsTo('getHistoryChat').some((c) => c.limit === 500)).toBe(true);
    const calls = daemon.callsTo('getHistoryChat').length;
    await backend.historyHasOutgoing(directConversationId(CAROL));
    expect(daemon.callsTo('getHistoryChat')).toHaveLength(calls);
    expect(await backend.historyHasOutgoing(directConversationId('nobody'))).toBe(false);
    await backend.disconnect();
  });

  it('orders a live DM and a live group by the max of their own activity and history', async () => {
    const recipient = (cursor: string, id: string, aci: string, name: string) => ({
      cursor,
      frame: {
        recipient: {
          id,
          contact: {
            aci: Buffer.from(aci.replaceAll('-', ''), 'hex').toString('base64'),
            profileGivenName: name,
          },
        },
      },
    });
    const realItem = (chatId: string, dateSent: string) => ({
      archiveId: 'snapshot',
      entries: [{ cursor: '9', frame: { chatItem: { chatId, dateSent } } }],
      nextCursor: '9',
      hasMore: false,
    });
    const { daemon } = daemonWithAccount();
    daemon.reply('getHistoryDirectory', {
      archiveId: 'snapshot',
      entries: [
        { cursor: '1', frame: { recipient: { id: '1', self: {} } } },
        recipient('2', '2', ALICE, 'Alice'),
        // Alice's chat: a real history message older than her live activity below.
        { cursor: '3', frame: { chat: { id: '10', recipientId: '2' } } },
        // The Climbing Club group (already a live member, see
        // daemonWithAccount): a real history message, but no live-received
        // message this session, so `toGroupConversation`'s own 0 would
        // otherwise leave it unordered.
        {
          cursor: '4',
          frame: {
            recipient: { id: '3', group: { snapshot: { title: { title: 'Climbing Club' } } } },
            signalGroupId: GROUP_ID,
          },
        },
        { cursor: '5', frame: { chat: { id: '11', recipientId: '3' } } },
      ],
      nextCursor: '5',
      hasMore: false,
    });
    daemon.handle('getHistoryChat', (params) => ({
      result:
        params.chatId === '10'
          ? realItem('10', '500')
          : params.chatId === '11'
            ? realItem('11', '600')
            : { archiveId: 'snapshot', entries: [], hasMore: false },
    }));
    const { backend } = setup({ daemon });
    await backend.connect();
    await flush();
    // Alice's live activity (from dmText, sentAt T0) is newer than her history (500).
    await backend.ingest(fixtures.dmText);
    const conversations = await backend.listConversations();
    expect(conversations.find((c) => c.id === directConversationId(ALICE))).toMatchObject({
      lastActivityAt: T0,
    });
    expect(conversations.find((c) => c.id === GROUP)).toMatchObject({ lastActivityAt: 600 });
    await backend.disconnect();
  });

  it('a decrypt failure or a disappearing-timer change alone never lists or bumps a DM', async () => {
    const { backend } = await connected();
    const updates = collect(backend, 'conversationUpdated');
    await backend.ingest({
      account: SELF_NUMBER,
      exception: { message: 'Untrusted identity', type: 'UntrustedIdentityException' },
      envelope: {
        source: BOB_NUMBER,
        sourceNumber: BOB_NUMBER,
        sourceUuid: BOB,
        sourceName: 'Bob Ross',
        sourceDevice: 1,
        timestamp: T0 + 7,
        serverReceivedTimestamp: T0 + 8,
        serverDeliveredTimestamp: T0 + 9,
      },
    });
    await backend.ingest(fixtures.expirationDm); // Alice: disappearing-timer change, no content.
    expect(updates).toEqual([]); // Neither system line announced a conversation.
    const conversations = await backend.listConversations();
    expect(conversations.find((c) => c.id === directConversationId(BOB))).toBeUndefined();
    expect(conversations.find((c) => c.id === directConversationId(ALICE))).toBeUndefined();
    await backend.disconnect();
  });
});

describe('SignalCliBackend: message requests', () => {
  it('accepts a direct request: sendMessageRequestResponse to the recipient, then re-reads contacts', async () => {
    const { backend, daemon, contacts } = await connected();
    const updates = collect(backend, 'contactUpdated');
    const bob = contacts.find((c) => c.uuid === BOB)!;
    Object.assign(bob, { profileSharing: false });
    await backend.listContacts();
    const before = daemon.callsTo('listContacts').length;
    await backend.respondToMessageRequest(directConversationId(BOB), 'accept');
    await flush();
    expect(daemon.callsTo('sendMessageRequestResponse')).toEqual([
      { account: SELF_ACI, recipient: [BOB], type: 'accept' },
    ]);
    expect(daemon.callsTo('listContacts').length).toBeGreaterThan(before);
    Object.assign(bob, { profileSharing: true });
    await backend.respondToMessageRequest(directConversationId(BOB), 'accept');
    await flush();
    expect(updates.at(-1)).toMatchObject({ id: BOB, profileSharing: true });
    await backend.disconnect();
  });

  it('answers a group request with the group id, and leaves the group on delete', async () => {
    const { backend, daemon } = await connected();
    await backend.respondToMessageRequest(GROUP, 'accept');
    expect(daemon.callsTo('sendMessageRequestResponse')).toEqual([
      { account: SELF_ACI, groupId: GROUP_ID, type: 'accept' },
    ]);
    expect(daemon.callsTo('quitGroup')).toEqual([]);
    await backend.respondToMessageRequest(GROUP, 'delete');
    expect(daemon.callsTo('sendMessageRequestResponse').at(-1)).toEqual({
      account: SELF_ACI,
      groupId: GROUP_ID,
      type: 'delete',
    });
    expect(daemon.callsTo('quitGroup')).toEqual([
      { account: SELF_ACI, groupId: GROUP_ID, delete: true },
    ]);
    await backend.disconnect();
  });

  it('still deletes a group request when leaving the group fails', async () => {
    const { backend, daemon } = await connected();
    daemon.handle('quitGroup', () => ({ error: { code: -32603, message: 'not a member' } }));
    await expect(backend.respondToMessageRequest(GROUP, 'delete')).resolves.toBeUndefined();
    await backend.disconnect();
  });

  it('surfaces a failed answer instead of swallowing it', async () => {
    const { backend, daemon } = await connected();
    daemon.handle('sendMessageRequestResponse', () => ({
      error: { code: -32603, message: 'boom' },
    }));
    await expect(
      backend.respondToMessageRequest(directConversationId(BOB), 'accept'),
    ).rejects.toThrow();
    await backend.disconnect();
  });

  it('never answers a request for the note to self', async () => {
    const { backend, daemon } = await connected();
    await backend.respondToMessageRequest(directConversationId(SELF_ACI), 'accept');
    expect(daemon.callsTo('sendMessageRequestResponse')).toEqual([]);
    await backend.disconnect();
  });

  it('blocks and unblocks a contact or a group, then re-reads the directory', async () => {
    const { backend, daemon } = await connected();
    const before = daemon.callsTo('listContacts').length;
    await backend.setBlocked(directConversationId(BOB), true);
    await backend.setBlocked(directConversationId(BOB), false);
    await backend.setBlocked(GROUP, true);
    await backend.setBlocked(GROUP, false);
    await flush();
    expect(daemon.callsTo('block')).toEqual([
      { account: SELF_ACI, recipient: [BOB] },
      { account: SELF_ACI, groupId: [GROUP_ID] },
    ]);
    expect(daemon.callsTo('unblock')).toEqual([
      { account: SELF_ACI, recipient: [BOB] },
      { account: SELF_ACI, groupId: [GROUP_ID] },
    ]);
    expect(daemon.callsTo('listContacts').length).toBeGreaterThan(before);
    await backend.disconnect();
  });

  describe('safety numbers', () => {
    const DIGITS = '12345 67890 12345 67890 12345 67890 12345 67890 12345 67890 12345 67890';
    const row = (trustLevel: string) => ({
      number: BOB_NUMBER,
      uuid: BOB,
      fingerprint: '05aabbcc',
      safetyNumber: DIGITS,
      scannableSafetyNumber: 'AQID',
      trustLevel,
      addedTimestamp: 1,
    });

    it('reads one person: digits, QR bytes and the trust level as Desktop names it', async () => {
      const { backend, daemon } = await connected();
      for (const [level, trust] of [
        ['TRUSTED_VERIFIED', 'verified'],
        ['TRUSTED_UNVERIFIED', 'default'],
        ['UNTRUSTED', 'untrusted'],
        ['SOMETHING_NEW', 'untrusted'],
      ] as const) {
        daemon.handle('listIdentities', () => ({ result: [row(level)] }));
        await expect(backend.getSafetyNumber(BOB)).resolves.toEqual({
          digits: DIGITS,
          qr: [1, 2, 3],
          trust,
        });
      }
      expect(daemon.callsTo('listIdentities')[0]).toEqual({ account: SELF_ACI, number: BOB });
      await backend.disconnect();
    });

    it('answers null when there is no key or no number yet', async () => {
      const { backend, daemon } = await connected();
      daemon.handle('listIdentities', () => ({ result: [] }));
      await expect(backend.getSafetyNumber(BOB)).resolves.toBeNull();
      daemon.handle('listIdentities', () => ({
        result: [{ ...row('UNTRUSTED'), safetyNumber: null }],
      }));
      await expect(backend.getSafetyNumber(BOB)).resolves.toBeNull();
      await backend.disconnect();
    });

    it('verifies with the number the user saw, and approves with trustAllKnownKeys', async () => {
      const { backend, daemon } = await connected();
      daemon.reply('trust', {});
      await backend.verifyIdentity(BOB, DIGITS);
      await backend.approveIdentity(BOB);
      expect(daemon.callsTo('trust')).toEqual([
        { account: SELF_ACI, recipient: BOB, verifiedSafetyNumber: DIGITS },
        { account: SELF_ACI, recipient: BOB, trustAllKnownKeys: true },
      ]);
      await backend.disconnect();
    });

    it('rejects when signal-cli refuses the verification', async () => {
      const { backend, daemon } = await connected();
      daemon.handle('trust', () => ({ error: { code: -1, message: 'Failed to set the trust' } }));
      await expect(backend.verifyIdentity(BOB, DIGITS)).rejects.toMatchObject({ kind: 'user' });
      await backend.disconnect();
    });

    it('reports a send stopped only by a changed key as an untrusted-identity failure', async () => {
      const { backend, daemon } = await connected();
      daemon.handle('send', () => ({
        error: {
          code: -4,
          message: 'Failed to send message due to untrusted identities',
          data: {
            response: {
              timestamp: T0 + 5,
              results: [
                { recipientAddress: { uuid: BOB, number: BOB_NUMBER }, type: 'IDENTITY_FAILURE' },
              ],
            },
          },
        },
      }));
      await expect(
        backend.send({ conversationId: directConversationId(BOB), body: 'hi', ranges: [] }),
      ).rejects.toMatchObject({
        kind: 'send-failed',
        recipientFailures: [{ recipientId: BOB, reason: 'untrusted-identity' }],
      });
      await backend.disconnect();
    });
  });

  it('lists a blocked group as blocked, and a blocked contact with the flag', async () => {
    const { backend, groups, contacts } = await connected();
    Object.assign(groups[0]!, { isBlocked: true });
    Object.assign(
      contacts.find((c) => c.uuid === BOB)!,
      { isBlocked: true },
    );
    await backend.setBlocked(directConversationId(BOB), true);
    await flush();
    expect((await backend.listContacts()).find((c) => c.id === BOB)?.blocked).toBe(true);
    await backend.setBlocked(GROUP, true);
    await flush();
    expect((await backend.listConversations()).find((c) => c.id === GROUP)?.blocked).toBe(true);
    await backend.disconnect();
  });

  it('re-reads contacts soon after a sync message it cannot read (the phone answered a request)', async () => {
    const { backend, daemon, scheduler } = await connected();
    const before = daemon.callsTo('listContacts').length;
    await backend.ingest(receive('self', { syncMessage: {} }));
    scheduler.advance(30_000);
    await flush();
    expect(daemon.callsTo('listContacts').length).toBeGreaterThan(before);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: lookupRecipient', () => {
  const CAROL = 'c3333333-3333-4333-8333-333333333333';
  const CAROL_NUMBER = '+15550003333';

  /** getUserStatus answers for one stranger, by number or by username. */
  function withCarol(daemon: FakeDaemon, extra: Partial<{ number: string | null }> = {}) {
    daemon.handle('getUserStatus', (params) => {
      const numbers = (params.recipient as string[] | undefined) ?? [];
      const names = (params.username as string[] | undefined) ?? [];
      return {
        result: [
          ...numbers.map((recipient) => ({
            recipient,
            number: recipient === CAROL_NUMBER ? CAROL_NUMBER : null,
            uuid: recipient === CAROL_NUMBER ? CAROL : null,
            isRegistered: recipient === CAROL_NUMBER,
          })),
          ...names.map((recipient) => ({
            recipient,
            username: recipient === 'carol.42' ? 'carol.42' : null,
            number: extra.number ?? null,
            uuid: recipient === 'carol.42' ? CAROL : null,
            isRegistered: recipient === 'carol.42',
          })),
        ],
      };
    });
  }

  const fromCarol = (numberToo: boolean) => ({
    account: SELF_NUMBER,
    envelope: {
      source: CAROL_NUMBER,
      sourceNumber: numberToo ? CAROL_NUMBER : null,
      sourceUuid: CAROL,
      sourceName: 'Carol',
      sourceDevice: 1,
      timestamp: T0 + 10,
      serverReceivedTimestamp: T0 + 20,
      serverDeliveredTimestamp: T0 + 30,
      dataMessage: dataMessage({ timestamp: T0 + 10, message: 'hello from carol' }),
    },
  });

  it('asks getUserStatus for a number, and for a username, and returns who was found', async () => {
    const { backend, daemon } = await connected();
    withCarol(daemon);
    expect(await backend.lookupRecipient({ kind: 'phone', e164: CAROL_NUMBER })).toEqual({
      status: 'found',
      id: CAROL,
      number: CAROL_NUMBER,
    });
    expect(await backend.lookupRecipient({ kind: 'username', username: 'carol.42' })).toEqual({
      status: 'found',
      id: CAROL,
      username: 'carol.42',
    });
    expect(daemon.callsTo('getUserStatus')).toEqual([
      { recipient: [CAROL_NUMBER], account: SELF_ACI },
      { username: ['carol.42'], account: SELF_ACI },
    ]);
    await backend.disconnect();
  });

  it('answers not-registered for someone who is not on Signal', async () => {
    const { backend, daemon } = await connected();
    withCarol(daemon);
    expect(await backend.lookupRecipient({ kind: 'phone', e164: '+15550009999' })).toEqual({
      status: 'not-registered',
    });
    expect(await backend.lookupRecipient({ kind: 'username', username: 'nobody.99' })).toEqual({
      status: 'not-registered',
    });
    // An empty answer is the same.
    daemon.reply('getUserStatus', []);
    expect(await backend.lookupRecipient({ kind: 'phone', e164: CAROL_NUMBER })).toEqual({
      status: 'not-registered',
    });
    await backend.disconnect();
  });

  it('answers rate-limited when contact discovery is rate limited, and rejects other failures', async () => {
    const { backend, daemon } = await connected();
    daemon.handle('getUserStatus', () => ({
      error: { code: -5, message: 'Rate limit reached: try again later' },
    }));
    expect(await backend.lookupRecipient({ kind: 'phone', e164: CAROL_NUMBER })).toEqual({
      status: 'rate-limited',
    });
    daemon.handle('getUserStatus', () => ({ error: { code: -3, message: 'Unable to check' } }));
    await expect(
      backend.lookupRecipient({ kind: 'phone', e164: CAROL_NUMBER }),
    ).rejects.toMatchObject({ kind: 'io' });
    await backend.disconnect();
  });

  it('sends nothing to the person and shares no profile: only getUserStatus is called', async () => {
    const { backend, daemon } = await connected();
    withCarol(daemon);
    const before = daemon.calls.length;
    await backend.lookupRecipient({ kind: 'phone', e164: CAROL_NUMBER });
    const methods = daemon.calls.slice(before).map((c) => c.method);
    expect(methods).toEqual(['getUserStatus']);
    for (const method of [
      'send',
      'sendReceipt',
      'sendTyping',
      'updateContact',
      'sendMessageRequestResponse',
    ]) {
      expect(daemon.callsTo(method)).toEqual([]);
    }
    // Looking someone up does not list a conversation with them.
    expect((await backend.listConversations()).map((c) => c.id)).not.toContain(
      directConversationId(CAROL),
    );
    await backend.disconnect();
  });

  it('never forks: the first message from the person lands in the conversation the lookup named', async () => {
    for (const lookup of [
      { kind: 'phone', e164: CAROL_NUMBER },
      { kind: 'username', username: 'carol.42' },
    ] as const) {
      for (const numberToo of [true, false]) {
        const { backend, daemon } = await connected();
        withCarol(daemon);
        const found = await backend.lookupRecipient(lookup);
        expect(found.status).toBe('found');
        const opened = found.status === 'found' ? directConversationId(found.id) : null;
        const messages = collect(backend, 'message');
        const updates = collect(backend, 'conversationUpdated');
        await backend.ingest(fromCarol(numberToo));
        expect(messages.map((m) => m.conversationId)).toEqual([opened]);
        expect(updates.map((c) => c.id)).toEqual([opened]);
        expect(
          (await backend.listConversations())
            .map((c) => c.id)
            .filter((id) => id.includes('c3333333') || id.includes(CAROL_NUMBER)),
        ).toEqual([opened]);
        // Our own first message, sent into the opened conversation, is the same thread.
        await backend.send({ conversationId: opened!, body: 'hi', ranges: [] });
        expect(daemon.callsTo('send').at(-1)).toMatchObject({ recipient: [CAROL] });
        await backend.disconnect();
      }
    }
  });

  it('never forks when the first message is ours: a reply from the person lands in the same thread', async () => {
    const { backend, daemon } = await connected();
    withCarol(daemon);
    const found = await backend.lookupRecipient({ kind: 'phone', e164: CAROL_NUMBER });
    const opened = directConversationId(found.status === 'found' ? found.id : '');
    await backend.send({ conversationId: opened, body: 'hi', ranges: [] });
    const messages = collect(backend, 'message');
    await backend.ingest(fromCarol(true));
    expect(messages.map((m) => m.conversationId)).toEqual([opened]);
    expect(
      (await backend.listConversations()).filter((c) => c.kind === 'direct').map((c) => c.id),
    ).toEqual([opened]);
    await backend.disconnect();
  });

  it('names an existing conversation by the form that already has its history', async () => {
    const s = setup();
    s.storage.setItem(
      `snowdrop.signal-cli.peers.${SELF_ACI}`,
      JSON.stringify({ peers: { [ALICE_NUMBER]: T0 }, aliases: {} }),
    );
    s.daemon.handle('getUserStatus', () => ({
      result: [{ recipient: ALICE_NUMBER, number: ALICE_NUMBER, uuid: ALICE, isRegistered: true }],
    }));
    await s.backend.connect();
    await flush();
    const found = await s.backend.lookupRecipient({ kind: 'phone', e164: ALICE_NUMBER });
    expect(found).toMatchObject({ status: 'found', id: ALICE_NUMBER, name: 'Alice Liddell' });
    await s.backend.disconnect();
  });

  it('resolves our own number to us', async () => {
    const { backend, daemon } = await connected();
    daemon.handle('getUserStatus', () => ({
      result: [{ recipient: SELF_NUMBER, number: SELF_NUMBER, uuid: SELF_ACI, isRegistered: true }],
    }));
    expect(await backend.lookupRecipient({ kind: 'phone', e164: SELF_NUMBER })).toMatchObject({
      status: 'found',
      id: SELF_ACI,
    });
    await backend.disconnect();
  });

  it('logs nothing about who was looked up', async () => {
    const { backend, daemon, debug } = await connected();
    withCarol(daemon);
    debug.mockClear();
    const info = vi.spyOn(console, 'info').mockImplementation(() => undefined);
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const log = vi.spyOn(console, 'log').mockImplementation(() => undefined);
    await backend.lookupRecipient({ kind: 'phone', e164: CAROL_NUMBER });
    await backend.lookupRecipient({ kind: 'username', username: 'carol.42' });
    expect(debug).not.toHaveBeenCalled();
    for (const spy of [info, warn, log]) expect(spy).not.toHaveBeenCalled();
    vi.restoreAllMocks();
    await backend.disconnect();
  });
});

describe('SignalCliBackend: polls', () => {
  const poll = { question: 'Where to?', options: ['Crag', 'Gym'], allowMultiple: true };

  it('creates a poll with sendPollCreate: question, options, and noMulti only for single choice', async () => {
    const { daemon } = daemonWithAccount();
    const { backend } = await connected({ daemon });
    const result = await backend.send({ conversationId: GROUP, body: '', ranges: [], poll });
    expect(result.sentAt).toBe(T0 + 2000);
    await backend.send({
      conversationId: GROUP,
      body: '',
      ranges: [],
      poll: { ...poll, allowMultiple: false },
    });
    const [multi, single] = daemon.callsTo('sendPollCreate');
    expect(multi).toEqual({
      account: SELF_ACI,
      groupId: GROUP_ID,
      question: 'Where to?',
      option: ['Crag', 'Gym'],
    });
    expect(single).toMatchObject({ noMulti: true });
    expect(daemon.callsTo('send')).toEqual([]);
    await backend.disconnect();
  });

  it('refuses a poll signal-cli would refuse without calling the daemon', async () => {
    const { daemon } = daemonWithAccount();
    const { backend } = await connected({ daemon });
    for (const bad of [
      { ...poll, question: '  ' },
      { ...poll, options: ['only one'] },
      { ...poll, options: ['a', 'b'.repeat(101)] },
      { ...poll, options: Array.from({ length: 11 }, (_, i) => `o${i}`) },
    ]) {
      await expect(
        backend.send({ conversationId: GROUP, body: '', ranges: [], poll: bad }),
      ).rejects.toBeInstanceOf(SignalCliError);
    }
    expect(daemon.callsTo('sendPollCreate')).toEqual([]);
    await backend.disconnect();
  });

  it('reports who a poll could not be delivered to, like any send', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('sendPollCreate', {
      timestamp: T0 + 2000,
      results: [{ type: 'NETWORK_FAILURE', recipientAddress: { uuid: ALICE } }],
    });
    const { backend } = await connected({ daemon });
    const result = await backend.send({ conversationId: GROUP, body: '', ranges: [], poll });
    expect(result.recipientFailures).toEqual([{ recipientId: ALICE, reason: 'network' }]);
    await backend.disconnect();
  });

  it('votes with the poll author, timestamp, option indexes and voteCount', async () => {
    const { daemon } = daemonWithAccount();
    const { backend } = await connected({ daemon });
    await backend.votePoll({
      conversationId: GROUP,
      pollAuthorId: ALICE,
      pollSentAt: T0,
      optionIndexes: [1, 0],
      voteCount: 3,
    });
    // A retracted vote still sends its (empty) option list.
    await backend.votePoll({
      conversationId: directConversationId(ALICE),
      pollAuthorId: ALICE,
      pollSentAt: T0,
      optionIndexes: [],
      voteCount: 4,
    });
    expect(daemon.callsTo('sendPollVote')).toEqual([
      {
        account: SELF_ACI,
        groupId: GROUP_ID,
        pollAuthor: ALICE,
        pollTimestamp: T0,
        option: [1, 0],
        voteCount: 3,
      },
      {
        account: SELF_ACI,
        recipient: [ALICE],
        pollAuthor: ALICE,
        pollTimestamp: T0,
        option: [],
        voteCount: 4,
      },
    ]);
    await backend.disconnect();
  });

  it('refuses a vote signal-cli could not take', async () => {
    const { daemon } = daemonWithAccount();
    const { backend } = await connected({ daemon });
    const vote = {
      conversationId: GROUP,
      pollAuthorId: ALICE,
      pollSentAt: T0,
      optionIndexes: [0],
      voteCount: 1,
    };
    for (const bad of [
      { ...vote, optionIndexes: [10] },
      { ...vote, optionIndexes: [0, 0] },
      { ...vote, optionIndexes: [-1] },
      { ...vote, voteCount: 0 },
      { ...vote, pollSentAt: 0 },
    ])
      await expect(backend.votePoll(bad)).rejects.toBeInstanceOf(SignalCliError);
    expect(daemon.callsTo('sendPollVote')).toEqual([]);
    await backend.disconnect();
  });

  it('ends a poll by its timestamp', async () => {
    const { daemon } = daemonWithAccount();
    const { backend } = await connected({ daemon });
    await backend.terminatePoll(GROUP, T0);
    expect(daemon.callsTo('sendPollTerminate')).toEqual([
      { account: SELF_ACI, groupId: GROUP_ID, pollTimestamp: T0 },
    ]);
    await backend.disconnect();
  });

  it('emits received votes and ends, including our own from another device', async () => {
    const { backend } = await connected();
    const votes = collect(backend, 'pollVote');
    const ends = collect(backend, 'pollTerminate');
    await backend.ingest(fixtures.pollVote);
    await backend.ingest(fixtures.syncPollVote);
    await backend.ingest(fixtures.pollTerminate);
    expect(votes.map((v) => [v.voterId, v.optionIndexes])).toEqual([
      [BOB, [1]],
      [SELF_ACI, [0, 1]],
    ]);
    expect(ends).toEqual([
      { conversationId: GROUP, authorId: ALICE, targetSentAt: T0, at: T0 + 60, serverAt: T0 + 150 },
    ]);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: event order and blocking', () => {
  const aliceMessage = (at: number, text: string) =>
    receive('alice', { dataMessage: dataMessage({ timestamp: at, message: text }) });
  const never = (): Promise<never> => new Promise<never>(() => undefined);

  it('delivers caughtUp only after the events that arrived before it', async () => {
    const { backend, daemon, groups } = await connected();
    // A group update waits on a listGroups answer inside the ordered queue.
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    daemon.handle('listGroups', async (params) => {
      await held;
      return {
        result: params.groupId
          ? groups.filter((g) => (params.groupId as string[]).includes(g.id))
          : groups,
      };
    });
    const order: string[] = [];
    backend.on('message', (m) =>
      order.push(m.kind === 'system' ? 'group line' : `message ${m.body}`),
    );
    backend.on('caughtUp', () => order.push('caughtUp'));
    backend.on('catchingUp', () => order.push('catchingUp'));
    void backend.ingest(fixtures.groupUpdate);
    void backend.ingest(aliceMessage(T0 + 200, 'after the update'));
    daemon.lastStream!.push(
      `id:run-9\nevent:receiveCaughtUp\ndata:${JSON.stringify({ account: SELF_ACI })}\n\n`,
    );
    await flush();
    // Nothing behind the held group update has been applied, and neither has caughtUp.
    expect(order).toEqual([]);
    release();
    await backend.idle();
    expect(order).toEqual(['group line', 'message after the update', 'caughtUp']);
    await backend.disconnect();
  });

  it('still emits catchingUp at once, ahead of a held queue', async () => {
    const { backend, daemon } = await connected();
    daemon.handle('listGroups', never);
    const order: string[] = [];
    backend.on('catchingUp', () => order.push('catchingUp'));
    void backend.ingest(fixtures.groupUpdate);
    daemon.lastStream!.push(
      `id:run-8\nevent:receiveCatchingUp\ndata:${JSON.stringify({ account: SELF_ACI })}\n\n`,
    );
    await flush();
    expect(order).toEqual(['catchingUp']);
    await backend.disconnect();
  });

  it('does not hold later events while a contacts sync waits on the contact listing', async () => {
    const { backend, daemon } = await connected();
    daemon.handle('listContacts', never);
    const messages = collect(backend, 'message');
    void backend.ingest(fixtures.contactsSync);
    await backend.ingest(aliceMessage(T0 + 300, 'while contacts load'));
    await backend.idle();
    expect(messages.map((m) => m.body)).toEqual(['while contacts load']);
    await backend.disconnect();
  });

  it('answers the initial queries without waiting out a slow contact listing', async () => {
    const { daemon } = daemonWithAccount();
    daemon.handle('listContacts', never);
    const { backend, scheduler } = await connected({ daemon });
    const slow = 'still waiting';
    const settle = async (promise: Promise<unknown>): Promise<unknown> =>
      Promise.race([promise, flush(3).then(() => slow)]);
    const self = backend.getSelf();
    const contacts = backend.listContacts();
    const conversations = backend.listConversations();
    // Nothing answers before the bound ...
    expect(await settle(self)).toBe(slow);
    scheduler.advance(5_000);
    // ... and everything does once it passes.
    expect(await settle(self)).toMatchObject({ isSelf: true });
    expect(await settle(contacts)).toEqual([]);
    const listed = await settle(conversations);
    expect(listed).not.toBe(slow);
    expect(listed).toEqual([expect.objectContaining({ id: groupConversationId(GROUP_ID) })]);
    await backend.disconnect();
  });

  it('lists conversations and contacts even when the imported history cannot be read', async () => {
    const { daemon } = daemonWithAccount();
    daemon.handle('getHistoryDirectory', () => ({
      error: { code: -3, message: 'broken archive' },
    }));
    const { backend } = await connected({ daemon });
    const conversations = await backend.listConversations();
    expect(conversations.map((c) => c.id)).toEqual([groupConversationId(GROUP_ID)]);
    const contacts = await backend.listContacts();
    expect(contacts.map((c) => c.id)).toContain(ALICE);
    await backend.disconnect();
  });
});

describe('SignalCliBackend + SyncService: startup and catch-up edges', () => {
  const methodMissing = { error: { code: -32601, message: 'Method not implemented' } };
  const gate = () => {
    let open: () => void = () => undefined;
    const opened = new Promise<void>((resolve) => {
      open = resolve;
    });
    return { opened, open };
  };
  const sseEvent = (id: string, event: string) =>
    `id:${id}\nevent:${event}\ndata:${JSON.stringify({ account: SELF_ACI })}\n\n`;

  /** A daemon whose contact listing and history archive each wait to be released. */
  function slowStart() {
    const { daemon, contacts } = daemonWithAccount();
    const contactsGate = gate();
    const historyGate = gate();
    daemon.handle('listContacts', async () => {
      await contactsGate.opened;
      return { result: contacts };
    });
    daemon.handle('getHistoryDirectory', async () => {
      await historyGate.opened;
      return methodMissing;
    });
    const { backend, scheduler } = setup({ daemon });
    const stores = createStores();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
    });
    return { backend, scheduler, stores, sync, contactsGate, historyGate };
  }

  it('keeps a contact listing that finishes while the history is being read', async () => {
    const { scheduler, stores, sync, contactsGate, historyGate } = slowStart();
    const started = sync.start();
    await flush();
    scheduler.advance(5_000); // the initial queries stop waiting for contacts
    await flush();
    contactsGate.open(); // ... and the listing lands while the history is still being read
    await flush();
    historyGate.open();
    await started;
    expect(stores.session.getState().self).toMatchObject({ id: SELF_ACI, name: 'Me Myself' });
    expect(stores.contacts.getState().byId[ALICE]?.name).toBe('Alice Liddell');
    await sync.stop();
  });

  it('applies a contact listing that finishes after the initial sync, self included', async () => {
    const { scheduler, stores, sync, contactsGate, historyGate } = slowStart();
    const started = sync.start();
    await flush();
    scheduler.advance(5_000);
    await flush();
    historyGate.open();
    await started;
    expect(stores.session.getState().self?.name).not.toBe('Me Myself'); // the placeholder
    contactsGate.open();
    await flush();
    expect(stores.session.getState().self).toMatchObject({ id: SELF_ACI, name: 'Me Myself' });
    expect(stores.contacts.getState().byId[ALICE]?.name).toBe('Alice Liddell');
    await sync.stop();
  });

  it('does not end the quiet period while events wait behind a slow group update', async () => {
    const { daemon, groups } = daemonWithAccount();
    const { backend, scheduler } = setup({ daemon });
    const stores = createStores();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
    });
    await sync.start();
    await flush();
    scheduler.advance(5_000); // the first hold ends on its quiet period
    expect(stores.session.getState().notificationsHeld).toBe(false);
    const held = gate();
    daemon.handle('listGroups', async () => {
      await held.opened;
      return { result: groups };
    });
    const arrivals: boolean[] = [];
    sync.on('messageArrived', () => arrivals.push(stores.session.getState().notificationsHeld));
    daemon.lastStream!.push(sseEvent('run-1', 'receiveCatchingUp'));
    await flush();
    expect(stores.session.getState().notificationsHeld).toBe(true);
    void backend.ingest(fixtures.groupUpdate);
    void backend.ingest(
      receive('alice', { dataMessage: dataMessage({ timestamp: T0 + 200, message: 'queued' }) }),
    );
    scheduler.advance(10_000); // far past the quiet period; nothing has been processed
    await flush();
    expect(stores.session.getState().notificationsHeld).toBe(true);
    expect(stores.session.getState().catchingUp).toBe(true);
    held.open();
    await backend.idle();
    await flush();
    await sync.idle();
    expect(arrivals).toHaveLength(2);
    expect(arrivals.every(Boolean)).toBe(true);
    scheduler.advance(2_000);
    expect(stores.session.getState().notificationsHeld).toBe(false);
    await sync.stop();
  });

  it('a caughtUp from an earlier catch-up does not end a newer one', async () => {
    const { daemon, groups } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.21' });
    const { backend, scheduler } = setup({ daemon });
    const stores = createStores();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
    });
    await sync.start();
    await flush();
    daemon.lastStream!.push(sseEvent('run-1', 'receiveCaughtUp'));
    await flush();
    await sync.idle();
    expect(stores.session.getState().notificationsHeld).toBe(false);
    const held = gate();
    daemon.handle('listGroups', async () => {
      await held.opened;
      return { result: groups };
    });
    void backend.ingest(fixtures.groupUpdate);
    const stream = daemon.lastStream!;
    stream.push(sseEvent('run-2', 'receiveCatchingUp'));
    stream.push(sseEvent('run-3', 'receiveCaughtUp')); // queued behind the group update
    stream.push(sseEvent('run-4', 'receiveCatchingUp')); // a newer catch-up begins first
    await flush();
    expect(stores.session.getState().notificationsHeld).toBe(true);
    held.open();
    await backend.idle();
    await flush();
    await sync.idle();
    // The first catch-up's caughtUp has been emitted; the second is still running.
    expect(stores.session.getState().notificationsHeld).toBe(true);
    stream.push(sseEvent('run-5', 'receiveCaughtUp'));
    await flush();
    await sync.idle();
    expect(stores.session.getState().notificationsHeld).toBe(false);
    await sync.stop();
  });

  it('keeps a peer-only DM listed when the history archive could not be read', async () => {
    const { daemon } = daemonWithAccount();
    daemon.handle('getHistoryDirectory', () => ({
      error: { code: -3, message: 'broken archive' },
    }));
    const { backend, storage, scheduler } = setup({ daemon });
    storage.setItem(
      `snowdrop.signal-cli.peers.${SELF_ACI}`,
      JSON.stringify({ peers: { [BOB]: T0 }, aliases: {} }),
    );
    const stores = createStores();
    const sync = new SyncService({
      backend,
      repository: new MemoryMessageRepository(),
      stores,
      clock: scheduler,
      scheduler,
    });
    await sync.start();
    await flush();
    expect(stores.conversations.getState().byId[directConversationId(BOB)]).toBeDefined();
    await sync.stop();
  });
});

describe('SignalCliBackend: deleteAttachments (patches/signal-cli 0028)', () => {
  const connectedWith = async (version: string | null) => {
    const { daemon } = daemonWithAccount();
    daemon.reply('deleteAttachments', { deleted: 2 });
    if (version) daemon.reply('version', { version });
    const { backend } = await connected({ daemon });
    return { daemon, backend };
  };

  it('is a feature from build 28 only', async () => {
    const old = await connectedWith('0.14.8-snowdrop-history.27');
    expect(old.backend.capabilities.features.has('attachmentDelete')).toBe(false);
    await old.backend.disconnect();
    const current = await connectedWith('0.14.8-snowdrop-history.28');
    expect(current.backend.capabilities.features.has('attachmentDelete')).toBe(true);
    await current.backend.disconnect();
  });

  it('sends the ids and returns how many were deleted', async () => {
    const { daemon, backend } = await connectedWith('0.14.8-snowdrop-history.28');
    expect(await backend.deleteAttachments(['a.jpg', 'history:x:1:attachment:0'])).toBe(2);
    expect(daemon.callsTo('deleteAttachments')).toEqual([
      { ids: ['a.jpg', 'history:x:1:attachment:0'], account: SELF_ACI },
    ]);
    await backend.disconnect();
  });

  it('does nothing against an older daemon, or with no ids', async () => {
    const old = await connectedWith('0.14.8-snowdrop-history.27');
    expect(await old.backend.deleteAttachments(['a.jpg'])).toBe(0);
    expect(old.daemon.callsTo('deleteAttachments')).toEqual([]);
    await old.backend.disconnect();
    const current = await connectedWith('0.14.8-snowdrop-history.28');
    expect(await current.backend.deleteAttachments([])).toBe(0);
    expect(current.daemon.callsTo('deleteAttachments')).toEqual([]);
    await current.backend.disconnect();
  });
});

/** A promise the test settles by hand, to hold a daemon reply. */
function gate() {
  let open: () => void = () => undefined;
  const opened = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { opened, open };
}

const aliceTimerUpdate = (seconds: number, at: number, inGroup = false) =>
  receive('alice', {
    dataMessage: dataMessage({
      isExpirationUpdate: true,
      expiresInSeconds: seconds,
      timestamp: at,
      ...(inGroup ? { groupInfo: groupInfo('DELIVER') } : {}),
    }),
  });

describe('SignalCliBackend: listings that were in flight when an event landed', () => {
  it('keeps a DM timer an envelope set while listContacts was in flight', async () => {
    const { daemon } = daemonWithAccount();
    const hold = gate();
    let calls = 0;
    daemon.handle('listContacts', async () => {
      calls++;
      if (calls === 1) await hold.opened;
      return { result: [contact(ALICE, ALICE_NUMBER, 'Alice Liddell')] };
    });
    const { backend } = setup({ daemon });
    const updates = collect(backend, 'conversationUpdated');
    await backend.connect();
    await flush();
    await backend.ingest(
      receive('alice', { dataMessage: dataMessage({ message: 'hi', timestamp: T0 + 2 }) }),
    );
    await backend.ingest(aliceTimerUpdate(30, T0 + 3));
    hold.open();
    await flush();
    const alice = (await backend.listConversations()).find(
      (c) => c.id === directConversationId(ALICE),
    );
    expect(alice?.expireTimerSec).toBe(30);
    // Nothing announced after the timer was set carries the older value.
    const announced = updates.filter((c) => c.id === directConversationId(ALICE));
    expect(announced.at(-1)?.expireTimerSec).toBe(30);
    await backend.disconnect();
  });

  it('keeps a group timer an envelope set while listGroups was in flight, and announces no stale value', async () => {
    const { daemon, groups } = daemonWithAccount();
    const hold = gate();
    let bulk = 0;
    daemon.handle('listGroups', async (params) => {
      if (params.groupId) return { result: [] };
      bulk++;
      const snapshot = structuredClone(groups);
      if (bulk === 2) await hold.opened;
      return { result: snapshot };
    });
    const { backend, scheduler } = await connected({ daemon });
    const updates = collect(backend, 'conversationUpdated');
    scheduler.advance(5_000); // the first re-list after connecting starts, and waits
    await flush();
    await backend.ingest(aliceTimerUpdate(60, T0 + 3, true));
    hold.open();
    await flush();
    const listed = (await backend.listConversations()).find((c) => c.id === GROUP);
    expect(listed?.expireTimerSec).toBe(60);
    expect(updates.filter((c) => c.id === GROUP).at(-1)?.expireTimerSec).toBe(60);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: a forced reload while a listing is in flight', () => {
  /** A daemon whose second bulk listGroups answers from before a later change, and waits for the gates. */
  async function withHeldListing() {
    const { daemon, groups } = daemonWithAccount();
    const holds = [gate(), gate()];
    let bulk = 0;
    daemon.handle('listGroups', async (params) => {
      if (params.groupId) return { result: [] };
      bulk++;
      const snapshot = structuredClone(groups);
      const hold = holds[bulk - 2];
      if (hold) await hold.opened;
      return { result: snapshot };
    });
    const made = await connected({ daemon });
    made.scheduler.advance(5_000); // the first re-list after connecting starts, and waits
    await flush();
    return { ...made, groups, holds, bulkCalls: () => bulk };
  }

  it('lists again after the one in flight, so a groups sync is not missed', async () => {
    const { backend, groups, holds, bulkCalls } = await withHeldListing();
    groups.push(group({ id: 'Zm9vYmFy', name: 'New group' }));
    const ingested = backend.ingest(fixtures.groupsSync);
    await flush();
    holds[0]?.open();
    await flush();
    holds[1]?.open();
    await ingested;
    // The in-flight listing, then a follow-up that sees the sync's groups.
    expect(bulkCalls()).toBe(3);
    const titles = (await backend.listConversations()).map((c) => c.title);
    expect(titles).toContain('New group');
    await backend.disconnect();
  });

  it('counts the freshness window from the start of the follow-up listing', async () => {
    const { backend, scheduler, holds, bulkCalls } = await withHeldListing();
    const ingested = backend.ingest(fixtures.groupsSync);
    await flush();
    holds[0]?.open();
    await flush(); // the follow-up has started and waits
    scheduler.advance(4_000);
    holds[1]?.open();
    await ingested;
    expect(bulkCalls()).toBe(3);
    scheduler.advance(DIRECTORY_TTL_MS - 2_000); // inside the window if counted from the end
    await backend.listConversations();
    expect(bulkCalls()).toBe(4);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: a group update that says we are no longer a member', () => {
  const update = (at: number, groupId = GROUP_ID) =>
    receive('alice', {
      dataMessage: dataMessage({
        timestamp: at,
        groupInfo: { groupId, groupName: null, revision: 8, type: 'UPDATE' },
      }),
    });

  it('marks a group we were in as left, announces it, and says so', async () => {
    const { backend, groups, storage } = await connected();
    const messages = collect(backend, 'message');
    const updates = collect(backend, 'conversationUpdated');
    groups[0] = group({ isMember: false });
    await backend.ingest(update(T0 + 9));
    expect(messages.map((m) => m.systemText)).toEqual([
      'You are no longer a member of this group.',
    ]);
    expect(updates.filter((c) => c.id === GROUP).at(-1)).toMatchObject({ left: true });
    expect((await backend.listConversations()).find((c) => c.id === GROUP)).toMatchObject({
      left: true,
    });
    // Remembered like a group we left ourselves.
    expect(storage.getItem(`snowdrop.signal-cli.left-groups.${SELF_ACI}`)).toContain(GROUP_ID);
    await backend.disconnect();
  });

  it('says nothing about an invite to a group we never joined', async () => {
    const { backend, groups } = await connected();
    const messages = collect(backend, 'message');
    const updates = collect(backend, 'conversationUpdated');
    groups.push(group({ id: 'bmV3', name: 'Invite', isMember: false }));
    await backend.ingest(update(T0 + 9, 'bmV3'));
    expect(messages).toEqual([]);
    expect(updates).toEqual([]);
    expect((await backend.listConversations()).map((c) => c.id)).not.toContain(
      groupConversationId('bmV3'),
    );
    await backend.disconnect();
  });
});

describe('SignalCliBackend: a group re-list that fails', () => {
  /** listGroups for one group fails `failures` times, then answers. */
  async function withFailingRelist(failures: number) {
    const made = daemonWithAccount();
    let remaining = failures;
    let single = 0;
    let bulk = 0;
    made.daemon.handle('listGroups', (params) => {
      if (!params.groupId) {
        bulk++;
        return { result: made.groups };
      }
      single++;
      if (remaining-- > 0) return { error: { code: -3, message: 'io' } };
      return { result: made.groups };
    });
    const connectedMade = await connected({ daemon: made.daemon });
    return { ...connectedMade, groups: made.groups, calls: () => ({ single, bulk }) };
  }

  it('retries once, and describes the change when the retry works', async () => {
    const { backend, groups, calls } = await withFailingRelist(1);
    groups[0] = group({ name: 'Renamed' });
    const messages = collect(backend, 'message');
    await backend.ingest(
      receive('alice', {
        dataMessage: dataMessage({ timestamp: T0 + 9, groupInfo: groupInfo('UPDATE') }),
      }),
    );
    expect(calls().single).toBe(2);
    expect(messages.map((m) => m.systemText)).toEqual([
      'Alice Liddell changed the group name to "Renamed".',
    ]);
    await backend.disconnect();
  });

  it('gives up after the retry: a neutral line, and the next access lists everything again', async () => {
    const { backend, groups, calls } = await withFailingRelist(5);
    groups[0] = group({ name: 'Renamed' });
    const messages = collect(backend, 'message');
    const updates = collect(backend, 'conversationUpdated');
    await backend.ingest(
      receive('alice', {
        dataMessage: dataMessage({ timestamp: T0 + 9, groupInfo: groupInfo('UPDATE') }),
      }),
    );
    expect(calls().single).toBe(2); // one retry, never a loop
    expect(messages.map((m) => m.systemText)).toEqual(['The group was updated.']);
    const bulkBefore = calls().bulk;
    await backend.listConversations();
    expect(calls().bulk).toBe(bulkBefore + 1);
    expect(updates.find((c) => c.id === GROUP)?.title).toBe('Renamed');
    await backend.disconnect();
  });

  it('invalidates the groups when the listing after a sync fails too', async () => {
    const { daemon, groups } = daemonWithAccount();
    let failing = false;
    let bulk = 0;
    daemon.handle('listGroups', (params) => {
      if (params.groupId) return { result: groups };
      bulk++;
      return failing ? { error: { code: -3, message: 'io' } } : { result: groups };
    });
    const { backend } = await connected({ daemon });
    failing = true;
    const before = bulk;
    await backend.ingest(fixtures.groupsSync);
    expect(bulk).toBe(before + 2); // once, and one retry
    failing = false;
    await backend.listConversations();
    expect(bulk).toBe(before + 3);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: refreshes an unknown author or sync type triggers', () => {
  const STRANGER = 'c3333333-3333-4333-8333-333333333333';
  const fromStranger = (at: number) => {
    const base = receive('alice', { dataMessage: dataMessage({ message: 'hi', timestamp: at }) });
    return {
      ...base,
      envelope: {
        ...(base.envelope as object),
        source: STRANGER,
        sourceNumber: null,
        sourceUuid: STRANGER,
      },
    };
  };

  it('lists contacts at most once per ten minutes for the same unknown author', async () => {
    const { backend, daemon, scheduler } = await connected();
    const lists = () => daemon.callsTo('listContacts').length;
    const before = lists();
    await backend.ingest(fromStranger(T0 + 10));
    scheduler.advance(10_000);
    await flush();
    expect(lists()).toBe(before + 1);
    // Still not in the contact list: every further message used to list again.
    await backend.ingest(fromStranger(T0 + 11));
    scheduler.advance(10_000);
    await flush();
    await backend.ingest(fromStranger(T0 + 12));
    scheduler.advance(10_000);
    await flush();
    expect(lists()).toBe(before + 1);
    scheduler.advance(DIRECTORY_TTL_MS);
    await backend.ingest(fromStranger(T0 + 13));
    scheduler.advance(10_000);
    await flush();
    expect(lists()).toBe(before + 2);
    await backend.disconnect();
  });

  it('still refreshes for a different unknown author', async () => {
    const { backend, daemon, scheduler } = await connected();
    const before = daemon.callsTo('listContacts').length;
    await backend.ingest(fromStranger(T0 + 10));
    scheduler.advance(10_000);
    await flush();
    const other = fromStranger(T0 + 11);
    (other.envelope as Record<string, unknown>).sourceUuid = 'd4444444-4444-4444-8444-444444444444';
    await backend.ingest(other);
    scheduler.advance(10_000);
    await flush();
    expect(daemon.callsTo('listContacts')).toHaveLength(before + 2);
    await backend.disconnect();
  });

  it('lists contacts at most once per ten minutes for the same unhandled sync type', async () => {
    const { backend, daemon, scheduler } = await connected();
    const before = daemon.callsTo('listContacts').length;
    const hint = (type: string | null) =>
      receive('self', { syncMessage: { type, readMessages: [] } });
    for (let i = 0; i < 3; i++) {
      await backend.ingest(hint('FUTURE_SYNC'));
      scheduler.advance(10_000);
      await flush();
    }
    expect(daemon.callsTo('listContacts')).toHaveLength(before + 1);
    await backend.ingest(hint('ANOTHER_FUTURE_SYNC'));
    scheduler.advance(10_000);
    await flush();
    expect(daemon.callsTo('listContacts')).toHaveLength(before + 2);
    await backend.disconnect();
  });
});

describe('SignalCliBackend: an event that cannot be read', () => {
  /** A transport on the fake daemon that hands the test the stream's callbacks. */
  class FeedTransport implements SignalCliTransport {
    options: EventSubscriptionOptions | null = null;
    private readonly inner: HttpTransport;
    constructor(daemon: FakeDaemon) {
      this.inner = new HttpTransport({ baseUrl: '/signal-cli', fetch: daemon.fetch });
    }
    get resumeScope(): string {
      return 'feed';
    }
    get description(): string {
      return 'feed';
    }
    check(options: TransportCallOptions): Promise<void> {
      return this.inner.check(options);
    }
    request(m: string, p: RpcParams | undefined, o: TransportCallOptions): Promise<RpcReply> {
      return this.inner.request(m, p, o);
    }
    subscribe(options: EventSubscriptionOptions): EventSubscription {
      this.options = options;
      return {
        start: () => {
          options.onState({ kind: 'open' });
        },
        stop: () => Promise.resolve(),
        reconnectNow: () => undefined,
      };
    }
  }

  it('logs only what kind of failure it was, and still moves the resume position on', async () => {
    const { daemon } = daemonWithAccount();
    const transport = new FeedTransport(daemon);
    const debug = vi.fn();
    const scheduler = new ManualScheduler(T0 + 1000);
    const backend = new SignalCliBackend({
      baseUrl: '',
      transport,
      clock: scheduler,
      scheduler,
      storage: createMemoryStorage(),
      debug,
    });
    const checkpoints = collect(backend, 'checkpoint');
    await backend.connect();
    await flush();
    // Reading this payload throws (the way a bug in the normaliser would).
    const payload = { account: SELF_NUMBER, envelope: {} as Record<string, unknown> };
    Object.defineProperty(payload.envelope, 'sourceUuid', {
      enumerable: true,
      get() {
        throw new TypeError('secret message text');
      },
    });
    transport.options?.onEvent({ type: 'receive', data: payload, cursor: 'c1' });
    await backend.idle();
    expect(checkpoints).toEqual([{ cursor: 'c1' }]);
    const logged = JSON.stringify(debug.mock.calls);
    expect(logged).toContain('TypeError');
    expect(logged).not.toContain('secret');
    await backend.disconnect();
  });
});

describe('SignalCliBackend: a connect that fails', () => {
  it('leaves nothing of the attempt behind', async () => {
    const { daemon } = daemonWithAccount();
    daemon.reply('version', { version: '0.14.8-snowdrop-history.28' });
    daemon.handle('listGroups', () => ({ error: { code: -3, message: 'io' } }));
    const { backend } = setup({ daemon });
    await expect(backend.connect()).rejects.toMatchObject({ kind: 'io' });
    expect(backend.getStatus()).toBe('error');
    // The version-dependent features of the failed attempt are gone, as after a disconnect.
    expect([...backend.capabilities.features].sort()).toEqual(
      [...SignalCliBackend.FEATURES].sort(),
    );
    // And so is the account: nothing acts as if connected.
    await expect(backend.getSelf()).rejects.toMatchObject({ kind: 'no-account' });
  });
});

describe('SignalCliBackend: a send whose reply cannot be read', () => {
  it('says it may have been sent, so a retry is known to risk a duplicate', async () => {
    const { daemon } = daemonWithAccount();
    daemon.handle('send', () => ({ result: { timestamp: 'abc', results: [] } }));
    const { backend } = await connected({ daemon });
    const error: unknown = await backend
      .send({ conversationId: directConversationId(ALICE), body: 'hi', ranges: [] })
      .catch((e: unknown) => e);
    expect(error).toMatchObject({ kind: 'invalid-response', outcome: 'maybe-sent' });
    await backend.disconnect();
  });
});
