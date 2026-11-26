import 'fake-indexeddb/auto';
import { afterEach, describe, expect, it } from 'vitest';
import { webCryptoCipher } from './crypto';
import { IdbMessageRepository } from './IdbMessageRepository';
import { MemoryMessageRepository } from './MemoryMessageRepository';
import type { MessageRepository } from './MessageRepository';

let idb: IdbMessageRepository | undefined;
afterEach(() => {
  idb?.close();
  idb = undefined;
});

const IMAGE = 'data:image/png;base64,aGk=';

async function open(kind: 'memory' | 'idb', name: string): Promise<MessageRepository> {
  if (kind === 'memory') return new MemoryMessageRepository();
  const cipher = await webCryptoCipher(crypto.getRandomValues(new Uint8Array(32)));
  idb = await IdbMessageRepository.open(name, cipher);
  return idb;
}

describe.each(['memory', 'idb'] as const)('emoji images, %s repository (P14)', (kind) => {
  it('keeps an image once by its key, and reads it back', async () => {
    const repo = await open(kind, `snowdrop-emoji-${kind}-1`);
    expect(await repo.readEmojiImage('k1')).toBeUndefined();
    await repo.putEmojiImage('k1', IMAGE);
    // A key that is there is left alone.
    await repo.putEmojiImage('k1', 'data:image/png;base64,b3RoZXI=');
    expect(await repo.readEmojiImage('k1')).toBe(IMAGE);
    expect(await repo.readEmojiImage('k2')).toBeUndefined();
  });

  it('is wiped with the history, and with nothing less', async () => {
    const repo = await open(kind, `snowdrop-emoji-${kind}-2`);
    await repo.putEmojiImage('k1', IMAGE);
    await repo.deleteConversation('c1' as never);
    expect(await repo.readEmojiImage('k1')).toBe(IMAGE);
    await repo.clear();
    expect(await repo.readEmojiImage('k1')).toBeUndefined();
  });
});

describe('emoji images, stored encrypted', () => {
  it('does not keep the image readable in the database', async () => {
    const repo = await open('idb', 'snowdrop-emoji-idb-3');
    await repo.putEmojiImage('k1', IMAGE);
    const raw = await new Promise<unknown[]>((resolve, reject) => {
      const request = indexedDB.open('snowdrop-emoji-idb-3');
      request.onerror = () => {
        reject(new Error('open failed'));
      };
      request.onsuccess = () => {
        const all = request.result.transaction('emojiImages').objectStore('emojiImages').getAll();
        all.onsuccess = () => {
          request.result.close();
          resolve(all.result as unknown[]);
        };
      };
    });
    expect(raw).toHaveLength(1);
    expect(JSON.stringify(raw)).not.toContain('aGk=');
  });
});
