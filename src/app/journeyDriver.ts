/**
 * The journey build's test driver (`vite build --mode journey`; never in the
 * normal production build, where `import.meta.env.MODE` is not "journey" and
 * every call site below is dead code).
 *
 * It gives a scripted user journey (journeys/) control over the demo backend
 * from outside the page: live arrivals, a catch-up replayed in bursts the way
 * the patched signal-cli does it, receipts, typing. It reuses the backend's
 * own hooks (`deliver`, `emit`) and adds no behaviour of its own.
 *
 * `?journeyCatchUp=held` makes the demo act like a patched signal-cli
 * (`catchingUpSignal`, `orderedCatchingUp`): the connection's own catch-up
 * stays open until the journey calls `caughtUp()`.
 */
import type { MockBackend } from '@/core/backend/mock';
import { MOCK_EMOJI_PNG } from '@/core/backend/mock/content/customEmoji';
import { AppError } from '@/core/lib';
import { messageId, type Attachment, type ConversationId, type Message } from '@/core/domain';
import {
  attentionOf,
  isMuted,
  selectConversationView,
  sessionSelectors,
  uiSelectors,
} from '@/core/stores';
import { previewText } from '@/ui/features/conversation';
import type { Snowdrop } from './createSnowdrop';

/** Set before the backend connects, read when the driver is installed. */
const held = { enabled: false, released: false, seq: 0 };
let prepared: MockBackend | null = null;
/** The demo's own round-trip latency, which the boot runs without (see `bootWithoutLatency`). */
let normalLatencyMs = 0;

/** The backend's latency, which is read-only to everyone but this driver. */
type WithLatency = { latencyMs: number };

/**
 * A journey does not test the boot: the round trips of the boot (connect, the conversation list, the
 * history each chat opens with) run with almost no latency, so each journey starts about half a second
 * sooner. The demo's normal latency is back as soon as the initial sync is done (the session is ready,
 * which is when the conversation list shows), before the journey takes its first step.
 */
function bootWithoutLatency(backend: MockBackend): void {
  const target = backend as unknown as WithLatency;
  normalLatencyMs = target.latencyMs;
  if (normalLatencyMs > 1) target.latencyMs = 1;
}

function restoreLatencyOnceReady(snowdrop: Snowdrop, backend: MockBackend): void {
  const target = backend as unknown as WithLatency;
  if (target.latencyMs === normalLatencyMs) return;
  const restore = (): boolean => {
    if (!sessionSelectors.ready(snowdrop.stores.session.getState())) return false;
    target.latencyMs = normalLatencyMs;
    return true;
  };
  if (restore()) return;
  const stop = snowdrop.stores.session.subscribe(() => {
    if (restore()) stop();
  });
}

/** Called by the mock registration once the backend exists, before it connects. */
export function prepareJourneyBackend(backend: MockBackend): void {
  prepared = backend;
  bootWithoutLatency(backend);
  held.enabled = new URLSearchParams(window.location.search).get('journeyCatchUp') === 'held';
  if (!held.enabled) return;
  backend.capabilities.setFeature('catchingUpSignal', true);
  backend.capabilities.setFeature('orderedCatchingUp', true);
  // The demo says "caught up" the moment it connects; a patched signal-cli
  // says it only after the backlog. Hold that one signal back.
  const realEmit = backend.emit.bind(backend);
  backend.emit = (event, payload) => {
    if (event === 'caughtUp' && !held.released) return;
    realEmit(event, payload);
  };
}

export interface DeliverOptions {
  /** A conversation key of the demo world (`crux`, `dm-ines`, ...). */
  conversation: string;
  count?: number;
  /** Pause between messages, ms. */
  spacingMs?: number;
  /** A person key (`ines`); defaults to the conversation's first other member. */
  from?: string;
  /** Each body reads `<text> <n>`, or exactly `<text>` with `exact`. */
  text?: string;
  /** The body is `text` as given (a message of one emoji, say). */
  exact?: boolean;
  /** The message delivers a `:partyblob:` custom emoji and the body is `text` (with the token). */
  customEmoji?: boolean;
  /** The message is a poll with this question and these options (no votes yet); the body is empty. */
  poll?: { question: string; options: string[]; allowMultiple?: boolean };
  /** The message's files, each with a `url` the page can load. */
  attachments?: Attachment[];
}

export interface JourneyDriver {
  /** The conversation id for a world key. */
  conversationId(key: string): string;
  /** Live arrivals; resolves after the last one. */
  deliver(options: DeliverOptions): Promise<number>;
  /** The backend starts draining a queue again (`catchingUp`). */
  startCatchUp(): void;
  /** The backend says its queue is drained (`caughtUp`). */
  caughtUp(): void;
  /** Receipts for every message the user sent in the conversation. */
  receipt(conversation: string, type: 'delivered' | 'read'): number;
  typing(conversation: string, typing: boolean, from?: string): void;
  /** The group's record as another member's change would send it, without `memberId` (a member removed). */
  removeMember(conversation: string, memberId: string): void;
  /** Any backend event, as if it came from the network (an edit, a delete, a reaction, a group change). */
  emit(event: string, payload: unknown): void;
  /** Every history load from now on takes this many ms longer (a slow real backend). */
  setLoadDelay(ms: number): void;
  /** Every send from now on takes this many ms before the backend takes it (a message stays pending). */
  setSendDelay(ms: number): void;
  /** Every answer to a message request (accept, delete) from now on takes this many ms before the backend takes it. */
  setAnswerDelay(ms: number): void;
  /**
   * The connection goes away (the daemon stops): the backend turns offline, so every command fails
   * with "Not connected", and what arrives meanwhile (`deliver`, `emit`) waits until `restore`.
   */
  drop(): Promise<void>;
  /** The connection comes back: the backend reconnects, then what waited arrives in a burst. */
  restore(): Promise<void>;
  /** The server refuses this device (the phone removed it). */
  refuseAccount(): void;
  /** A phone scans the link screen's code: one on this account, or on another. False if none was waiting. */
  scanCode(sameAccount: boolean): boolean;
  /** How many read receipts / read syncs the backend has taken so far. */
  readsTaken(): number;
  /** Shows an info toast; returns its id. */
  toast(message: string): string;
  dismissToast(id: string): void;
  state(): JourneyState;
}

/** What a conversation should show in the sidebar, worked out from the stores and the demo's history. */
export interface JourneyConversation {
  id: string;
  /** The world key (`dm-priya`), usable with `deliver`, `typing` and `receipt`. */
  key: string;
  title: string;
  /** The preview the newest message calls for (`previewText`), empty without one. */
  expectedPreview: string;
  unread: number;
  mentions: number;
  /** The unread marker the row should carry (`attentionOf`). */
  hasUnread: boolean;
  muted: boolean;
  /** A direct chat the demo refuses to send to (a changed, unapproved key), by design. */
  sendRefused: boolean;
}

export interface JourneyState {
  selected: string | null;
  online: boolean;
  catchingUp: boolean;
  /** The notification hold (`notificationsHeld`): on from a connect until the queue is empty. */
  notificationsHeld: boolean;
  /** What the app believes about its window (`document.hasFocus()` at the last focus event). */
  windowFocused: boolean;
  /** Whether the open chat's list is scrolled away from the newest message. */
  scrolledUp: boolean;
  /** How many messages of the open chat are loaded. */
  loaded: number;
  selfId: string;
  conversations: JourneyConversation[];
}

function openScrolledUp(snowdrop: Snowdrop): boolean {
  const ui = snowdrop.stores.ui.getState();
  const open = uiSelectors.selectedConversation(ui);
  return open !== null && ui.scrolledUp[open] === true;
}

function openLoaded(snowdrop: Snowdrop): number {
  const open = uiSelectors.selectedConversation(snowdrop.stores.ui.getState());
  return open === null ? 0 : (snowdrop.stores.messages.getState().windows[open]?.ids.length ?? 0);
}

let lastSentAt = 0;
/** Strictly increasing, so no two messages ever share an identity. */
function nextSentAt(): number {
  lastSentAt = Math.max(Date.now(), lastSentAt + 1);
  return lastSentAt;
}

export function createJourneyDriver(snowdrop: Snowdrop, backend: MockBackend): JourneyDriver {
  const { world } = backend;
  const conv = (key: string): ConversationId => {
    const id = world.conversationIds.get(key);
    if (!id) throw new Error(`journey: unknown conversation "${key}"`);
    return id;
  };
  const sender = (id: ConversationId, from: string | undefined): string => {
    const personId = from === undefined ? undefined : world.personIds.get(from);
    const members = world.conversations.get(id)?.memberIds ?? [];
    const author = personId ?? members.find((m) => m !== world.self.id);
    if (!author) throw new Error('journey: nobody to send from');
    return author;
  };
  // While the connection is dropped, what would arrive from the network waits here.
  let waiting: (() => void)[] | null = null;
  const deliverNow = backend.deliver.bind(backend);
  backend.deliver = (message) => {
    if (waiting)
      waiting.push(() => {
        deliverNow(message);
      });
    else deliverNow(message);
  };
  const emitNow = backend.emit.bind(backend);
  const arrive = (event: string, payload: unknown): void => {
    if (waiting && event !== 'status')
      waiting.push(() => {
        emitNow(event as 'status', payload as never);
      });
    else emitNow(event as 'status', payload as never);
  };
  // The demo takes a read receipt and a delete sync even with no connection; a real daemon cannot.
  const markReadNow = backend.markRead.bind(backend);
  backend.markRead = async (...args) => {
    if (waiting) throw new AppError('unreachable', 'Not connected');
    return markReadNow(...args);
  };
  const syncDeleteNow = backend.syncDeleteForMe.bind(backend);
  backend.syncDeleteForMe = async (...args) => {
    if (waiting) throw new AppError('unreachable', 'Not connected');
    return syncDeleteNow(...args);
  };
  let sendDelayMs: number | null = null;
  let answerDelayMs: number | null = null;
  return {
    conversationId: (key) => conv(key),
    deliver: async ({
      conversation,
      count = 1,
      spacingMs = 0,
      from,
      text = 'Journey message',
      exact = false,
      customEmoji = false,
      poll,
      attachments = [],
    }) => {
      const id = conv(conversation);
      const authorId = sender(id, from);
      for (let i = 0; i < count; i++) {
        if (i > 0 && spacingMs > 0) await new Promise((r) => setTimeout(r, spacingMs));
        const sentAt = nextSentAt();
        const message: Message = {
          id: messageId(authorId, sentAt),
          conversationId: id,
          authorId,
          sentAt,
          receivedAt: sentAt,
          body: poll ? '' : exact || customEmoji ? text : `${text} ${i + 1}`,
          ...(poll
            ? {
                poll: {
                  question: poll.question,
                  options: [...poll.options],
                  allowMultiple: poll.allowMultiple === true,
                  votes: [],
                },
              }
            : {}),
          ranges: [],
          attachments: [...attachments],
          reactions: [],
          status: 'read',
          kind: 'normal',
          ...(customEmoji
            ? {
                customEmoji: [
                  {
                    name: 'partyblob',
                    attachment: {
                      id: `${sentAt.toString(36)}-e0`,
                      contentType: 'image/png',
                      fileName: 'partyblob.png',
                      size: 300,
                      width: 48,
                      height: 48,
                      url: MOCK_EMOJI_PNG.sunny,
                    },
                  },
                ],
              }
            : {}),
        };
        backend.deliver(message);
      }
      return count;
    },
    startCatchUp: () => {
      held.seq += 1;
      backend.emit('catchingUp', { seq: held.seq });
    },
    caughtUp: () => {
      held.released = true;
      backend.emit('caughtUp', { seq: held.seq });
    },
    receipt: (conversation, type) => {
      const id = conv(conversation);
      const sentAts = (world.histories.get(id) ?? [])
        .filter((m) => m.authorId === world.self.id)
        .map((m) => m.sentAt);
      const authorId = sender(id, undefined);
      if (sentAts.length > 0) backend.emit('receipt', { authorId, sentAts, type });
      return sentAts.length;
    },
    setLoadDelay: (ms) => {
      backend.historyDelayMs = ms;
    },
    setSendDelay: (ms) => {
      if (sendDelayMs === null) {
        const send = backend.send.bind(backend);
        backend.send = async (input, options) => {
          await new Promise((r) => setTimeout(r, sendDelayMs ?? 0));
          return send(input, options);
        };
      }
      sendDelayMs = ms;
    },
    setAnswerDelay: (ms) => {
      if (answerDelayMs === null) {
        const respond = backend.respondToMessageRequest.bind(backend);
        backend.respondToMessageRequest = async (id, response) => {
          await new Promise((r) => setTimeout(r, answerDelayMs ?? 0));
          return respond(id, response);
        };
      }
      answerDelayMs = ms;
    },
    toast: (message) =>
      snowdrop.stores.ui.getState().pushToast({ message, kind: 'info', source: 'core' }),
    dismissToast: (id) => {
      snowdrop.stores.ui.getState().dismissToast(id);
    },
    emit: (event, payload) => {
      arrive(event, payload);
    },
    refuseAccount: () => {
      backend.refuseAccount();
    },
    scanCode: (sameAccount) => backend.scanCode(sameAccount),
    readsTaken: () => backend.readReceiptsSent.length,
    drop: async () => {
      waiting ??= [];
      await backend.disconnect();
    },
    restore: async () => {
      // A daemon says it has caught up after what it queued, not before: the demo's connect
      // announces it at once, so that is held back until the burst has arrived.
      const heldCaughtUp: unknown[] = [];
      backend.emit = (event, payload) => {
        if (event === 'caughtUp') heldCaughtUp.push(payload);
        else emitNow(event, payload);
      };
      try {
        await backend.connect();
      } finally {
        backend.emit = emitNow;
      }
      const burst = waiting ?? [];
      waiting = null;
      for (const arrival of burst) arrival();
      for (const payload of heldCaughtUp) emitNow('caughtUp', payload as never);
    },
    removeMember: (conversation, memberId) => {
      const id = conv(conversation);
      const current = snowdrop.stores.conversations.getState().byId[id];
      if (!current) throw new Error('journey: the conversation is not loaded');
      backend.emit(
        'conversationUpdated',
        structuredClone({
          ...current,
          memberIds: current.memberIds.filter((m) => m !== memberId),
          adminIds: current.adminIds.filter((m) => m !== memberId),
        }),
      );
    },
    typing: (conversation, typing, from) => {
      const id = conv(conversation);
      backend.emit('typing', { conversationId: id, authorId: sender(id, from), typing });
    },
    state: () => {
      const { conversations, messages, contacts, session, local } = snowdrop.stores;
      const selfId = session.getState().self?.id ?? world.self.id;
      const nameFor = (contactId: string) => contacts.getState().byId[contactId]?.name ?? 'Someone';
      const now = Date.now();
      const keys = new Map<string, string>();
      for (const [key, id] of world.conversationIds) keys.set(id, key);
      const newest = (id: ConversationId): Message | undefined => {
        const window = messages.getState().windows[id];
        if (window?.loaded && window.anchoredToPresent) {
          const lastId = window.ids[window.ids.length - 1];
          return lastId === undefined ? undefined : window.byId[lastId];
        }
        // A chat that is not open: the demo's own history, less what the user removed on this
        // device (deleted for me), which the repository no longer holds.
        return world.histories.get(id)?.findLast((m) => !snowdrop.expiry.hasPurged(m.id));
      };
      const { byId, unread: unreadById } = conversations.getState();
      const rows = Object.values(byId).flatMap(({ id }): JourneyConversation[] => {
        const view = selectConversationView(byId, local.getState().conversations, id);
        if (!view) return [];
        const unread = unreadById[id];
        const muted = isMuted(view.muted, now);
        const attention = attentionOf(unread, muted, view.markedUnread === true);
        return [
          {
            id,
            key: keys.get(id) ?? '',
            title: view.title,
            expectedPreview: previewText(newest(id), {
              selfId,
              isGroup: view.kind === 'group',
              nameFor,
            }),
            unread: unread?.count ?? 0,
            mentions: unread?.mentions ?? 0,
            hasUnread: attention.hasUnread,
            muted,
            sendRefused:
              view.kind === 'direct' && view.memberIds.some((m) => world.untrustedIds.has(m)),
          },
        ];
      });
      return {
        selected: uiSelectors.selectedConversation(snowdrop.stores.ui.getState()) ?? null,
        online: backend.getStatus() === 'online',
        catchingUp: session.getState().catchingUp,
        notificationsHeld: session.getState().notificationsHeld,
        windowFocused: snowdrop.stores.ui.getState().windowFocused,
        scrolledUp: openScrolledUp(snowdrop),
        loaded: openLoaded(snowdrop),
        selfId,
        conversations: rows,
      };
    },
  };
}

/** Longest wait for the plugins before the driver is installed anyway. */
const PLUGINS_SETTLE_MS = 5000;

/**
 * Resolves once every enabled plugin has started or failed (at once in safe mode, where none
 * start). The conversation list can show before the plugins start, and a journey's first key
 * must reach the plugins' key layers (e.g. Vim's Esc).
 */
export function pluginsSettled(snowdrop: Pick<Snowdrop, 'plugins'>): Promise<void> {
  const { plugins } = snowdrop;
  const settled = () =>
    plugins.safeMode ||
    plugins.list().every((p) => !p.enabled || p.status === 'running' || p.status === 'failed');
  if (settled()) return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => {
      unsubscribe();
      clearTimeout(timer);
      resolve();
    };
    const unsubscribe = plugins.subscribe(() => {
      if (settled()) done();
    });
    const timer = setTimeout(done, PLUGINS_SETTLE_MS);
  });
}

/** Installs `window.__journey` once the demo backend is up and the plugins have started. */
export function installJourneyDriver(snowdrop: Snowdrop): void {
  void snowdrop.backendReady.then(async () => {
    if (!prepared) return;
    restoreLatencyOnceReady(snowdrop, prepared);
    await pluginsSettled(snowdrop);
    Object.assign(window, { __journey: createJourneyDriver(snowdrop, prepared) });
  });
}
