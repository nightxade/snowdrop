import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  clearWaveformCache,
  decodeWaveform,
  loadWaveform,
  cachedWaveform,
  MAX_DECODE_BYTES,
  MAX_DECODE_SECONDS,
  METADATA_TIMEOUT_MS,
} from './waveformCache';

/** What the audio element reports for the next file; `'never'` is a file that says nothing. */
let header: number | 'error' | 'never' = 10;
const decodeAudioData = vi.fn();

class StubAudio {
  preload = '';
  duration = Number.NaN;
  private src_ = '';
  private readonly listeners = new Map<string, () => void>();
  addEventListener(type: string, listener: () => void): void {
    this.listeners.set(type, listener);
  }
  removeAttribute(): void {
    this.src_ = '';
  }
  load(): void {
    // Nothing to load.
  }
  set src(value: string) {
    this.src_ = value;
    queueMicrotask(() => {
      if (header === 'never') return;
      if (header === 'error') this.listeners.get('error')?.();
      else {
        this.duration = header;
        this.listeners.get('loadedmetadata')?.();
      }
    });
  }
  get src(): string {
    return this.src_;
  }
}

class StubContext {
  decodeAudioData = decodeAudioData;
}

const blobOf = (bytes: number): Blob => {
  const blob = new Blob([]);
  Object.defineProperty(blob, 'size', { value: bytes });
  Object.defineProperty(blob, 'arrayBuffer', { value: () => Promise.resolve(new ArrayBuffer(8)) });
  return blob;
};

beforeEach(() => {
  clearWaveformCache();
  header = 10;
  decodeAudioData.mockReset();
  decodeAudioData.mockResolvedValue({
    duration: 10,
    numberOfChannels: 1,
    getChannelData: () => new Float32Array(44_100),
  });
  vi.stubGlobal('Audio', StubAudio);
  vi.stubGlobal('OfflineAudioContext', StubContext);
  vi.stubGlobal('URL', {
    createObjectURL: () => 'blob:probe',
    revokeObjectURL: () => undefined,
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('decodeWaveform', () => {
  it('decodes a short clip whose header says how long it is', async () => {
    const info = await decodeWaveform(blobOf(50_000));
    expect(decodeAudioData).toHaveBeenCalledOnce();
    expect(info.duration).toBe(10);
    expect(info.levels.length).toBeGreaterThan(0);
  });

  it('never decodes a clip whose header says it is longer than the limit', async () => {
    header = MAX_DECODE_SECONDS + 1;
    const info = await decodeWaveform(blobOf(1_100_000));
    expect(decodeAudioData).not.toHaveBeenCalled();
    expect(info).toEqual({ levels: [], duration: MAX_DECODE_SECONDS + 1 });
  });

  it('never decodes a file bigger than the limit allows, without even reading its header', async () => {
    const info = await decodeWaveform(blobOf(MAX_DECODE_BYTES + 1));
    expect(decodeAudioData).not.toHaveBeenCalled();
    expect(info.levels).toEqual([]);
  });

  it('decodes a file exactly at the byte limit when its header says it is short', async () => {
    await decodeWaveform(blobOf(MAX_DECODE_BYTES));
    expect(decodeAudioData).toHaveBeenCalledOnce();
  });

  it('never decodes when the header gives no usable length', async () => {
    for (const unusable of [Number.POSITIVE_INFINITY, Number.NaN, -1, 'error'] as const) {
      header = unusable;
      const info = await decodeWaveform(blobOf(50_000));
      expect(info.levels).toEqual([]);
      expect(info.duration).toBeUndefined();
    }
    expect(decodeAudioData).not.toHaveBeenCalled();
  });

  it('gives up on a file that never says how long it is', async () => {
    vi.useFakeTimers();
    header = 'never';
    const result = decodeWaveform(blobOf(50_000));
    await vi.advanceTimersByTimeAsync(METADATA_TIMEOUT_MS);
    expect((await result).levels).toEqual([]);
    expect(decodeAudioData).not.toHaveBeenCalled();
  });

  it('still refuses a clip that turns out longer once decoded', async () => {
    decodeAudioData.mockResolvedValue({
      duration: MAX_DECODE_SECONDS + 5,
      numberOfChannels: 1,
      getChannelData: () => new Float32Array(1),
    });
    const info = await decodeWaveform(blobOf(50_000));
    expect(info).toEqual({ levels: [], duration: MAX_DECODE_SECONDS + 5 });
  });
});

describe('loadWaveform: a file that can not be decoded', () => {
  it('is decoded once, not again on every render', async () => {
    decodeAudioData.mockRejectedValue(new Error('EncodingError'));
    const read = vi.fn(() => Promise.resolve(blobOf(50_000)));
    const first = await loadWaveform(['att:broken'], read);
    expect(first.levels).toEqual([]);
    expect(cachedWaveform(['att:broken'])).toEqual({ levels: [] });
    await loadWaveform(['att:broken'], read);
    await loadWaveform(['att:broken'], read);
    expect(read).toHaveBeenCalledTimes(1);
    expect(decodeAudioData).toHaveBeenCalledTimes(1);
  });

  it('is remembered within the same bound as a good one', async () => {
    decodeAudioData.mockRejectedValue(new Error('EncodingError'));
    for (let i = 0; i < 1100; i++) {
      await loadWaveform([`att:${i}`], () => Promise.resolve(blobOf(50_000)));
    }
    expect(cachedWaveform(['att:0'])).toBeUndefined();
    expect(cachedWaveform(['att:1099'])).toBeDefined();
  });

  it('does not remember a file that could not even be read (that can be tried again)', async () => {
    const read = vi
      .fn<() => Promise<Blob>>()
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValue(blobOf(50_000));
    await expect(loadWaveform(['att:late'], read)).rejects.toThrow('offline');
    const info = await loadWaveform(['att:late'], read);
    expect(info.levels.length).toBeGreaterThan(0);
  });
});
