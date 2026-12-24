import { AppError } from '@/core/lib';
import { MESSAGE_TOO_LONG } from '@/core/services';
/**
 * Sending forwarded messages: one ordinary send per message per chat, through
 * the same outbox and optimistic path as typing, so each one shows up in its
 * chat with its own pending / failed state and a Retry.
 */
import type { OutgoingAttachment, OutgoingLinkPreview } from '@/core/backend';
import {
  attachmentProblem,
  attachmentProblemMessage,
  type ConversationId,
  type StickerContent,
} from '@/core/domain';
import { createLogger } from '@/core/lib';
import { selectMessageRequestState } from '@/core/stores';
import { ensureDirectConversation } from '@/ui/features/conversation';
import type { AppServices } from '@/ui/hooks';
import { unavailableReason, type ForwardTarget } from './model';

const log = createLogger('ui');

/** A file ready to go out: its bytes are in hand. */
export interface ForwardFile {
  fileName: string;
  contentType: string;
  data: Blob;
  width?: number;
  height?: number;
  voiceNote?: boolean;
}

export interface ForwardLinkPreview {
  url: string;
  title: string;
  description?: string;
  image?: { contentType: string; data: Blob; width?: number; height?: number };
}

/** One message to forward, as it will be sent. */
export type ForwardItem = {
  /** Names the message across tries (a retry skips what already went); the position stands in if absent. */
  id?: string;
} & (
  | { kind: 'sticker'; sticker: StickerContent }
  | { kind: 'message'; text: string; files: ForwardFile[]; preview?: ForwardLinkPreview }
);

/** What identifies an item across tries. */
export const itemKey = (item: ForwardItem, index: number): string => item.id ?? `#${index}`;

/**
 * How one chat went. `delivered` names the items that are in it by now (all
 * of them when `ok`), so a retry can send just the rest; `sent` counts them.
 */
export type TargetResult =
  | { id: ConversationId; ok: true; sent: number; delivered: string[] }
  | {
      id: ConversationId;
      ok: false;
      reason: string;
      sent: number;
      delivered: string[];
      /** Nothing was tried: the chat is unavailable now (left, blocked, announcement-only). */
      skipped?: true;
      /**
       * The item whose send was refused: it waits in that chat as a failed message, with its own
       * Retry. Sending the item again from the dialog replaces it (`failedBefore`).
       */
      refused?: { key: string; nonce: string };
    };

/** A raster image or a voice note shows its own picture on the unsent message, as the composer's do. */
const showsLocalPreview = (file: ForwardFile): boolean =>
  file.voiceNote === true ||
  (file.contentType.startsWith('image/') && file.contentType !== 'image/svg+xml');

/** A fresh object URL for one send: SendService releases it once the transport has its own. */
const objectUrl = (blob: Blob): string | undefined =>
  typeof URL.createObjectURL === 'function' ? URL.createObjectURL(blob) : undefined;

function outgoingFile(file: ForwardFile): OutgoingAttachment {
  const previewUrl = showsLocalPreview(file) ? objectUrl(file.data) : undefined;
  return {
    fileName: file.fileName,
    contentType: file.contentType,
    data: file.data,
    ...(previewUrl ? { previewUrl } : {}),
    ...(file.voiceNote ? { voiceNote: true } : {}),
    ...(file.width !== undefined && file.height !== undefined
      ? { width: file.width, height: file.height }
      : {}),
  };
}

function outgoingPreview(preview: ForwardLinkPreview): OutgoingLinkPreview {
  const { image } = preview;
  const previewUrl = image ? objectUrl(image.data) : undefined;
  return {
    url: preview.url,
    title: preview.title,
    ...(preview.description ? { description: preview.description } : {}),
    ...(image
      ? {
          image: {
            contentType: image.contentType,
            data: image.data,
            ...(previewUrl ? { previewUrl } : {}),
            ...(image.width !== undefined ? { width: image.width } : {}),
            ...(image.height !== undefined ? { height: image.height } : {}),
          },
        }
      : {}),
  };
}

const fail = (
  id: ConversationId,
  reason: string,
  delivered: ReadonlySet<string>,
  refused?: { key: string; nonce: string },
): Extract<TargetResult, { ok: false }> => ({
  id,
  ok: false,
  reason,
  sent: delivered.size,
  delivered: [...delivered],
  ...(refused ? { refused } : {}),
});

/**
 * Sends `items`, in order, to one chat. A contact with no chat yet gets one
 * (nothing is opened); a message request is accepted first, which is what
 * writing to it does. Never rejects: a send that can't start says why.
 * `alreadySent` names items to skip (a retry after some went through); the
 * result counts them with the rest. An item counts as sent only once its send
 * went through: one the network refused stays in that chat as a failed message
 * (with Retry) and the chat is reported as not forwarded to. `failedBefore`
 * names, per item, the failed message an earlier try left, which sending the
 * item again replaces rather than duplicates.
 */
export async function forwardToTarget(
  app: AppServices,
  target: ForwardTarget,
  items: readonly ForwardItem[],
  alreadySent: ReadonlySet<string> = new Set(),
  failedBefore: ReadonlyMap<string, string> = new Map(),
): Promise<TargetResult> {
  const keys = items.map(itemKey);
  const delivered = new Set(keys.filter((k) => alreadySent.has(k)));
  try {
    let id = target.id;
    // A chat can become unavailable after it was picked (left, blocked, made announcement-only).
    const current = app.stores.conversations.getState().byId[id];
    const reason =
      current &&
      unavailableReason(
        current,
        app.stores.contacts.getState().byId,
        app.stores.session.getState().self?.id ?? null,
      );
    if (reason) return { ...fail(id, `${reason}.`, delivered), skipped: true };
    if (!target.view && !app.stores.conversations.getState().byId[id]) {
      if (!target.contact) return fail(id, "This chat isn't available.", delivered);
      id = ensureDirectConversation(app, target.contact);
    }
    if (selectMessageRequestState(app.stores, id) === 'request' && !(await app.requests.accept(id)))
      return fail(id, "Couldn't accept the message request.", delivered);
    for (const [index, item] of items.entries()) {
      const key = itemKey(item, index);
      if (delivered.has(key)) continue;
      // Sent messages only appear in a window anchored to the present.
      const window = app.stores.messages.getState().windows[id];
      if (window && !window.anchoredToPresent) await app.history.jumpToPresent(id);
      const earlier = failedBefore.get(key);
      if (earlier !== undefined) await app.send.discard(id, earlier);
      if (item.kind === 'sticker') {
        const nonce = await app.send.sendSticker({ conversationId: id, sticker: item.sticker });
        if (await app.send.hasFailed(nonce))
          return fail(id, "Couldn't send.", delivered, { key, nonce });
        delivered.add(key);
        continue;
      }
      for (const file of item.files) {
        const problem = attachmentProblem({ size: file.data.size, name: file.fileName });
        if (problem) return fail(id, attachmentProblemMessage(file.fileName, problem), delivered);
      }
      const nonce = await app.send.send({
        conversationId: id,
        text: item.text,
        mentionIds: [],
        attachments: item.files.map(outgoingFile),
        // The text is markdown made from the message, whatever the user's own markdown setting.
        format: 'markdown',
        ...(item.preview ? { preview: outgoingPreview(item.preview) } : {}),
      });
      if (nonce === null) return fail(id, 'There was nothing to send.', delivered);
      if (await app.send.hasFailed(nonce))
        return fail(id, "Couldn't send.", delivered, { key, nonce });
      delivered.add(key);
    }
    return { id, ok: true, sent: delivered.size, delivered: [...delivered] };
  } catch (error) {
    // Never what was in the message: only that it failed.
    log.warn('forwarding to a chat failed');
    const reason =
      error instanceof AppError && error.message === MESSAGE_TOO_LONG
        ? MESSAGE_TOO_LONG
        : "Couldn't send.";
    return fail(target.id, reason, delivered);
  }
}

/**
 * Sends to every target at once; each chat keeps the messages' order.
 * `progress` names the items each chat already has from an earlier try, and
 * `failedBefore` the failed messages that try left (item key to nonce).
 */
export function forwardToTargets(
  app: AppServices,
  targets: readonly ForwardTarget[],
  items: readonly ForwardItem[],
  progress: ReadonlyMap<ConversationId, ReadonlySet<string>> = new Map(),
  failedBefore: ReadonlyMap<ConversationId, ReadonlyMap<string, string>> = new Map(),
): Promise<TargetResult[]> {
  return Promise.all(
    targets.map((target) =>
      forwardToTarget(
        app,
        target,
        items,
        progress.get(target.id) ?? new Set<string>(),
        failedBefore.get(target.id) ?? new Map<string, string>(),
      ),
    ),
  );
}
