import 'fake-indexeddb/auto';
import { describe, expect, it } from 'vitest';
import { mergeDuplicate } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { createMemoryStorage, plaintextCipher, webCryptoCipher } from '@/core/persistence';
import { createPersistence, discardUnreadableWebCache } from './persistence';

const randomKey = (): Uint8Array => crypto.getRandomValues(new Uint8Array(32));
let dbCounter = 0;

describe('createPersistence', () => {
  it('wires a hydrated keyValue store and a working repository, with a real cipher', async () => {
    const cipher = await webCryptoCipher(randomKey());
    const storage = createMemoryStorage();
    const { storage: kv, repository } = await createPersistence({
      cipher,
      storage,
      dbName: `snowdrop-persistence-test-${++dbCounter}`,
    });

    kv.setItem('snowdrop.settings', 'hello');
    expect(kv.getItem('snowdrop.settings')).toBe('hello');

    const conversationId = conversationIdFor('c');
    await repository.upsert(makeMessage({ conversationId, body: 'hi' }), mergeDuplicate);
    expect((await repository.latest(conversationId))?.body).toBe('hi');
  });

  it('also works with plaintextCipher (browser/dev mode)', async () => {
    const { storage: kv, repository } = await createPersistence({
      cipher: plaintextCipher(),
      storage: createMemoryStorage(),
      dbName: `snowdrop-persistence-test-${++dbCounter}`,
    });
    kv.setItem('k', 'v');
    expect(kv.getItem('k')).toBe('v');
    const conversationId = conversationIdFor('c2');
    await repository.upsert(makeMessage({ conversationId, body: 'hey' }), mergeDuplicate);
    expect((await repository.latest(conversationId))?.body).toBe('hey');
  });

  it('closes the database it opened when hydrating the storage fails', async () => {
    const dbName = `snowdrop-persistence-test-${++dbCounter}`;
    const storage = {
      ...createMemoryStorage(),
      keys: (): string[] => {
        throw new Error('storage unavailable');
      },
    };
    await expect(createPersistence({ cipher: plaintextCipher(), storage, dbName })).rejects.toThrow(
      'storage unavailable',
    );
    // Let the open that was already under way finish; a leaked connection would block the delete.
    await new Promise((resolve) => setTimeout(resolve, 100));
    const outcome = await new Promise<string>((resolve) => {
      const request = indexedDB.deleteDatabase(dbName);
      request.onsuccess = () => {
        resolve('deleted');
      };
      request.onerror = () => {
        resolve('error');
      };
      request.onblocked = () => {
        resolve('blocked');
      };
    });
    expect(outcome).toBe('deleted');
  });
});

describe('discardUnreadableWebCache', () => {
  it('removes sealed values and keeps legacy plaintext', async () => {
    const storage = createMemoryStorage({ sealed: 'sd1:AAAA', legacy: '{"v":1}' });
    await discardUnreadableWebCache({ storage, dbName: 'discard-test' });
    expect(storage.getItem('sealed')).toBeNull();
    expect(storage.getItem('legacy')).toBe('{"v":1}');
  });
});
