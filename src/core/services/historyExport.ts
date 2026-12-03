/**
 * Settings → Data & Storage: a JSON dump of everything stored locally, so
 * people can keep their history (signal-cli itself keeps none).
 */
import type {
  Attachment,
  ConversationId,
  LinkPreview,
  Message,
  Quote,
  QuotedAttachment,
  StickerContent,
} from '@/core/domain';
import type { MessageRepository } from '@/core/persistence';
import type { Stores } from '@/core/stores';

/** Attachments are listed, never embedded (no bytes, no URLs). */
export type ExportedAttachment = Pick<Attachment, 'contentType'> &
  Partial<Pick<Attachment, 'fileName' | 'size'>>;

/** A link preview keeps its text; the link itself is in the body, and the image is left out. */
export type ExportedPreview = Pick<LinkPreview, 'title' | 'description'>;

/** A sticker is named (pack and number), never its image or any URL. */
export type ExportedSticker = Pick<StickerContent, 'packId' | 'stickerId' | 'emoji'>;

export type ExportedQuote = Pick<Quote, 'authorId' | 'sentAt' | 'text' | 'ranges'> & {
  attachments?: QuotedAttachment[];
};

/**
 * What an export keeps: the conversation as it was said (who, when, what, reactions, edits,
 * polls). Built from this list of fields, never by spreading a message, so a field added to
 * `Message` later stays out until it is added here on purpose. Left out: anything holding bytes
 * or a URL (attachment ids and links, preview and sticker images, custom emoji images), and
 * Snowdrop's own bookkeeping (storage order, history position, send and retry state, receipts,
 * nonce, system-line buttons).
 */
export type ExportedMessage = Pick<
  Message,
  | 'id'
  | 'conversationId'
  | 'authorId'
  | 'sentAt'
  | 'receivedAt'
  | 'body'
  | 'ranges'
  | 'reactions'
  | 'edits'
  | 'editedAt'
  | 'deleted'
  | 'deletedBy'
  | 'status'
  | 'kind'
  | 'systemText'
  | 'pinned'
  | 'viewOnce'
  | 'poll'
> & {
  attachments: ExportedAttachment[];
  quote?: ExportedQuote;
  previews?: ExportedPreview[];
  sticker?: ExportedSticker;
};

export interface HistoryExport {
  format: 'snowdrop-history';
  version: 1;
  exportedAt: string;
  account: { id: string; name: string } | null;
  conversations: {
    id: ConversationId;
    kind: 'direct' | 'group';
    title: string;
    messages: ExportedMessage[];
  }[];
  contacts: { id: string; name: string; number?: string }[];
}

const PAGE = 500;

/**
 * Disappearing messages are left out: the sender chose for them not to last,
 * and a backup file would outlive the timer.
 */
export function toExportedMessage(message: Message): ExportedMessage | null {
  if (message.expiresAt !== undefined || message.expiresAfterReadMs !== undefined) return null;
  const { quote, sticker, previews } = message;
  return {
    id: message.id,
    conversationId: message.conversationId,
    authorId: message.authorId,
    sentAt: message.sentAt,
    receivedAt: message.receivedAt,
    body: message.body,
    ranges: message.ranges,
    reactions: message.reactions,
    status: message.status,
    kind: message.kind,
    attachments: message.attachments.map((a) => ({
      contentType: a.contentType,
      ...(a.fileName !== undefined ? { fileName: a.fileName } : {}),
      ...(a.size !== undefined ? { size: a.size } : {}),
    })),
    ...(message.edits !== undefined ? { edits: message.edits } : {}),
    ...(message.editedAt !== undefined ? { editedAt: message.editedAt } : {}),
    ...(message.deleted !== undefined ? { deleted: message.deleted } : {}),
    ...(message.deletedBy !== undefined ? { deletedBy: message.deletedBy } : {}),
    ...(message.systemText !== undefined ? { systemText: message.systemText } : {}),
    ...(message.pinned !== undefined ? { pinned: message.pinned } : {}),
    ...(message.viewOnce !== undefined ? { viewOnce: message.viewOnce } : {}),
    ...(message.poll !== undefined ? { poll: message.poll } : {}),
    ...(quote
      ? {
          quote: {
            authorId: quote.authorId,
            sentAt: quote.sentAt,
            text: quote.text,
            ...(quote.ranges ? { ranges: quote.ranges } : {}),
            ...(quote.attachments
              ? {
                  attachments: quote.attachments.map((a) => ({
                    contentType: a.contentType,
                    ...(a.fileName !== undefined ? { fileName: a.fileName } : {}),
                  })),
                }
              : {}),
          },
        }
      : {}),
    ...(previews
      ? {
          previews: previews.map((p) => ({
            ...(p.title !== undefined ? { title: p.title } : {}),
            ...(p.description !== undefined ? { description: p.description } : {}),
          })),
        }
      : {}),
    ...(sticker
      ? {
          sticker: {
            packId: sticker.packId,
            stickerId: sticker.stickerId,
            ...(sticker.emoji !== undefined ? { emoji: sticker.emoji } : {}),
          },
        }
      : {}),
  };
}

/** Pages each conversation's stored history from oldest to newest. */
export async function exportHistory(
  repository: Pick<MessageRepository, 'page'>,
  stores: Stores,
  now: Date = new Date(),
  onProgress?: (done: number, total: number) => void,
): Promise<HistoryExport> {
  const conversations = Object.values(stores.conversations.getState().byId);
  const out: HistoryExport['conversations'] = [];
  let done = 0;
  for (const c of conversations) {
    const messages: ExportedMessage[] = [];
    let before: number | undefined;
    for (;;) {
      const page = await repository.page(c.id, {
        limit: PAGE,
        ...(before === undefined ? {} : { before }),
      });
      if (page.length === 0) break;
      messages.unshift(
        ...page.map(toExportedMessage).filter((m): m is ExportedMessage => m !== null),
      );
      const first = page[0]?.seq;
      if (page.length < PAGE || first === undefined) break;
      before = first;
    }
    out.push({ id: c.id, kind: c.kind, title: c.title, messages });
    onProgress?.(++done, conversations.length);
  }
  const self = stores.session.getState().self;
  return {
    format: 'snowdrop-history',
    version: 1,
    exportedAt: now.toISOString(),
    account: self ? { id: self.id, name: self.name } : null,
    conversations: out,
    contacts: Object.values(stores.contacts.getState().byId).map((c) => ({
      id: c.id,
      name: c.name,
      ...(c.number ? { number: c.number } : {}),
    })),
  };
}
