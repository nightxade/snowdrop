/**
 * Disappearing messages: the purge schedule and the purge itself, the
 * tombstones that stop a purged message coming back, and the countdowns of
 * messages imported from the history archive (recovering them after a
 * restart, starting them once the user sees the message).
 *
 * SyncService owns the queue, the connection and the generation; it attaches
 * itself (see {@link ExpiryHost}) so the purge runs inside that queue and
 * stale work is dropped after a stop, exactly as when this lived there.
 */
import type { ChatBackend } from '@/core/backend';
import type { ConversationId, Message, MessageId } from '@/core/domain';
import type { Cancel, Clock, Scheduler } from '@/core/lib';
import type { MessageRepository } from '@/core/persistence';
import type { Stores } from '@/core/stores';
import type { DeletedMessages } from './deletedMessages';
import { refreshPreviewAfterRemoval } from './sidebarPreview';
import { consoleReporter, type ErrorReporter } from './types';

export interface ExpiryServiceDeps {
  backend: ChatBackend;
  repository: MessageRepository;
  stores: Stores;
  clock: Clock;
  scheduler: Scheduler;
  /** A purged message is also remembered for good, so the history archive never brings it back. */
  deleted?: DeletedMessages;
  /** Messages that left the app for good: what the backend keeps of their attachments is dropped (`AttachmentCleanup`). */
  releaseAttachments?: (messages: readonly Message[]) => void;
  /** How often expired (disappearing) messages are purged. */
  purgeIntervalMs?: number;
  onError?: ErrorReporter;
}

/** What the sync engine lends this service: its connection, queue and generation. */
export interface ExpiryHost {
  /** Whether a connect has finished (the purge timer only runs then). */
  isConnected: () => boolean;
  /** Bumped by the engine on stop; async work from an older generation is dropped. */
  generation: () => number;
  /** Runs `task` on the engine's event queue, behind whatever is already queued. */
  runQueued: (name: string, task: () => Promise<void>) => void;
  /** A message is gone: whatever was said about it stops applying. */
  announceRemoved: (message: Message) => void;
}

/** How many purged message ids are remembered to suppress re-delivery. */
const PURGED_TOMBSTONES = 2_000;

/** Messages handled per purge or recovery batch. */
const BATCH = 500;

export class ExpiryService {
  private readonly onError: ErrorReporter;
  private host: ExpiryHost = {
    isConnected: () => false,
    generation: () => 0,
    runQueued: () => undefined,
    announceRemoved: () => undefined,
  };
  /** Bumped by `teardown`: a purge that began before it is over and does nothing more. */
  private stopped = 0;
  private purgeTimer: Cancel | null = null;
  private nextPurgeAt = Infinity;
  /** Fires at the earliest known `expiresAt` that is later than the beat (see `armDue`). */
  private dueTimer: Cancel | null = null;
  private dueAt = Infinity;
  private readonly readingHistory = new Set<MessageId>();
  /**
   * Tombstones of purged disappearing messages (bounded, oldest evicted).
   * In memory only: after a reload, a replayed message is already past its
   * `expiresAt` (adapters derive it from the server receive time) and is
   * dropped by the check in onMessage instead.
   */
  private readonly purged = new Set<MessageId>();

  constructor(private readonly deps: ExpiryServiceDeps) {
    this.onError = deps.onError ?? consoleReporter;
  }

  /** Called by the sync engine that owns the queue this service purges on. */
  attach(host: ExpiryHost): void {
    this.host = host;
  }

  /** Cancels the purge timer (the engine's stop). */
  teardown(): void {
    this.stopped++;
    this.purgeTimer?.();
    this.purgeTimer = null;
    this.dueTimer?.();
    this.dueTimer = null;
    this.dueAt = Infinity;
  }

  /** Whether a message was purged (and so must not be brought back by a late event). */
  hasPurged(id: MessageId): boolean {
    return this.purged.has(id);
  }

  /** Remembers a purged message id so a re-delivery is dropped. */
  rememberPurged(id: MessageId): void {
    this.purged.add(id);
    if (this.purged.size > PURGED_TOMBSTONES) {
      const oldest = this.purged.values().next().value;
      if (oldest !== undefined) this.purged.delete(oldest);
    }
  }

  /** Purges expired messages after `delayMs` (and then periodically while running). */
  schedulePurge(delayMs: number): void {
    // Not while stopped (`teardown()` cancels the timer); a connect that has
    // finished is no reason to stop purging.
    if (!this.host.isConnected()) return;
    const at = this.deps.clock.now() + Math.max(0, delayMs);
    if (this.purgeTimer && at >= this.nextPurgeAt) {
      // Later than the beat: the beat would find it up to a whole beat late.
      this.armDue(at);
      return;
    }
    this.purgeTimer?.();
    this.nextPurgeAt = at;
    this.purgeTimer = this.deps.scheduler.setTimeout(() => {
      this.purgeTimer = null;
      this.nextPurgeAt = Infinity;
      this.host.runQueued('purge', async () => {
        await this.purgeAllDue();
      });
      this.schedulePurge(this.deps.purgeIntervalMs ?? 30_000);
    }, at - this.deps.clock.now());
  }

  /**
   * A purge at `at`, the earliest actual expiry that the beat is not already
   * going to reach in time. Re-armed after each purge for the next expiry.
   */
  private armDue(at: number): void {
    if (this.dueTimer && at >= this.dueAt) return;
    this.dueTimer?.();
    this.dueAt = at;
    this.dueTimer = this.deps.scheduler.setTimeout(
      () => {
        this.dueTimer = null;
        this.dueAt = Infinity;
        this.host.runQueued('purge', async () => {
          await this.purgeAllDue();
        });
      },
      Math.max(0, at - this.deps.clock.now()),
    );
  }

  /** Purges at `at` (epoch ms) a message whose timer was set outside this service (one just sent). */
  noteExpiry(at: number): void {
    this.schedulePurge(at - this.deps.clock.now());
  }

  /** Purges every due message, a batch at a time with a yield between batches. */
  private async purgeAllDue(): Promise<void> {
    const epoch = this.stopped;
    while ((await this.purgeExpired()) === BATCH) {
      await new Promise<void>((resolve) => {
        this.deps.scheduler.setTimeout(resolve, 0);
      });
      if (epoch !== this.stopped) return;
    }
  }

  /**
   * Deletes disappearing messages whose time is up, locally and in the UI. One message at a
   * time: a message whose delete fails is left for the next beat and does not stop the others,
   * and the ones purged are always remembered. Resolves with how many were purged.
   */
  async purgeExpired(): Promise<number> {
    const { repository, clock } = this.deps;
    const selfId = this.selfId();
    const epoch = this.stopped;
    const expired = await repository.expired(clock.now(), BATCH);
    const purged: Message[] = [];
    for (const m of expired) {
      // Stopped meanwhile (a sign-out, a switched account): nothing more is purged here.
      if (epoch !== this.stopped) break;
      try {
        await repository.delete(m.id);
        // Gone from the repository: remembered for good even if the rest of the removal fails.
        purged.push(m);
        await this.removeLocal(m, selfId);
        this.host.announceRemoved(m);
      } catch (error) {
        this.onError(error, 'purging an expired message failed');
      }
    }
    try {
      this.deps.deleted?.addExpired(purged.map((m) => m.id));
    } catch (error) {
      this.onError(error, 'remembering purged messages failed');
    }
    if (epoch === this.stopped) await this.armForNextExpiry(epoch);
    return purged.length;
  }

  /** After a purge: the next message to go gets its own purge, at its time. */
  private async armForNextExpiry(epoch: number): Promise<void> {
    if (!this.host.isConnected()) return;
    const generation = this.host.generation();
    const next = await this.deps.repository.nextExpiry();
    // A past-due one that could not be purged is left to the beat (no busy loop).
    if (next === undefined || next <= this.deps.clock.now()) return;
    if (generation !== this.host.generation() || !this.host.isConnected()) return;
    if (epoch !== this.stopped) return;
    this.armDue(next);
  }

  /**
   * A message already deleted from the repository leaves the rest of the
   * app: tombstoned, out of the window, out of the unread count, and off the
   * sidebar preview if it was that.
   */
  private async removeLocal(message: Message, selfId: string | undefined): Promise<void> {
    const { repository, stores } = this.deps;
    this.rememberPurged(message.id);
    this.deps.releaseAttachments?.([message]);
    stores.messages.getState().remove(message.conversationId, message.id);
    if (selfId) stores.conversations.getState().applyRemoval(message, selfId);
    await refreshPreviewAfterRemoval(
      stores.conversations,
      repository,
      message.conversationId,
      message,
    );
  }

  private selfId(): string | undefined {
    return this.deps.stores.session.getState().self?.id;
  }

  /** Recover a server-committed read whose local write was interrupted. */
  async recoverHistoryTimers(): Promise<void> {
    const { backend, repository, stores, clock } = this.deps;
    if (!backend.capabilities.features.has('historyArchive')) return;
    const generation = this.host.generation();
    const pending = await repository.pendingHistoryTimers();
    for (let start = 0; start < pending.length; start += BATCH) {
      if (generation !== this.host.generation()) return;
      const batch = pending.slice(start, start + BATCH);
      const selected = new Map(batch.map((message) => [message.id, message]));
      const states = await backend.getHistoryReadState(
        batch.flatMap((message) =>
          message.historyCursor ? [{ id: message.id, cursor: message.historyCursor }] : [],
        ),
      );
      if (generation !== this.host.generation()) return;
      if (
        states.length !== selected.size ||
        new Set(states.map((state) => state.id)).size !== states.length
      )
        throw new Error('History recovery omitted or duplicated a message');
      for (const state of states) {
        const message = selected.get(state.id);
        if (!message) throw new Error('History recovery returned an unknown message');
        if (
          state.expiresAt !== undefined &&
          (!Number.isSafeInteger(state.expiresAt) || state.expiresAt <= 0)
        )
          throw new Error('History recovery returned an invalid deadline');
        if (
          state.unavailable ||
          (state.expiresAt !== undefined && state.expiresAt <= clock.now())
        ) {
          await repository.delete(state.id);
          if (generation !== this.host.generation()) return;
          await this.removeLocal(message, this.selfId());
        } else if (state.expiresAt !== undefined) {
          const expiresAt = state.expiresAt;
          const updated = await repository.update(state.id, (current) => {
            if (current.historyCursor !== message.historyCursor) return current;
            const next = {
              ...current,
              expiresAt: Math.min(current.expiresAt ?? expiresAt, expiresAt),
            };
            delete next.expiresAfterReadMs;
            return next;
          });
          if (generation !== this.host.generation()) return;
          if (updated)
            stores.messages.getState().update(message.conversationId, state.id, () => updated);
        }
      }
    }
  }

  /** Start pending imported timers only for messages the UI reports as visible. */
  async readHistoryMessages(
    conversationId: ConversationId,
    ids: readonly MessageId[],
  ): Promise<void> {
    const { backend, repository, stores, clock } = this.deps;
    if (!backend.capabilities.features.has('historyArchive')) return;
    const generation = this.host.generation();
    const claimed = [...new Set(ids)].filter((id) => !this.readingHistory.has(id));
    for (const id of claimed) this.readingHistory.add(id);
    try {
      const selected = new Map<MessageId, Message>();
      for (const id of claimed) {
        const message = await repository.get(id);
        if (generation !== this.host.generation()) return;
        if (
          message?.conversationId === conversationId &&
          message.historyCursor &&
          message.expiresAfterReadMs &&
          !message.deleted &&
          message.expiresAt === undefined
        )
          selected.set(id, message);
      }
      if (!selected.size) return;
      const states = await backend.readHistory(
        [...selected.values()].flatMap((message) =>
          message.historyCursor ? [{ id: message.id, cursor: message.historyCursor }] : [],
        ),
      );
      if (generation !== this.host.generation()) return;
      for (const state of states) {
        const original = selected.get(state.id);
        if (!original) continue;
        if (
          state.expiresAt !== undefined &&
          (!Number.isSafeInteger(state.expiresAt) || state.expiresAt <= 0)
        )
          throw new Error('History timer response has an invalid deadline');
        const current = await repository.get(state.id);
        if (generation !== this.host.generation()) return;
        if (!current || current.historyCursor !== original.historyCursor) continue;
        if (
          state.unavailable ||
          (state.expiresAt !== undefined && state.expiresAt <= clock.now())
        ) {
          await repository.delete(state.id);
          if (generation !== this.host.generation()) return;
          await this.removeLocal(current, this.selfId());
          continue;
        }
        const expiresAt = state.expiresAt;
        if (expiresAt === undefined || !Number.isSafeInteger(expiresAt) || expiresAt <= 0)
          throw new Error('History timer response has no valid deadline');
        const updated = await repository.update(state.id, (message) => {
          if (message.historyCursor !== original.historyCursor) return message;
          const next = {
            ...message,
            expiresAt: Math.min(message.expiresAt ?? expiresAt, expiresAt),
          };
          delete next.expiresAfterReadMs;
          return next;
        });
        if (generation !== this.host.generation()) return;
        if (updated) stores.messages.getState().update(conversationId, state.id, () => updated);
        this.schedulePurge(expiresAt - clock.now());
      }
    } catch (error) {
      if (generation === this.host.generation())
        this.onError(error, 'starting history expiration failed');
    } finally {
      for (const id of claimed) this.readingHistory.delete(id);
    }
  }
}
