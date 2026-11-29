import type { Attachment, Message } from './types';

/**
 * Every attachment a message shows, as the ids the backend knows them by: its attachments, the
 * images of its link previews, the images of its custom emoji and a sticker's backup copy.
 * (A quote names none: it keeps only a type and a file name.) Duplicates are listed once.
 */
export function attachmentIdsOf(
  message: Pick<Message, 'attachments' | 'previews' | 'customEmoji' | 'sticker'>,
): string[] {
  const all: (Attachment | undefined)[] = [
    ...message.attachments,
    ...(message.previews ?? []).map((p) => p.image),
    ...(message.customEmoji ?? []).map((e) => e.attachment),
    message.sticker?.backupAttachment,
  ];
  return [...new Set(all.flatMap((a) => (a && a.id !== '' ? [a.id] : [])))];
}
