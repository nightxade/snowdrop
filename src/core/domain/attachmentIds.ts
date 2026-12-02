import type { Attachment, Message } from './types';

/**
 * Every attachment a message holds, as the ids the backend knows them by: its attachments, the
 * images of its link previews, the images of its custom emoji, a sticker's backup copy, and the
 * files nothing shows (a quote's thumbnails and shared contacts' avatars). Duplicates are listed
 * once.
 */
export function attachmentIdsOf(
  message: Pick<
    Message,
    'attachments' | 'previews' | 'customEmoji' | 'sticker' | 'unshownAttachmentIds'
  >,
): string[] {
  const all: (Attachment | undefined)[] = [
    ...message.attachments,
    ...(message.previews ?? []).map((p) => p.image),
    ...(message.customEmoji ?? []).map((e) => e.attachment),
    message.sticker?.backupAttachment,
  ];
  const ids = all.flatMap((a) => (a && a.id !== '' ? [a.id] : []));
  for (const id of message.unshownAttachmentIds ?? []) if (id !== '') ids.push(id);
  return [...new Set(ids)];
}

/** The longest attachment id the desktop shell lets through (`rpc_guard.rs`). */
const MAX_ATTACHMENT_ID_BYTES = 512;

/**
 * Whether an id may be sent to `deleteAttachments`: the desktop shell's own rule for a plain id
 * (`is_plain_attachment_id` in `rpc_guard.rs`), kept the same so one id the shell would refuse
 * never takes its whole request down. Non-empty, at most 512 UTF-8 bytes, no `..`, no `/` or
 * `\`, no control character.
 */
export function isDeletableAttachmentId(id: string): boolean {
  if (id === '' || id.includes('..')) return false;
  if (new TextEncoder().encode(id).length > MAX_ATTACHMENT_ID_BYTES) return false;
  for (let i = 0; i < id.length; i++) {
    const c = id.charCodeAt(i);
    if (c === 0x2f || c === 0x5c || c <= 0x1f || (c >= 0x7f && c <= 0x9f)) return false;
  }
  return true;
}
