/**
 * Attachment bytes ⇄ the daemon.
 *
 * signal-cli downloads attachments to its data dir and exposes them only via
 * the `getAttachment` RPC (base64 in JSON), so there is no URL we could put
 * straight into `<img src>`. We therefore resolve lazily — only when the UI
 * actually shows an attachment — into a `blob:` URL, deduplicate concurrent
 * requests, and keep a small LRU so scrolling back and forth doesn't
 * re-download or leak object URLs.
 */
import { createLogger, ignored } from '@/core/lib';
import { MAX_ATTACHMENT_BYTES, type Attachment, type LinkPreview } from '@/core/domain';
import type { OutgoingAttachment, OutgoingLinkPreview } from '../types';
import { SignalCliError } from './errors';
import { toDataUri } from './params';
import type { JsonRpcClient, RpcParams } from './rpc';
import { wireAttachmentData } from './wire';

/** Decodes base64 from the daemon; malformed data is an `invalid-response` error, not a raw DOMException. */
export function base64ToBytes(base64: string): Uint8Array<ArrayBuffer> {
  let binary: string;
  try {
    binary = atob(base64);
  } catch (cause) {
    throw new SignalCliError('invalid-response', 'The attachment data is not valid base64', {
      cause,
    });
  }
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

export function bytesToBase64(bytes: Uint8Array): string {
  // Chunked: String.fromCharCode(...hugeArray) overflows the call stack.
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/**
 * Media types we let the browser interpret. The content type of an incoming
 * attachment is chosen by the *sender*; labelling a blob `text/html` or
 * `image/svg+xml` would make it scriptable if it were ever navigated to or
 * framed. Everything else is served as opaque bytes.
 */
const SAFE_MEDIA_TYPES = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
  'image/avif',
  'image/bmp',
  'image/heic',
  'image/heif',
  'video/mp4',
  'video/webm',
  'video/quicktime',
  'video/3gpp',
  'audio/mpeg',
  'audio/mp4',
  'audio/aac',
  'audio/ogg',
  'audio/opus',
  'audio/webm',
  'audio/wav',
  'audio/x-wav',
  'audio/flac',
  'audio/amr',
]);

export function safeMediaType(contentType: string): string {
  const type = contentType.split(';', 1)[0]?.trim().toLowerCase() ?? '';
  return SAFE_MEDIA_TYPES.has(type) ? type : 'application/octet-stream';
}

/** What `AttachmentResolver.resolveSticker` needs to identify and fetch one. */
export interface StickerRef {
  packId: string;
  stickerId: number;
}

/** Cache/in-flight key for a sticker — its own namespace, never collides with an attachment id. */
export function stickerCacheId(sticker: StickerRef): string {
  return `sticker:${sticker.packId}:${sticker.stickerId}`;
}

/**
 * Signal stickers are WebP (static or animated) or, for some older/legacy
 * packs, APNG; `getSticker` hands back raw bytes with no content type of
 * its own (unlike `getAttachment`, there's no sender-chosen label to
 * mistrust here — just nothing). Sniffed from the file's own magic bytes
 * rather than assumed, so a blob never gets labelled as something it isn't;
 * anything unrecognised falls back to WebP, by far the common case, rather
 * than the opaque `application/octet-stream` an ordinary attachment would
 * get (stickers have no filename/download affordance to fall back to).
 */
export function sniffStickerMediaType(bytes: Uint8Array): string {
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return 'image/webp'; // "RIFF"…"WEBP"
  }
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47
  ) {
    return 'image/png'; // also covers APNG, a PNG extension
  }
  return 'image/webp';
}

export { MAX_ATTACHMENT_BYTES };
/** Shortest edge limit of the preview we keep for our own sent images, in pixels. */
export const THUMBNAIL_MAX_EDGE = 512;
/**
 * The longest edge, in CSS pixels, a photo is shown at in the timeline (what
 * `fitMedia` in the chat UI fits it into). The preview has to have this many
 * device pixels per CSS pixel to look sharp on a high-density screen.
 */
const SHOWN_MAX_EDGE_CSS = 400;
/** Past this the preview stops being a preview (it is persisted with the message). */
const THUMBNAIL_CEILING = 1600;

/** The preview's longest edge for a screen of this pixel density: sharp, but never huge. */
export function thumbnailEdge(pixelRatio: number): number {
  const ratio = Number.isFinite(pixelRatio) && pixelRatio > 0 ? pixelRatio : 1;
  return Math.min(
    THUMBNAIL_CEILING,
    Math.max(THUMBNAIL_MAX_EDGE, Math.ceil(SHOWN_MAX_EDGE_CSS * ratio)),
  );
}

export interface Thumbnail {
  /** `data:` URL of a small re-encoded preview. */
  url: string;
  /** Dimensions of the *original* image. */
  width: number;
  height: number;
}

export type Thumbnailer = (image: Blob) => Promise<Thumbnail | undefined>;

/**
 * Default thumbnailer: decodes with `createImageBitmap` and re-encodes a
 * WebP preview sized for this screen's pixel density (`thumbnailEdge`; JPEG
 * where WebP encoding is unavailable). The full-size original is kept apart
 * (see `Attachment.original`). Returns undefined
 * where the APIs don't exist (tests, old browsers) — the attachment is then
 * shown as a file card.
 */
export const canvasThumbnailer: Thumbnailer = async (image) => {
  if (typeof createImageBitmap !== 'function' || typeof OffscreenCanvas !== 'function') {
    return undefined;
  }
  const bitmap = await createImageBitmap(image);
  try {
    const edge = thumbnailEdge(globalThis.devicePixelRatio);
    const scale = Math.min(1, edge / Math.max(bitmap.width, bitmap.height));
    const w = Math.max(1, Math.round(bitmap.width * scale));
    const h = Math.max(1, Math.round(bitmap.height * scale));
    const canvas = new OffscreenCanvas(w, h);
    const context = canvas.getContext('2d');
    if (!context) return undefined;
    context.drawImage(bitmap, 0, 0, w, h);
    let blob = await canvas.convertToBlob({ type: 'image/webp', quality: 0.8 });
    if (blob.type !== 'image/webp')
      blob = await canvas.convertToBlob({ type: 'image/jpeg', quality: 0.8 });
    const type = blob.type === 'image/webp' ? 'image/webp' : 'image/jpeg';
    const base64 = bytesToBase64(new Uint8Array(await blob.arrayBuffer()));
    return { url: `data:${type};base64,${base64}`, width: bitmap.width, height: bitmap.height };
  } finally {
    bitmap.close();
  }
};

/**
 * Where a file waits on its way to signal-cli when it goes by path (the desktop app,
 * src-tauri/src/attachment_scratch.rs): `stage` writes it and answers its path, `remove` deletes it again once
 * the send has answered. Core knows nothing of how.
 */
export interface AttachmentStager {
  stage(data: Blob, fileName: string): Promise<string>;
  remove(path: string): Promise<void>;
}

/** How one send routes its files: by path (`stager`), or inline as data URIs, and what it must clean up. */
export interface OutgoingRoute {
  stager?: AttachmentStager;
  /** Paths staged so far; the caller removes them when the send is over, however it ended. */
  staged?: string[];
  /** The daemon takes a request line long enough for any file we accept (`largeRequests`). */
  longLines?: boolean;
}

/**
 * Past this a file goes by path where it can (about 11 MB of base64 is already a heavy JSON line, and a path
 * needs no copy in memory).
 */
export const STAGE_FROM_BYTES = 8 * 1024 * 1024;

/**
 * The largest file sent inline as a data URI to a daemon without `largeRequests`: its base64 (4/3 of this, about
 * 18.7 million characters) has to stay under the 20,000,000 characters a signal-cli JSON string may have, with
 * room for the rest of the line.
 */
export const MAX_INLINE_BYTES = 14_000_000;

const log = createLogger('attachments');

export interface EncodedAttachment {
  /** What signal-cli's `attachment` param gets. */
  param: string;
  /** Our local record of the sent file (no daemon id: nothing echoes it back). */
  attachment: Attachment;
}

/**
 * Encodes a picked file for `send`. The local record keeps only a preview
 * for images (persisted with the message): full `data:` URLs would bloat the
 * message rows and memory. The original is stored apart, by the send service,
 * once the send is acknowledged.
 */
export async function encodeOutgoing(
  file: OutgoingAttachment,
  id: string,
  thumbnailer: Thumbnailer = canvasThumbnailer,
  route: OutgoingRoute = {},
): Promise<EncodedAttachment> {
  if (file.data.size === 0) throw new SignalCliError('user', `"${file.fileName}" is empty.`);
  if (file.data.size > MAX_ATTACHMENT_BYTES) {
    throw new SignalCliError('user', `"${file.fileName}" is larger than 100 MB.`);
  }
  let param: string | undefined;
  if (route.stager && file.data.size > STAGE_FROM_BYTES) {
    try {
      param = await route.stager.stage(file.data, file.fileName);
      route.staged?.push(param);
    } catch (error) {
      // No folder to stage in (or it failed): the file goes inline, if it is small enough for that.
      log.warn('a big file could not be staged; sending it inline', error);
    }
  }
  if (param === undefined && !route.longLines && file.data.size > MAX_INLINE_BYTES) {
    throw new SignalCliError(
      'user',
      `"${file.fileName}" is too large to send from the browser (over ${MAX_INLINE_BYTES / 1_000_000} MB). The desktop app sends files of up to 100 MB.`,
    );
  }
  param ??= toDataUri(
    file.contentType,
    file.fileName,
    bytesToBase64(new Uint8Array(await file.data.arrayBuffer())),
  );
  const attachment: Attachment = {
    id,
    contentType: file.contentType || 'application/octet-stream',
    fileName: file.fileName,
    size: file.data.size,
  };
  if (file.voiceNote) attachment.voiceNote = true;
  if (safeMediaType(file.contentType).startsWith('image/')) {
    const thumb = await thumbnailer(file.data).catch(
      ignored('a thumbnail is optional; the attachment goes out without one'),
    );
    if (thumb) {
      // A GIF's preview would be one still frame: it has none, so it is shown from the kept
      // original (animated), as a received one is.
      if (safeMediaType(file.contentType) !== 'image/gif') attachment.url = thumb.url;
      attachment.width = thumb.width;
      attachment.height = thumb.height;
    }
  }
  return { param, attachment };
}

export interface EncodedPreview {
  /** `{ previewUrl, previewTitle, previewDescription?, previewImage? }` material. */
  param: { url: string; title: string; description?: string; image?: string };
  /** Our local record, for the optimistic message and the sent-message echo. */
  preview: LinkPreview;
}

/** Caps the preview image like any other attachment, well under signal-cli's own limit. */
export const MAX_PREVIEW_IMAGE_BYTES = 2 * 1024 * 1024;

/**
 * Encodes a composer-fetched preview for `send`/`edit`. The image (when
 * present) rides the same data-URI path as a regular attachment.
 */
export async function encodeOutgoingPreview(
  input: OutgoingLinkPreview,
  id: string,
): Promise<EncodedPreview> {
  const preview: LinkPreview = { url: input.url };
  if (input.title) preview.title = input.title;
  if (input.description) preview.description = input.description;
  const param: EncodedPreview['param'] = { url: input.url, title: input.title || input.url };
  if (input.description) param.description = input.description;

  const image = input.image;
  if (image && image.data.size > 0 && image.data.size <= MAX_PREVIEW_IMAGE_BYTES) {
    const bytes = new Uint8Array(await image.data.arrayBuffer());
    const base64 = bytesToBase64(bytes);
    param.image = toDataUri(image.contentType, 'preview', base64);
    const attachment: Attachment = {
      id,
      contentType: image.contentType || 'application/octet-stream',
      size: bytes.length,
      url: `data:${safeMediaType(image.contentType)};base64,${base64}`,
    };
    if (image.width !== undefined) attachment.width = image.width;
    if (image.height !== undefined) attachment.height = image.height;
    preview.image = attachment;
  }
  return { param, preview };
}

export interface AttachmentResolverOptions {
  rpc: JsonRpcClient;
  /** Object URLs kept alive at once; the oldest unreferenced ones are revoked beyond this. */
  maxEntries?: number;
  /** Refuse to pull files larger than this through JSON (base64 inflates by a third). */
  maxBytes?: number;
  /**
   * Total decoded bytes kept across every cached entry; the oldest
   * unreferenced ones are revoked beyond this, the same as `maxEntries` but
   * sized for what's actually held in memory rather than entry count alone
   * (a photo and a 100 MB video both count as "one entry"). Defaults to
   * 64 MB — big enough that scrolling back through recently-seen photos is
   * still usually a cache hit (a screenful of them runs a few MB each), small
   * enough that it doesn't by itself explain the kind of WebKitWebProcess
   * growth an uncapped 200-entry cache can cause. A single retained entry
   * (see `retain`) may push the live total above this; it's a target for
   * what's otherwise idle, not a hard ceiling.
   */
  maxCacheBytes?: number;
  createObjectUrl?: (blob: Blob) => string;
  revokeObjectUrl?: (url: string) => void;
}

interface CacheEntry {
  url: string;
  /** Decoded byte length of the blob behind `url` (`maxCacheBytes` accounting). */
  bytes: number;
}

/** The cache budget as shipped (D8): entries kept alive at once. */
export const DEFAULT_MAX_ENTRIES = 200;
/** The cache budget as shipped (D8): total decoded bytes kept across entries. */
export const DEFAULT_MAX_CACHE_BYTES = 64 * 1024 * 1024;

export class AttachmentResolver {
  private readonly cache = new Map<string, CacheEntry>();
  private readonly inFlight = new Map<string, Promise<string>>();
  /**
   * How many mounted components currently hold each id's URL (`retain`/
   * `release`, from `useAttachmentUrl` and anything else that keeps one
   * past a single render) — any id with a count above zero is skipped by
   * `evict()` no matter how far over budget the cache is.
   */
  private readonly refCounts = new Map<string, number>();
  /**
   * Entries `clear()` or a forced refresh took out of the cache while a component still held
   * their URL: not served to anyone new, revoked when the last holder of
   * their id releases it.
   */
  private readonly detached: { id: string; url: string }[] = [];
  private readonly maxEntries: number;
  private readonly maxBytes: number;
  private readonly maxCacheBytes: number;
  /** Sum of every cached entry's `bytes`; kept incrementally rather than summed on each evict(). */
  private cachedBytes = 0;
  private readonly createObjectUrl: (blob: Blob) => string;
  private readonly revokeObjectUrl: (url: string) => void;
  /** Bumped by clear() so late downloads from a previous session are discarded. */
  private generation = 0;

  constructor(private readonly options: AttachmentResolverOptions) {
    this.maxEntries = options.maxEntries ?? DEFAULT_MAX_ENTRIES;
    this.maxBytes = options.maxBytes ?? MAX_ATTACHMENT_BYTES;
    this.maxCacheBytes = options.maxCacheBytes ?? DEFAULT_MAX_CACHE_BYTES;
    this.createObjectUrl = options.createObjectUrl ?? ((blob) => URL.createObjectURL(blob));
    this.revokeObjectUrl =
      options.revokeObjectUrl ??
      ((url) => {
        URL.revokeObjectURL(url);
      });
  }

  /**
   * `scope` narrows the lookup (`recipient` or `groupId`), as getAttachment
   * allows. `forceRefresh` bypasses both the success cache and any in-flight
   * de-duplication, so a user-initiated retry can't just hand back the same
   * (possibly corrupt — see `onMediaError`) URL it already has: it always
   * starts a fresh download. The cached URL is not handed out again, and is
   * revoked once nothing shows it.
   */
  resolve(
    attachment: Attachment,
    scope: RpcParams = {},
    options: { forceRefresh?: boolean } = {},
  ): Promise<string> {
    if (attachment.url) return Promise.resolve(attachment.url);
    if (attachment.size !== undefined && attachment.size > this.maxBytes) {
      return Promise.reject(
        new SignalCliError(
          'too-large',
          'Attachment is too large to open here; open it on your phone.',
        ),
      );
    }
    return this.fetchCached(
      attachment.id,
      options.forceRefresh ?? false,
      () => this.download(attachment, scope),
      'Disconnected while downloading the attachment',
    );
  }

  /**
   * Same cache (entry/byte budget, retain/release) as `resolve`, keyed by a
   * synthetic id instead of an attachment id, for stickers (fetched through
   * `getSticker`, not `getAttachment` — see `stickerCacheId`). A sticker has
   * no advertised size to pre-check against `maxBytes`: they're small, and
   * the shared budget still bounds what's kept once downloaded.
   */
  resolveSticker(sticker: StickerRef, options: { forceRefresh?: boolean } = {}): Promise<string> {
    return this.fetchCached(
      stickerCacheId(sticker),
      options.forceRefresh ?? false,
      () => this.downloadSticker(sticker),
      'Disconnected while downloading the sticker',
    );
  }

  /**
   * Shared plumbing behind `resolve`/`resolveSticker`: cache lookup, in-
   * flight de-duplication, the download itself, and remembering the result
   * — everything that doesn't depend on *what* is being fetched.
   */
  private fetchCached(
    id: string,
    forceRefresh: boolean,
    download: () => Promise<{ url: string; bytes: number }>,
    abortedMessage: string,
  ): Promise<string> {
    if (!forceRefresh) {
      const cached = this.cache.get(id);
      if (cached) {
        // Refresh LRU position.
        this.cache.delete(id);
        this.cache.set(id, cached);
        return Promise.resolve(cached.url);
      }
      const pending = this.inFlight.get(id);
      if (pending) return pending;
    } else {
      const stale = this.cache.get(id);
      if (stale) {
        this.cache.delete(id);
        this.cachedBytes -= stale.bytes;
        this.retire(id, stale.url);
      }
    }
    const generation = this.generation;
    const promise = download()
      .then(({ url, bytes }) => {
        if (generation !== this.generation) {
          this.revokeObjectUrl(url);
          throw new SignalCliError('aborted', abortedMessage);
        }
        this.remember(id, url, bytes);
        return url;
      })
      .finally(() => {
        // clear() may have let a newer request for the same id start meanwhile.
        if (this.inFlight.get(id) === promise) this.inFlight.delete(id);
      });
    this.inFlight.set(id, promise);
    return promise;
  }

  /**
   * Marks `id`'s cached entry as in use by a mounted component (an `<img>`/
   * `<video>`/`<audio>` showing it, a lightbox holding it open, an in-flight
   * download someone is waiting on). Pairs with `release`; counted, so two
   * simultaneous viewers of the same attachment (a grid thumbnail and an
   * open lightbox) both need to release before it becomes evictable. Safe
   * to call for an id that isn't cached yet (the download may still be in
   * flight, or may never have started) — it just waits there for `remember`.
   */
  retain(id: string): void {
    this.refCounts.set(id, (this.refCounts.get(id) ?? 0) + 1);
  }

  /** Releases a previous `retain`; may make `id` eligible for eviction. */
  release(id: string): void {
    const count = this.refCounts.get(id) ?? 0;
    if (count <= 1) {
      this.refCounts.delete(id);
      this.revokeDetached(id);
    } else this.refCounts.set(id, count - 1);
    this.evict();
  }

  /**
   * Revokes every object URL (on disconnect/dispose) except those a mounted
   * component still holds (`retain`): that one stays alive, no longer cached,
   * until its holders release it.
   */
  clear(): void {
    this.generation++;
    for (const [id, entry] of this.cache) {
      this.retire(id, entry.url);
    }
    this.cache.clear();
    this.inFlight.clear();
    this.cachedBytes = 0;
  }

  /** Revokes a URL that left the cache, once nothing shows this id any more: a tile and the viewer may share it. */
  private retire(id: string, url: string): void {
    if ((this.refCounts.get(id) ?? 0) > 0) this.detached.push({ id, url });
    else this.revokeObjectUrl(url);
  }

  private revokeDetached(id: string): void {
    for (let i = this.detached.length - 1; i >= 0; i--) {
      const held = this.detached[i];
      if (held?.id !== id) continue;
      this.detached.splice(i, 1);
      this.revokeObjectUrl(held.url);
    }
  }

  /**
   * The attachment's bytes as a `Blob`, uncached and with no object URL —
   * for the few features that must inspect or re-store the file itself (a
   * delivered custom emoji being added to a collection), which can't fetch a
   * `blob:` URL under the app's CSP. `maxBytes` rejects a bigger file before
   * the RPC when its size is advertised, and after it otherwise.
   */
  async readBlob(
    attachment: Attachment,
    scope: RpcParams = {},
    maxBytes: number = this.maxBytes,
    signal?: AbortSignal,
  ): Promise<Blob> {
    const limit = Math.min(maxBytes, this.maxBytes);
    const tooLarge = () =>
      new SignalCliError(
        'too-large',
        'Attachment is too large to open here; open it on your phone.',
      );
    if (attachment.size !== undefined && attachment.size > limit) throw tooLarge();
    const blob = await this.downloadBlob(attachment, scope, signal);
    if (blob.size > limit) throw tooLarge();
    return blob;
  }

  private async downloadBlob(
    attachment: Attachment,
    scope: RpcParams,
    signal?: AbortSignal,
  ): Promise<Blob> {
    const { data } = await this.options.rpc.call(
      'getAttachment',
      { id: attachment.id, ...scope },
      wireAttachmentData,
      // Large files take a while to base64 through JSON.
      { timeoutMs: 120_000, ...(signal ? { signal } : {}) },
    );
    const bytes = base64ToBytes(data);
    // Never label the bytes with an unvetted, sender-chosen type (XSS).
    return new Blob([bytes], { type: safeMediaType(attachment.contentType) });
  }

  private async download(
    attachment: Attachment,
    scope: RpcParams,
  ): Promise<{ url: string; bytes: number }> {
    const blob = await this.downloadBlob(attachment, scope);
    return { url: this.createObjectUrl(blob), bytes: blob.size };
  }

  private async downloadSticker(sticker: StickerRef): Promise<{ url: string; bytes: number }> {
    const { data } = await this.options.rpc.call(
      'getSticker',
      { packId: sticker.packId, stickerId: sticker.stickerId },
      wireAttachmentData,
      { timeoutMs: 120_000 },
    );
    const bytes = base64ToBytes(data);
    // getSticker's response carries no content type (unlike getAttachment's
    // sender-chosen one): sniffed from the bytes themselves, which is no
    // less safe than trusting a label — see `sniffStickerMediaType`.
    const blob = new Blob([bytes], { type: sniffStickerMediaType(bytes) });
    return { url: this.createObjectUrl(blob), bytes: blob.size };
  }

  private remember(id: string, url: string, bytes: number): void {
    // An overlapping download (a forced refresh) already cached this id: that entry is replaced.
    const replaced = this.cache.get(id);
    if (replaced) {
      this.cache.delete(id);
      this.cachedBytes -= replaced.bytes;
      this.retire(id, replaced.url);
    }
    this.cache.set(id, { url, bytes });
    this.cachedBytes += bytes;
    this.evict();
  }

  /**
   * Evicts entries beyond `maxEntries` or `maxCacheBytes`, oldest first,
   * skipping any id a mounted component still `retain`s — those are left in
   * place (and the cache left over budget) rather than revoked out from
   * under what's on screen. Map iteration is insertion order, and `resolve`
   * re-inserts on every cache hit, so "oldest" here is "least recently
   * resolved", i.e. LRU.
   */
  private evict(): void {
    for (const [id, entry] of this.cache) {
      if (this.cache.size <= this.maxEntries && this.cachedBytes <= this.maxCacheBytes) break;
      if ((this.refCounts.get(id) ?? 0) > 0) continue;
      this.cache.delete(id);
      this.cachedBytes -= entry.bytes;
      this.revokeObjectUrl(entry.url);
    }
  }
}
