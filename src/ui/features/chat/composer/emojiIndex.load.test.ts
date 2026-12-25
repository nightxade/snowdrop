import { afterEach, expect, it, vi } from 'vitest';
import { loadEmojiIndex, primeEmojiIndex } from './emojiIndex';

afterEach(() => {
  vi.unstubAllGlobals();
});

it('keeps a newer index when an older load fails late', async () => {
  let fail: (error: Error) => void = () => undefined;
  vi.stubGlobal(
    'fetch',
    vi.fn(
      () =>
        new Promise((_, reject) => {
          fail = reject;
        }),
    ),
  );
  const older = loadEmojiIndex();
  const newer = [{ emoji: '😭', shortcodes: ['sob'], label: 'loudly crying face' }];
  primeEmojiIndex(newer);
  fail(new Error('offline'));
  await expect(older).rejects.toThrow('offline');
  // A further load would ask the network again, which never answers here.
  expect(await Promise.race([loadEmojiIndex(), Promise.resolve('asked again')])).toBe(newer);
});
