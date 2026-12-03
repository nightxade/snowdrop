/**
 * What signal-cli keeps for the attachments of a message that left the app for good: the
 * downloaded file, the stored pointer (which holds the key) and any pending re-download request.
 * Once a message is gone for good (deleted for me, here or on another device, deleted for
 * everyone, expired, its chat deleted) nothing will ever show its attachments again, so the
 * backend is told to drop them (`ChatBackend.deleteAttachments`).
 *
 * A background step after the removal, like the delete sync: it never delays or undoes the
 * removal, and a failure is only reported (the error reporter, no toast). Ids a stored message
 * still shows are left alone, as two messages can name the same attachment (a forward that
 * reuses an upload). Without the `attachmentDelete` feature nothing is done and nothing is said.
 *
 * Robust against a bad id or a failing call: an id the desktop shell would refuse (it refuses a
 * whole request for one) is dropped and reported, never sent; one batch failing does not stop the
 * next; and ids that failed are tried again on the next release or on the next connect (`retry`),
 * a few times at most and for a bounded number of ids. A try counts only when signal-cli answered
 * with an error: while it cannot be reached (offline, restarting, not connected) nothing is spent.
 */
import { attachmentIdsOf, isDeletableAttachmentId, type Message } from '@/core/domain';
import type { ChatBackend } from '@/core/backend';
import { AppError, type ErrorKind } from '@/core/lib/errors';
import type { MessageRepository } from '@/core/persistence';
import { consoleReporter, type ErrorReporter } from './types';

export interface AttachmentCleanupDeps {
  backend: ChatBackend;
  repository: MessageRepository;
  onError?: ErrorReporter;
}

/** Ids per `deleteAttachments` call. */
const BATCH = 200;
/** Failed ids kept for another try; more are dropped (and reported). */
const MAX_RETRY_IDS = 2000;
/** How often one id is tried in all, before it is given up on. */
const MAX_ATTEMPTS = 3;

/** Failures where signal-cli gave no answer to the request: no try was spent. */
const UNANSWERED: ReadonlySet<ErrorKind> = new Set([
  'unreachable',
  'connection-lost',
  'timeout',
  'cancelled',
  'storage-locked',
  'aborted',
  'not-installed',
  'config',
  'no-account',
  'account-unavailable',
  'account-required',
  'vault-corrupt',
  'vault-blob-corrupt',
  'no-ram-dir',
]);

const wasAnswered = (error: unknown): boolean =>
  !(error instanceof AppError && UNANSWERED.has(error.kind));

export class AttachmentCleanup {
  private readonly onError: ErrorReporter;
  /** Operations run one after another, so two overlapping scans never race each other's results. */
  private tail: Promise<void> = Promise.resolve();
  /**
   * Ids released while a scan is queued or running: they join the next scan instead of each
   * starting their own (each scan reads every stored message), so a burst of expiries costs one.
   */
  private pending = new Set<string>();
  /** Ids whose removal failed, with how often each was tried, for the next release or connect. */
  private failed = new Map<string, number>();
  private queued = false;

  constructor(private readonly deps: AttachmentCleanupDeps) {
    this.onError = deps.onError ?? consoleReporter;
  }

  /**
   * Messages that left the app for good (already removed from storage, or their attachments
   * cleared). Returns at once; the work follows in the background.
   */
  release(messages: readonly Message[]): void {
    if (!this.deps.backend.capabilities.features.has('attachmentDelete')) return;
    const ids = messages.flatMap((m) => attachmentIdsOf(m));
    if (ids.length === 0) return;
    for (const id of ids) this.pending.add(id);
    this.schedule();
  }

  /** Tries again the ids an earlier run could not remove (on connect). */
  retry(): void {
    if (
      this.failed.size === 0 ||
      !this.deps.backend.capabilities.features.has('attachmentDelete')
    ) {
      return;
    }
    this.schedule();
  }

  private schedule(): void {
    if (this.queued) return;
    this.queued = true;
    this.tail = this.tail.then(() => {
      this.queued = false;
      const batch = new Set([...this.failed.keys(), ...this.pending]);
      this.pending = new Set();
      return this.run([...batch]);
    });
  }

  /** Resolves once everything released so far has been handled (tests). */
  idle(): Promise<void> {
    return this.tail;
  }

  private async run(ids: readonly string[]): Promise<void> {
    const usable = ids.filter(isDeletableAttachmentId);
    if (usable.length < ids.length) {
      // Never the ids themselves: they come from a sender's file names.
      this.onError(
        new Error(`${ids.length - usable.length} attachment ids cannot be removed`),
        'skipping attachment ids the shell would refuse',
      );
      for (const id of ids) if (!isDeletableAttachmentId(id)) this.failed.delete(id);
    }
    let free: string[];
    try {
      const inUse = await this.deps.repository.attachmentsInUse(new Set(usable));
      free = usable.filter((id) => !inUse.has(id));
    } catch (error) {
      this.onError(error, 'removing the attachments of deleted messages failed');
      // A storage failure, not an answer of signal-cli: no try is spent.
      this.requeue(usable, false);
      return;
    }
    const freeIds = new Set(free);
    for (const id of usable) if (!freeIds.has(id)) this.failed.delete(id);
    const lost: string[] = [];
    const unanswered: string[] = [];
    for (let i = 0; i < free.length; i += BATCH) {
      const batch = free.slice(i, i + BATCH);
      try {
        await this.deps.backend.deleteAttachments(batch);
        for (const id of batch) this.failed.delete(id);
      } catch (error) {
        this.onError(error, 'removing the attachments of deleted messages failed');
        (wasAnswered(error) ? lost : unanswered).push(...batch);
      }
    }
    this.requeue(lost, true);
    this.requeue(unanswered, false);
  }

  /** Remembers ids for another try, a bounded number of them and each a bounded number of times. */
  private requeue(ids: readonly string[], spend: boolean): void {
    let dropped = 0;
    for (const id of ids) {
      const attempts = (this.failed.get(id) ?? 0) + (spend ? 1 : 0);
      if (attempts >= MAX_ATTEMPTS) {
        this.failed.delete(id);
        dropped++;
      } else if (this.failed.has(id) || this.failed.size < MAX_RETRY_IDS) {
        this.failed.set(id, attempts);
      } else {
        dropped++;
      }
    }
    if (dropped > 0) {
      this.onError(
        new Error(`${dropped} attachment ids were given up on`),
        'attachments of deleted messages could not be removed',
      );
    }
  }
}
