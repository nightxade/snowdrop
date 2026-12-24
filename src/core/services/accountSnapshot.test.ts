import { describe, expect, it } from 'vitest';
import type { Contact } from '@/core/domain';
import { createMemoryStorage } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { AccountSnapshot, MAX_SNAPSHOT_CHARS } from './accountSnapshot';

const makeContact = (fields: Pick<Contact, 'id'> & Partial<Contact>): Contact => ({
  name: 'Someone',
  color: '#000',
  ...fields,
});

function shown(contacts: number, name: string) {
  const stores = createStores();
  stores.session.getState().setSelf(makeContact({ id: 'me' }));
  stores.session.getState().markSynced();
  stores.contacts
    .getState()
    .upsertMany(Array.from({ length: contacts }, (_, i) => makeContact({ id: `c${i}`, name })));
  return stores;
}

describe('AccountSnapshot', () => {
  it('restores the contacts it saved', () => {
    const storage = createMemoryStorage();
    new AccountSnapshot(shown(3, 'Ada'), storage, () => 'scope').save();
    const later = createStores();
    expect(new AccountSnapshot(later, storage, () => 'scope').restore()).toBe(true);
    expect(Object.keys(later.contacts.getState().byId)).toHaveLength(3);
  });

  // One quota (about 5 MB) holds this and the drafts, settings and cursors.
  it('keeps the last saved chats rather than take most of the storage', () => {
    const storage = createMemoryStorage();
    new AccountSnapshot(shown(1, 'Ada'), storage, () => 'scope').save();
    const huge = 'x'.repeat(MAX_SNAPSHOT_CHARS / 10);
    new AccountSnapshot(shown(11, huge), storage, () => 'scope').save();
    const later = createStores();
    new AccountSnapshot(later, storage, () => 'scope').restore();
    expect(Object.keys(later.contacts.getState().byId)).toHaveLength(1);
  });
});
