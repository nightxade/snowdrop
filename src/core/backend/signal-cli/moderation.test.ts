// @vitest-environment node
/**
 * A delete (or, where the group restricts them, a pin) by somebody else is only believed from
 * somebody allowed to do it. signal-cli does not check, so a modified client can send either.
 */
import { describe, expect, it } from 'vitest';
import { directConversationId, groupConversationId } from '@/core/domain';
import { ManualScheduler } from '@/core/lib';
import { createMemoryStorage } from '@/core/persistence';
import {
  ALICE,
  BOB,
  dataMessage,
  GROUP_ID,
  groupInfo,
  receive,
  SELF_ACI,
  SELF_NUMBER,
  T0,
} from './fixtures/envelopes';
import { SignalCliBackend } from './SignalCliBackend';
import { FakeDaemon, flush } from './testing';

const GROUP = groupConversationId(GROUP_ID);

interface Group {
  admins: string[];
  editDetails?: 'ONLY_ADMINS' | 'EVERY_MEMBER';
}

const listed = ({ admins, editDetails = 'EVERY_MEMBER' }: Group) => ({
  id: GROUP_ID,
  name: 'Club',
  isMember: true,
  members: [SELF_ACI, ALICE, BOB].map((uuid) => ({ uuid, isAdmin: admins.includes(uuid) })),
  permissionEditDetails: editDetails,
});

async function connected(first: Group | 'unlisted' | 'broken') {
  let group = first;
  const daemon = new FakeDaemon()
    .reply('listAccounts', [{ number: SELF_NUMBER, aci: SELF_ACI }])
    .reply('listContacts', [])
    .handle('listGroups', () =>
      group === 'broken'
        ? { error: { code: -1, message: 'no' } }
        : { result: group === 'unlisted' ? [] : [listed(group)] },
    );
  const scheduler = new ManualScheduler(T0 + 1000);
  const backend = new SignalCliBackend({
    baseUrl: '/signal-cli',
    account: null,
    fetch: daemon.fetch,
    clock: scheduler,
    scheduler,
    random: () => 0,
    storage: createMemoryStorage(),
    onAccountSelected: () => undefined,
    debug: () => undefined,
  });
  const deleted: unknown[] = [];
  const pinned: unknown[] = [];
  backend.on('messageDeleted', (e) => deleted.push(e));
  backend.on('messagePinned', (e) => pinned.push(e));
  await backend.connect();
  await flush();
  const arrive = async (payload: unknown) => {
    daemon.lastStream!.push(`event:receive\ndata:${JSON.stringify(payload)}\n\n`);
    await flush();
    await backend.idle();
  };
  return {
    daemon,
    backend,
    deleted,
    pinned,
    arrive,
    list: () => backend.listConversations(),
    relist: (next: Group | 'unlisted' | 'broken') => (group = next),
  };
}

const target = { targetAuthorUuid: BOB, targetSentTimestamp: T0 - 1 };
const inGroup = (who: 'alice' | 'self', fields: object) =>
  who === 'self'
    ? receive('self', {
        syncMessage: { sentMessage: dataMessage({ groupInfo: groupInfo(), ...fields }) },
      })
    : receive(who, { dataMessage: dataMessage({ groupInfo: groupInfo(), ...fields }) });
const adminDelete = inGroup('alice', { adminDelete: target });

describe('an admin delete', () => {
  it('from an admin is applied', async () => {
    const t = await connected({ admins: [ALICE] });
    await t.list();
    await t.arrive(adminDelete);
    expect(t.deleted).toMatchObject([{ conversationId: GROUP, authorId: BOB, deletedBy: ALICE }]);
    await t.backend.disconnect();
  });

  it('from a member who is not an admin is ignored', async () => {
    const t = await connected({ admins: [SELF_ACI] });
    await t.list();
    await t.arrive(adminDelete);
    expect(t.deleted).toEqual([]);
    await t.backend.disconnect();
  });

  it('by somebody made an admin since the group was last listed is applied', async () => {
    const t = await connected({ admins: [SELF_ACI] });
    await t.list();
    t.relist({ admins: [SELF_ACI, ALICE] });
    await t.arrive(adminDelete);
    expect(t.deleted).toHaveLength(1);
    await t.backend.disconnect();
  });

  it('in a group not listed yet asks for it first', async () => {
    const t = await connected('unlisted');
    t.relist({ admins: [SELF_ACI] });
    await t.arrive(adminDelete);
    expect(t.deleted).toEqual([]);
    await t.backend.disconnect();
  });

  it.each(['unlisted', 'broken'] as const)(
    'is applied when the daemon cannot say who the admins are (%s)',
    async (answer) => {
      const t = await connected('unlisted');
      t.relist(answer);
      await t.arrive(adminDelete);
      expect(t.deleted).toHaveLength(1);
      await t.backend.disconnect();
    },
  );

  it('stays ignored when the group was listed and cannot be listed again', async () => {
    const t = await connected({ admins: [SELF_ACI] });
    await t.list();
    t.relist('broken');
    await t.arrive(adminDelete);
    expect(t.deleted).toEqual([]);
    await t.backend.disconnect();
  });

  it('from our own other device is applied', async () => {
    const t = await connected({ admins: [ALICE] });
    await t.list();
    await t.arrive(inGroup('self', { adminDelete: target }));
    expect(t.deleted).toHaveLength(1);
    await t.backend.disconnect();
  });

  it('outside a group is ignored: there are no admins to send one', async () => {
    const t = await connected({ admins: [ALICE] });
    await t.arrive(
      receive('alice', {
        dataMessage: dataMessage({
          adminDelete: { targetAuthorUuid: SELF_ACI, targetSentTimestamp: T0 - 1 },
        }),
      }),
    );
    expect(t.deleted).toEqual([]);
    await t.backend.disconnect();
  });
});

describe('a pin', () => {
  const pin = inGroup('alice', { pinMessage: { ...target, pinDurationSeconds: -1 } });
  const unpin = inGroup('alice', { unpinMessage: target });

  it('from a member is applied where members may edit the group', async () => {
    const t = await connected({ admins: [SELF_ACI] });
    await t.list();
    await t.arrive(pin);
    await t.arrive(unpin);
    expect(t.pinned).toMatchObject([{ pinned: true, by: ALICE }, { pinned: false }]);
    await t.backend.disconnect();
  });

  it('or unpin from a member is ignored where only admins may edit the group', async () => {
    const t = await connected({ admins: [SELF_ACI], editDetails: 'ONLY_ADMINS' });
    await t.list();
    await t.arrive(pin);
    await t.arrive(unpin);
    expect(t.pinned).toEqual([]);
    await t.backend.disconnect();
  });

  it('from an admin is applied there', async () => {
    const t = await connected({ admins: [ALICE], editDetails: 'ONLY_ADMINS' });
    await t.list();
    await t.arrive(pin);
    expect(t.pinned).toHaveLength(1);
    await t.backend.disconnect();
  });

  it('in a direct chat is applied', async () => {
    const t = await connected({ admins: [] });
    await t.arrive(receive('alice', { dataMessage: dataMessage({ pinMessage: target }) }));
    expect(t.pinned).toMatchObject([{ conversationId: directConversationId(ALICE) }]);
    await t.backend.disconnect();
  });
});
