/**
 * Attachments on optimistic sends: the local preview (an object URL from the
 * composer) is shown until the transport returns its own URL, and released
 * once nothing shows it any more.
 */
import type { OutgoingAttachment, OutgoingLinkPreview } from '@/core/backend';
import type { Attachment, LinkPreview, Message } from '@/core/domain';

/** What a send was handed that may carry local preview URLs. */
interface PreviewOwner {
  attachments?: readonly Pick<OutgoingAttachment, 'previewUrl'>[] | undefined;
  preview?: { image?: { previewUrl?: string | undefined } | undefined } | undefined;
}

/**
 * Releases the object URLs a send was handed (its attachments' and its link preview picture's)
 * once the send will never show them: refused, failed to stage, abandoned or discarded. The send
 * service owns them from the moment `send` is called; each is released once.
 */
export function releasePreviewUrls(...owners: readonly (PreviewOwner | undefined)[]): void {
  if (typeof URL.revokeObjectURL !== 'function') return;
  const urls = new Set<string>();
  for (const owner of owners) {
    for (const a of owner?.attachments ?? []) if (a.previewUrl) urls.add(a.previewUrl);
    const image = owner?.preview?.image?.previewUrl;
    if (image) urls.add(image);
  }
  for (const url of urls) if (url.startsWith('blob:')) URL.revokeObjectURL(url);
}

/**
 * The message as shown this session: the stored copy never holds a local `blob:` URL, so the
 * ones this device made for the send go back onto what is shown (same attachment, same place).
 */
export function withSessionUrls(stored: Message, sent: Message | undefined): Message {
  if (!sent) return stored;
  const give = (a: Attachment, from: Attachment | undefined): Attachment =>
    a.url === undefined && from?.url?.startsWith('blob:') && from.id === a.id
      ? { ...a, url: from.url }
      : a;
  const attachments = stored.attachments.map((a, i) => give(a, sent.attachments[i]));
  const image = stored.previews?.[0]?.image;
  const sentImage = sent.previews?.[0]?.image;
  const preview = stored.previews?.[0];
  return {
    ...stored,
    attachments,
    ...(preview && image
      ? {
          previews: [
            { ...preview, image: give(image, sentImage) },
            ...(stored.previews ?? []).slice(1),
          ],
        }
      : {}),
  };
}

/** The optimistic copy of an outgoing attachment: shows the local preview until the transport has a URL. */
export function localAttachment(a: OutgoingAttachment, id: string): Attachment {
  return {
    id,
    contentType: a.contentType,
    fileName: a.fileName,
    size: a.data.size,
    ...(a.voiceNote ? { voiceNote: true } : {}),
    ...(a.previewUrl !== undefined ? { url: a.previewUrl } : {}),
    ...(a.width !== undefined ? { width: a.width } : {}),
    ...(a.height !== undefined ? { height: a.height } : {}),
  };
}

/**
 * Acknowledged attachments, keeping the local preview URL (and size) for any
 * the transport returned without one — otherwise our own photo would turn
 * into "not available" the moment it's sent. A preview superseded by a real
 * URL is an object URL nobody needs any more, so it is released.
 */
export function withLocalUrls(
  acknowledged: readonly Attachment[] | undefined,
  pending: readonly Attachment[] | undefined,
): Attachment[] {
  if (!acknowledged) return [...(pending ?? [])];
  // A pending file the transport has no answer for is shown nowhere any more.
  for (const extra of pending?.slice(acknowledged.length) ?? []) {
    if (extra.url?.startsWith('blob:')) revokeLater(extra.url);
  }
  return acknowledged.map((a, i) => {
    const local = pending?.[i];
    if (!local) return a;
    if (a.url !== undefined) {
      if (local.url?.startsWith('blob:') && local.url !== a.url) revokeLater(local.url);
      return { ...pickSize(local), ...a };
    }
    return { ...pickSize(local), ...a, ...(local.url !== undefined ? { url: local.url } : {}) };
  });
}

/** The image types a webview shows as sent, so a kept original can be opened in the viewer. */
const KEPT_IMAGE_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
  'image/bmp',
]);

/**
 * Marks the sent images whose full-quality original is kept (and returns the
 * bytes to keep), so the viewer can show them as sent instead of the preview.
 * Only for what the transport acknowledged (its attachments carry the ids the
 * copies are stored under): images a webview can display, and any file that
 * came back with no URL of its own (voice notes, videos, other files, images
 * a webview can't decode), whose only copy is this one.
 */
export function keepOriginals(
  attachments: readonly Attachment[],
  sent: readonly OutgoingAttachment[],
  acknowledged: boolean,
): { attachments: Attachment[]; media: { id: string; data: Blob }[] } {
  const media: { id: string; data: Blob }[] = [];
  const out = attachments.map((a, i) => {
    const file = sent[i];
    const type = file?.contentType.split(';', 1)[0]?.trim().toLowerCase() ?? '';
    // The transport can't give our own file back (signal-cli has no id for it), so with no URL of
    // its own the bytes are kept: the file opens again after a restart.
    const hasOwnUrl = a.url !== undefined && !a.url.startsWith('blob:');
    if (!acknowledged || !file || file.data.size === 0) return a;
    if (!KEPT_IMAGE_TYPES.has(type) && hasOwnUrl) return a;
    media.push({ id: a.id, data: file.data });
    return { ...a, original: true };
  });
  return { attachments: out, media };
}

/** The optimistic copy of an outgoing link preview: shows the local image preview, if any. */
export function localPreview(p: OutgoingLinkPreview, nonce: string): LinkPreview {
  const preview: LinkPreview = { url: p.url };
  if (p.title) preview.title = p.title;
  if (p.description) preview.description = p.description;
  const image = p.image;
  if (image) {
    preview.image = {
      id: `${nonce}-preview`,
      contentType: image.contentType,
      size: image.data.size,
      ...(image.previewUrl !== undefined ? { url: image.previewUrl } : {}),
      ...(image.width !== undefined ? { width: image.width } : {}),
      ...(image.height !== undefined ? { height: image.height } : {}),
    };
  }
  return preview;
}

/**
 * Merges the sent preview's final image (a stable `data:` URL — see
 * `encodeOutgoingPreview`) with the optimistic one's local object URL,
 * exactly like `withLocalUrls` for regular attachments.
 */
export function finalPreview(
  acknowledged: LinkPreview | undefined,
  pending: LinkPreview | undefined,
): LinkPreview | undefined {
  if (!acknowledged) return pending;
  if (!acknowledged.image) return acknowledged;
  const [image] = withLocalUrls([acknowledged.image], pending?.image ? [pending.image] : []);
  return { ...acknowledged, ...(image ? { image } : {}) };
}

function pickSize(a: Attachment): Partial<Attachment> {
  return {
    ...(a.width !== undefined ? { width: a.width } : {}),
    ...(a.height !== undefined ? { height: a.height } : {}),
  };
}

/** Rows still showing the old URL re-render on the next frame; release it after that. */
function revokeLater(url: string): void {
  if (typeof URL.revokeObjectURL !== 'function') return;
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 5_000);
}
