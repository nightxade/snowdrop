import { act, cleanup, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { MockBackend } from '@/core/backend/mock';
import { colorForId, type Contact, type ConversationId } from '@/core/domain';
import { bootSnowdrop, renderWithSnowdrop, settle } from '@/test/renderWithSnowdrop';
import { MemberList } from './MemberList';

const snowdrops: Snowdrop[] = [];

afterEach(async () => {
  cleanup();
  for (const s of snowdrops.splice(0)) await s.dispose();
});

const person = (id: string, name: string): Contact => ({ id, name, color: colorForId(id) });

interface Shape {
  members: string[];
  admins: string[];
  requests?: string[];
  invited?: string[];
}

/** A small group on the demo backend; you (an admin) are always in it. */
async function boot(shape: Shape): Promise<{ snowdrop: Snowdrop; id: ConversationId; me: string }> {
  const snowdrop = await bootSnowdrop();
  snowdrops.push(snowdrop);
  const mock = (await snowdrop.backendReady) as MockBackend;
  const id = mock.world.conversationIds.get('crux')!;
  const me = snowdrop.stores.session.getState().self!.id;
  const everyone = [...shape.members, ...(shape.requests ?? []), ...(shape.invited ?? [])];
  act(() => {
    snowdrop.stores.contacts
      .getState()
      .upsertMany(everyone.filter((p) => p !== 'ghost').map((p) => person(p, `Person ${p}`)));
  });
  reshape(snowdrop, id, me, shape);
  renderWithSnowdrop(
    snowdrop,
    <div data-snowdrop="members">
      <MemberList conversationId={id} />
    </div>,
  );
  await settle(snowdrop);
  return { snowdrop, id, me };
}

function reshape(snowdrop: Snowdrop, id: ConversationId, me: string, shape: Shape): void {
  act(() => {
    const conversation = snowdrop.stores.conversations.getState().byId[id]!;
    snowdrop.stores.conversations.getState().upsert({
      ...conversation,
      memberIds: [me, ...shape.members],
      adminIds: [me, ...shape.admins],
      pendingMemberIds: shape.invited ?? [],
      requestingMemberIds: shape.requests ?? [],
    });
  });
}

const card = () => screen.queryByRole('dialog', { name: /profile$/u });
const openCard = (name: string) => {
  const row = screen.getByRole('button', { name: new RegExp(`^${name}`, 'u') });
  act(() => {
    row.focus();
    fireEvent.click(row);
  });
};

describe('Member list: an open profile card and a role change', () => {
  it('keeps the card open when its member is made an admin', async () => {
    const { snowdrop, id, me } = await boot({ members: ['a', 'b'], admins: [] });
    openCard('Person a');
    await waitFor(() => {
      expect(card()).not.toBeNull();
    });
    reshape(snowdrop, id, me, { members: ['a', 'b'], admins: ['a'] });
    await settle(snowdrop);
    expect(card()).not.toBeNull();
    expect(card()?.textContent).toContain('Group admin');
    expect(card()?.contains(document.activeElement)).toBe(true);
  });

  it('keeps the card open when its member is demoted', async () => {
    const { snowdrop, id, me } = await boot({ members: ['a', 'b'], admins: ['a'] });
    openCard('Person a');
    await waitFor(() => {
      expect(card()).not.toBeNull();
    });
    reshape(snowdrop, id, me, { members: ['a', 'b'], admins: [] });
    await settle(snowdrop);
    expect(card()).not.toBeNull();
    expect(card()?.textContent).not.toContain('Group admin');
    expect(card()?.contains(document.activeElement)).toBe(true);
  });

  it('closes the card when its member leaves the group, and does not bring it back', async () => {
    const { snowdrop, id, me } = await boot({ members: ['a', 'b'], admins: [] });
    openCard('Person a');
    await waitFor(() => {
      expect(card()).not.toBeNull();
    });
    reshape(snowdrop, id, me, { members: ['b'], admins: [] });
    await settle(snowdrop);
    await waitFor(() => {
      expect(card()).toBeNull();
    });
    reshape(snowdrop, id, me, { members: ['a', 'b'], admins: [] });
    await settle(snowdrop);
    expect(card()).toBeNull();
  });
});

describe('Member list: requests and invites that go while focused', () => {
  const approve = (who: string) =>
    screen.getByRole('button', { name: `Approve request from Person ${who}` });

  it('hands focus to the next request when the focused one is answered elsewhere', async () => {
    const { snowdrop, id, me } = await boot({ members: ['a'], admins: [], requests: ['r1', 'r2'] });
    act(() => {
      approve('r1').focus();
    });
    reshape(snowdrop, id, me, { members: ['a'], admins: [], requests: ['r2'] });
    await settle(snowdrop);
    expect(document.activeElement).toBe(approve('r2'));
  });

  it('hands focus to the previous row, else the list, when the last one goes', async () => {
    const { snowdrop, id, me } = await boot({ members: ['a'], admins: [], requests: ['r1', 'r2'] });
    act(() => {
      approve('r2').focus();
    });
    reshape(snowdrop, id, me, { members: ['a'], admins: [], requests: ['r1'] });
    await settle(snowdrop);
    expect(document.activeElement).toBe(approve('r1'));
    reshape(snowdrop, id, me, { members: ['a'], admins: [] });
    await settle(snowdrop);
    expect(document.activeElement).toBe(screen.getByRole('button', { name: /^Person a/u }));
  });

  it('hands a revoked invite to the next invite', async () => {
    const { snowdrop, id, me } = await boot({ members: ['a'], admins: [], invited: ['i1', 'i2'] });
    act(() => {
      screen.getByRole('button', { name: 'Revoke invite for Person i1' }).focus();
    });
    reshape(snowdrop, id, me, { members: ['a'], admins: [], invited: ['i2'] });
    await settle(snowdrop);
    expect(document.activeElement).toBe(
      screen.getByRole('button', { name: 'Revoke invite for Person i2' }),
    );
  });

  it('goes to the member row of a request that was approved when no row follows it', async () => {
    const { snowdrop, id, me } = await boot({ members: ['a'], admins: [], requests: ['r1'] });
    act(() => {
      approve('r1').focus();
    });
    reshape(snowdrop, id, me, { members: ['a', 'r1'], admins: [] });
    await settle(snowdrop);
    expect(document.activeElement).toBe(screen.getByRole('button', { name: /^Person r1/u }));
  });
});

describe('Member list: members without a contact entry', () => {
  it('shows them as "Unknown contact", so the section counts add up', async () => {
    await boot({ members: ['a', 'ghost'], admins: [] });
    expect(screen.getByRole('button', { name: /^Unknown contact/u })).toBeTruthy();
    // You, Person a and the unknown member.
    expect(screen.getByRole('heading', { name: /Admins · 1/u })).toBeTruthy();
    expect(screen.getByRole('heading', { name: /Members · 2/u })).toBeTruthy();
  });
});

describe('Member list: names in labels', () => {
  it('leaves bidi controls out of the card label and the row menu label', async () => {
    const { snowdrop } = await boot({ members: ['a'], admins: [] });
    act(() => {
      snowdrop.stores.contacts.getState().upsert(person('a', '\u202EPerson\u2069 a'));
    });
    await settle(snowdrop);
    const row = document.querySelector<HTMLElement>('[data-member-id="a"]')!;
    act(() => {
      row.focus();
      fireEvent.click(row);
    });
    await waitFor(() => {
      expect(card()).not.toBeNull();
    });
    expect(card()?.getAttribute('aria-label')).toBe("Person a's profile");
    act(() => {
      fireEvent.keyDown(card()!, { key: 'Escape' });
    });
    await waitFor(() => {
      expect(card()).toBeNull();
    });
    act(() => {
      fireEvent.contextMenu(row);
    });
    expect((await screen.findByRole('menu')).getAttribute('aria-label')).toBe('Person a options');
  });
});
