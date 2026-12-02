import { describe, expect, it } from 'vitest';
import { mapLimit } from './mapLimit';

describe('mapLimit', () => {
  it('runs at most `limit` at once and keeps the order of the results', async () => {
    let running = 0;
    let most = 0;
    const out = await mapLimit([5, 1, 4, 2, 3], 2, async (n) => {
      running++;
      most = Math.max(most, running);
      await new Promise((resolve) => setTimeout(resolve, n));
      running--;
      return n * 2;
    });
    expect(out).toEqual([10, 2, 8, 4, 6]);
    expect(most).toBe(2);
  });

  it('handles no items, and rejects on the first failure', async () => {
    expect(await mapLimit([], 2, () => Promise.resolve(1))).toEqual([]);
    await expect(
      mapLimit([1, 2, 3], 2, (n) =>
        n === 2 ? Promise.reject(new Error('x')) : Promise.resolve(n),
      ),
    ).rejects.toThrow('x');
  });
});
