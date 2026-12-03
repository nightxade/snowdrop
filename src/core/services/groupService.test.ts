import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from '@/core/backend/mock';
import { ManualScheduler } from '@/core/lib';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { GroupService } from './GroupService';
import { SyncService } from './SyncService';

const NOW = Date.UTC(2026, 8, 30, 15, 30);

async function setup() {
  const scheduler = new ManualScheduler(NOW);
  const backend = new MockBackend({ seed: 7, clock: scheduler, scheduler, latencyMs: 0 });
  const repository = new MemoryMessageRepository();
  const stores = createStores();
  const onError = vi.fn();
  const sync = new SyncService({
    backend,
    repository,
    stores,
    clock: scheduler,
    scheduler,
    onError,
  });
  await sync.start();
  const groups = new GroupService({ backend, repository, stores, clock: scheduler, onError });
  const selfId = stores.session.getState().self!.id;
  const admin = Object.values(stores.conversations.getState().byId).find(
    (c) => c.kind === 'group' && c.adminIds.includes(selfId) && c.memberIds.length > 2 && !c.left,
  )!;
  return { backend, stores, groups, selfId, admin, onError };
}

describe('GroupService.update', () => {
  it('sends the normalised title and description it validated', async () => {
    const t = await setup();
    const update = vi.spyOn(t.backend, 'updateGroup');
    await expect(
      t.groups.update(t.admin.id, { title: '  Padded\nname  ', description: '  about  ' }),
    ).resolves.toBeNull();
    expect(update.mock.calls.map((c) => c[1])).toEqual([
      { title: 'Padded name', description: 'about' },
    ]);
  });

  it('refuses removing or demoting yourself: leaving is the way out', async () => {
    const t = await setup();
    const update = vi.spyOn(t.backend, 'updateGroup');
    expect(t.groups.allows(t.admin.id, { removeMemberIds: [t.selfId] })).toBe(false);
    expect(t.groups.allows(t.admin.id, { removeAdminIds: [t.selfId] })).toBe(false);
    await expect(t.groups.update(t.admin.id, { removeAdminIds: [t.selfId] })).resolves.toMatch(
      /can't make that change/u,
    );
    expect(update).not.toHaveBeenCalled();
  });

  it('a change queued behind a leave is refused, not sent after it', async () => {
    const t = await setup();
    const update = vi.spyOn(t.backend, 'updateGroup');
    const others = t.admin.memberIds.filter((m) => m !== t.selfId).slice(0, 1);
    const leave = t.groups.leave(t.admin.id, t.admin.adminIds.length > 1 ? [] : others);
    const edit = t.groups.update(t.admin.id, { title: 'After leaving' });
    await expect(leave).resolves.toBeNull();
    await expect(edit).resolves.toMatch(/can't make that change/u);
    expect(update).not.toHaveBeenCalled();
  });
});
