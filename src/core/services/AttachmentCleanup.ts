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
 */
import { attachmentIdsOf, type Message } from '@/core/domain';
import type { ChatBackend } from '@/core/backend';
import type { MessageRepository } from '@/core/persistence';
import { consoleReporter, type ErrorReporter } from './types';

export interface AttachmentCleanupDeps {
  backend: ChatBackend;
  repository: MessageRepository;
  onError?: ErrorReporter;
}

/** Ids per `deleteAttachments` call. */
const BATCH = 200;

export class AttachmentCleanup {
  private readonly onError: ErrorReporter;
  /** Operations run one after another, so two overlapping scans never race each other's results. */
  private tail: Promise<void> = Promise.resolve();
  /**
   * Ids released while a scan is queued or running: they join the next scan instead of each
   * starting their own (each scan reads every stored message), so a burst of expiries costs one.
   */
  private pending = new Set<string>();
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
    if (this.queued) return;
    this.queued = true;
    this.tail = this.tail.then(() => {
      this.queued = false;
      const batch = [...this.pending];
      this.pending = new Set();
      return this.run(batch);
    });
  }

  /** Resolves once everything released so far has been handled (tests). */
  idle(): Promise<void> {
    return this.tail;
  }

  private async run(ids: readonly string[]): Promise<void> {
    try {
      const inUse = await this.deps.repository.attachmentsInUse(new Set(ids));
      const free = ids.filter((id) => !inUse.has(id));
      for (let i = 0; i < free.length; i += BATCH) {
        await this.deps.backend.deleteAttachments(free.slice(i, i + BATCH));
      }
    } catch (error) {
      this.onError(error, 'removing the attachments of deleted messages failed');
    }
  }
}
