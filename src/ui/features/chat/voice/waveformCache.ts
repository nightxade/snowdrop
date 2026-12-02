/**
 * Waveforms of voice notes, computed on this device when a note is shown (the
 * file is decoded off-screen) and remembered, so scrolling back doesn't decode
 * it again. A recording we just made seeds its own entry instead.
 */
import { waveformOf } from './waveform';

export interface WaveformInfo {
  /** Levels, 0..255 each. Empty when the clip is too long to be worth decoding. */
  levels: readonly number[];
  /** Seconds; absent when the clip's length could not be told without decoding it. */
  duration?: number | undefined;
}

/** Longer clips are not decoded (the audio stays playable; the bars stay flat). */
export const MAX_DECODE_SECONDS = 15 * 60;
/**
 * Largest file worth decoding: `MAX_DECODE_SECONDS` of 128 kbit/s audio, the
 * highest rate a voice note plausibly has (Signal's own are AAC at a quarter
 * of that, Snowdrop's recorder writes 96 kbit/s MP3). A file bigger than that
 * is either longer than the limit or not a voice note, so it is never decoded.
 */
export const MAX_DECODE_BYTES = (MAX_DECODE_SECONDS * 128_000) / 8;
/** How long the file may take to say its length before the waveform is given up. */
export const METADATA_TIMEOUT_MS = 3000;
const MAX_ENTRIES = 1000;
const MAX_PARALLEL = 3;

const cache = new Map<string, WaveformInfo>();
const pending = new Map<string, Promise<WaveformInfo>>();
const waiting: (() => void)[] = [];
let running = 0;

export function cachedWaveform(keys: readonly string[]): WaveformInfo | undefined {
  for (const key of keys) {
    const hit = cache.get(key);
    if (hit) return hit;
  }
  return undefined;
}

export function rememberWaveform(keys: readonly string[], info: WaveformInfo): void {
  for (const key of keys) {
    cache.delete(key);
    cache.set(key, info);
  }
  while (cache.size > MAX_ENTRIES) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
}

/** Forgets everything (tests; and nothing else needs to). */
export function clearWaveformCache(): void {
  cache.clear();
  pending.clear();
}

async function slot<T>(work: () => Promise<T>): Promise<T> {
  if (running >= MAX_PARALLEL) await new Promise<void>((resolve) => waiting.push(resolve));
  running++;
  try {
    return await work();
  } finally {
    running--;
    waiting.shift()?.();
  }
}

/**
 * The clip's length from its container header, read without decoding it;
 * undefined when the file doesn't say (or not within `METADATA_TIMEOUT_MS`).
 */
function probeDuration(blob: Blob): Promise<number | undefined> {
  return new Promise((resolve) => {
    const url = URL.createObjectURL(blob);
    const audio = new Audio();
    const timer = setTimeout(() => {
      done(undefined);
    }, METADATA_TIMEOUT_MS);
    function done(seconds: number | undefined): void {
      clearTimeout(timer);
      audio.removeAttribute('src');
      audio.load();
      URL.revokeObjectURL(url);
      resolve(
        seconds !== undefined && Number.isFinite(seconds) && seconds >= 0 ? seconds : undefined,
      );
    }
    audio.preload = 'metadata';
    audio.addEventListener('loadedmetadata', () => {
      done(audio.duration);
    });
    audio.addEventListener('error', () => {
      done(undefined);
    });
    audio.src = url;
  });
}

/**
 * Decodes `blob` and reduces it to a waveform; rejects when the browser can't
 * read it. A clip is decoded only when its header says it is short enough and
 * the file is no bigger than a clip that short can be: a tiny file can unpack
 * to hundreds of megabytes of samples, so the length is never learned by
 * decoding. Otherwise the result has no levels (the bars stay flat).
 */
export async function decodeWaveform(blob: Blob): Promise<WaveformInfo> {
  if (blob.size > MAX_DECODE_BYTES) return { levels: [] };
  const length = await probeDuration(blob);
  if (length === undefined) return { levels: [] };
  if (length > MAX_DECODE_SECONDS) return { levels: [], duration: length };
  const bytes = await blob.arrayBuffer();
  // Offline: no sound device, no autoplay rules, and nothing to close.
  const context = new OfflineAudioContext(1, 1, 44_100);
  const audio = await context.decodeAudioData(bytes);
  if (audio.duration > MAX_DECODE_SECONDS) return { levels: [], duration: audio.duration };
  const channels = Array.from({ length: audio.numberOfChannels }, (_, i) =>
    audio.getChannelData(i),
  );
  return { levels: waveformOf(channels), duration: audio.duration };
}

/**
 * The waveform for a note, from the cache or by reading and decoding its
 * bytes (`read`). One decode per `keys[0]` at a time, a few at once overall.
 */
export function loadWaveform(
  keys: readonly string[],
  read: () => Promise<Blob>,
): Promise<WaveformInfo> {
  const hit = cachedWaveform(keys);
  if (hit) return Promise.resolve(hit);
  const id = keys[0] ?? '';
  const running = pending.get(id);
  if (running) return running;
  // A file that is read but can't be decoded is remembered as having no waveform (a broken file
  // would otherwise be read and decoded again on every render); a failed read is not.
  const job = slot(async () => {
    const blob = await read();
    try {
      return await decodeWaveform(blob);
    } catch {
      return { levels: [] } satisfies WaveformInfo;
    }
  })
    .then((info) => {
      rememberWaveform(keys, info);
      return info;
    })
    .finally(() => {
      pending.delete(id);
    });
  pending.set(id, job);
  return job;
}
