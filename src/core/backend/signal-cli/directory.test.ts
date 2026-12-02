// @vitest-environment node
import { describe, expect, it, vi } from 'vitest';
import { ManualScheduler } from '@/core/lib';
import { Directory } from './directory';
import { SelfIdentity } from './identity';
import type { JsonRpcClient } from './rpc';

const SELF = '00000000-0000-4000-8000-000000000001';

function directory(call: (method: string) => Promise<unknown>) {
  const scheduler = new ManualScheduler(0);
  const callSpy = vi.fn(call);
  const rpc = { call: callSpy } as unknown as JsonRpcClient;
  const dir = new Directory({
    rpc,
    now: () => scheduler.now(),
    scheduler,
    identity: () => new SelfIdentity(SELF, [SELF]),
    peers: () => null,
    onContactChanged: () => undefined,
    onGroupChanged: () => undefined,
    debug: () => undefined,
  });
  return { dir, rpc: callSpy };
}

describe('Directory loading', () => {
  it('shares one in-flight load, and an old load finishing after reset keeps the new one shared', async () => {
    const releases: (() => void)[] = [];
    const { dir, rpc } = directory(
      () =>
        new Promise((resolve) => {
          releases.push(() => {
            resolve([]);
          });
        }),
    );
    const first = dir.loadContacts(true);
    dir.reset(); // a new account/reconnect
    const second = dir.loadContacts(true);
    expect(rpc).toHaveBeenCalledTimes(2);
    // The old request finishing must not clear the new request's in-flight promise.
    releases[0]!();
    await first;
    const third = dir.loadContacts();
    expect(rpc).toHaveBeenCalledTimes(2);
    releases[1]!();
    await Promise.all([second, third]);
  });

  it('does not let an older bulk group listing replace a group fetched after it started', async () => {
    const group = (name: string) => ({
      id: 'Z3JvdXA=',
      name,
      isMember: true,
      isBlocked: false,
      messageExpirationTime: 0,
      members: [],
      admins: [],
    });
    let releaseBulk: (value: unknown) => void = () => undefined;
    const scheduler = new ManualScheduler(0);
    const call = vi.fn((_method: string, params?: unknown) =>
      params === undefined
        ? new Promise((resolve) => {
            releaseBulk = resolve;
          })
        : Promise.resolve([group('fresh')]),
    );
    const dir = new Directory({
      rpc: { call } as unknown as JsonRpcClient,
      now: () => scheduler.now(),
      scheduler,
      identity: () => new SelfIdentity(SELF, [SELF]),
      peers: () => null,
      onContactChanged: () => undefined,
      onGroupChanged: () => undefined,
      debug: () => undefined,
    });
    const bulk = dir.loadGroups(true);
    const single = await dir.fetchGroup('Z3JvdXA=');
    expect(single?.title).toBe('fresh');
    releaseBulk([group('stale')]);
    const groups = await bulk;
    expect(groups.map((g) => g.title)).toEqual(['fresh']);
  });

  it('queues one follow-up for any number of forced loads during a request, started after it ends', async () => {
    const releases: (() => void)[] = [];
    const { dir, rpc } = directory(
      () =>
        new Promise((resolve) => {
          releases.push(() => {
            resolve([]);
          });
        }),
    );
    const first = dir.loadGroups(true);
    const forced = [dir.loadGroups(true), dir.loadGroups(true), dir.loadGroups(true)];
    expect(rpc).toHaveBeenCalledTimes(1); // the follow-up waits for the first to end
    releases[0]!();
    await first;
    await Promise.resolve();
    await Promise.resolve();
    expect(rpc).toHaveBeenCalledTimes(2);
    releases[1]!();
    await Promise.all(forced);
    expect(rpc).toHaveBeenCalledTimes(2);
  });

  it('drops a single-group reply that was in flight across a reset', async () => {
    let release: (value: unknown) => void = () => undefined;
    const { dir } = directory(
      () =>
        new Promise((resolve) => {
          release = resolve;
        }),
    );
    const pending = dir.fetchGroup('Z3JvdXA=');
    dir.reset(); // a reconnect, perhaps to another account
    release([
      {
        id: 'Z3JvdXA=',
        name: 'Old',
        isMember: true,
        isBlocked: false,
        messageExpirationTime: 0,
        members: [],
        admins: [],
      },
    ]);
    expect(await pending).toBeNull();
    expect(dir.allGroups()).toEqual([]);
  });
});
