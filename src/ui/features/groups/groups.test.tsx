import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { axe } from 'vitest-axe';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { Conversation } from '@/core/domain';
import { HOME } from '@/core/stores';
import { bootDemo, disposeAll, key, settle, setViewport } from '@/test/bootDemo';
import { expectNoDialog, findAnyDialog } from '@/test/anyDialog';

beforeEach(() => {
  setViewport(1440);
});
afterEach(async () => {
  vi.restoreAllMocks();
  cleanup();
  await disposeAll();
});

async function boot() {
  const snowdrop = await bootDemo();
  const selfId = snowdrop.stores.session.getState().self!.id;
  const groups = Object.values(snowdrop.stores.conversations.getState().byId).filter(
    (c) => c.kind === 'group',
  );
  return {
    snowdrop,
    selfId,
    admin: groups.find((c) => c.adminIds.includes(selfId) && c.requestingMemberIds?.length)!,
    member: groups.find(
      (c) => !c.adminIds.includes(selfId) && c.permissions?.editDetails === 'only-admins',
    )!,
    announcement: groups.find((c) => c.permissions?.sendMessages === 'only-admins')!,
  };
}
const current = (s: Snowdrop, c: Conversation) => s.stores.conversations.getState().byId[c.id]!;
const open = (s: Snowdrop, c: Conversation) => {
  act(() => {
    s.stores.ui.getState().selectConversation(c.id, HOME);
  });
};
const openModal = async (s: Snowdrop, type: string, props: Record<string, unknown>) => {
  act(() => {
    s.stores.ui.getState().openModal({ type, props });
  });
  await settle();
};
const noAxe = async (el: HTMLElement) => {
  const results = await axe(el);
  expect(results.violations.map((v) => `${v.id}: ${v.nodes[0]?.html.slice(0, 100)}`)).toEqual([]);
};
const click = async (el: HTMLElement) => {
  await act(async () => {
    fireEvent.click(el);
    await new Promise((r) => setTimeout(r, 0));
  });
  await settle();
};
const dialog = () => findAnyDialog();

async function details(s: Snowdrop, c: Conversation) {
  open(s, c);
  await settle();
  const header = document.querySelector<HTMLElement>('[data-snowdrop="chat-header"]')!;
  await click(header.querySelector<HTMLElement>('h1 button')!);
  return await findAnyDialog({ name: `About ${c.title}` });
}

describe('group details popover', () => {
  it('offers an admin every group setting, and axe is clean', async () => {
    const { snowdrop, admin } = await boot();
    const pop = await details(snowdrop, admin);
    for (const name of ['Edit group', 'Add members', 'Group link', 'Permissions', 'Leave group'])
      expect(within(pop).getByRole('button', { name: new RegExp(name, 'u') })).toBeTruthy();
    await noAxe(pop);
  });

  it('says "1 member" for a group of one', async () => {
    const { snowdrop, admin, selfId } = await boot();
    act(() => {
      snowdrop.stores.conversations
        .getState()
        .upsert({ ...current(snowdrop, admin), memberIds: [selfId] });
    });
    const pop = await details(snowdrop, admin);
    expect(pop.textContent).toContain('Group, 1 member');
    expect(pop.textContent).not.toContain('1 members');
  });

  it('hides what a plain member cannot do, but still lets them leave', async () => {
    const { snowdrop, member } = await boot();
    const pop = await details(snowdrop, member);
    for (const name of ['Edit group', 'Add members', 'Permissions'])
      expect(within(pop).queryByRole('button', { name: new RegExp(name, 'u') })).toBeNull();
    expect(within(pop).getByRole('button', { name: /Leave group/u })).toBeTruthy();
    await noAxe(pop);
  });

  it('opens the edit dialog from the popover and closes the popover', async () => {
    const { snowdrop, admin } = await boot();
    const pop = await details(snowdrop, admin);
    await click(within(pop).getByRole('button', { name: /Edit group/u }));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 50));
    });
    expect(await findAnyDialog({ name: 'Edit group' })).toBeTruthy();
    expect(screen.queryByRole('dialog', { name: /^About/u })).toBeNull();
  });
});

describe('announcement groups', () => {
  it('replaces the composer with a notice for a non-admin', async () => {
    const { snowdrop, announcement } = await boot();
    open(snowdrop, announcement);
    await settle();
    expect(document.querySelector('[data-snowdrop="composer"]')).toBeNull();
    expect(screen.getByText('Only admins can send messages in this group.')).toBeTruthy();
  });
});

describe('Edit group', () => {
  it('saves a new name and description and shows the system line; axe clean', async () => {
    const { snowdrop, admin } = await boot();
    await openModal(snowdrop, 'editGroup', { conversationId: admin.id });
    const d = await dialog();
    await noAxe(d);
    const name = within(d).getByRole<HTMLInputElement>('textbox', { name: 'Group name' });
    expect(document.activeElement).toBe(name);
    const save = within(d).getByRole<HTMLButtonElement>('button', { name: 'Save' });
    expect(save.disabled).toBe(true);
    act(() => {
      fireEvent.change(name, { target: { value: 'Brand new name' } });
      fireEvent.change(within(d).getByRole('textbox', { name: 'Description' }), {
        target: { value: 'Fresh topic' },
      });
    });
    expect(save.disabled).toBe(false);
    await click(save);
    await waitFor(() => {
      expectNoDialog();
    });
    expect(current(snowdrop, admin).title).toBe('Brand new name');
    expect(current(snowdrop, admin).description).toBe('Fresh topic');
  });

  it('sends only what was changed, not a name that was renamed elsewhere while it was open', async () => {
    const { snowdrop, admin } = await boot();
    const mock = (await snowdrop.backendReady) as unknown as {
      updateGroup: (id: string, change: Record<string, unknown>) => Promise<unknown>;
    };
    const sent: unknown[] = [];
    const original = mock.updateGroup.bind(mock);
    mock.updateGroup = (id, change) => {
      sent.push(change);
      return original(id, change);
    };
    await openModal(snowdrop, 'editGroup', { conversationId: admin.id });
    const d = await dialog();
    act(() => {
      snowdrop.stores.conversations
        .getState()
        .upsert({ ...current(snowdrop, admin), title: 'Renamed elsewhere' });
    });
    await settle();
    act(() => {
      fireEvent.change(within(d).getByRole('textbox', { name: 'Description' }), {
        target: { value: 'my new topic' },
      });
    });
    await click(within(d).getByRole('button', { name: 'Save' }));
    await settle();
    expect(sent).toEqual([{ description: 'my new topic' }]);
  });

  it('caps the name at 32 characters and will not save an empty one', async () => {
    const { snowdrop, admin } = await boot();
    await openModal(snowdrop, 'editGroup', { conversationId: admin.id });
    const d = await dialog();
    const name = within(d).getByRole<HTMLInputElement>('textbox', { name: 'Group name' });
    act(() => {
      fireEvent.change(name, { target: { value: 'x'.repeat(50) } });
    });
    expect(name.value).toHaveLength(32);
    act(() => {
      fireEvent.change(name, { target: { value: '   ' } });
    });
    expect(within(d).getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(true);
  });

  it('bounds a name typed a code unit at a time, even when its last character keeps growing', async () => {
    const { snowdrop, admin } = await boot();
    await openModal(snowdrop, 'editGroup', { conversationId: admin.id });
    const d = await dialog();
    const name = within(d).getByRole<HTMLInputElement>('textbox', { name: 'Group name' });
    act(() => {
      fireEvent.change(name, { target: { value: 'x'.repeat(31) } });
    });
    // A joiner and an emoji after the 32nd character extend it: still one grapheme, ever longer.
    const typed = ['\uD83D', '\uDC68', '\u200D', '\uD83D', '\uDC69', '\u200D'];
    // Twice what the limit of 1024 bytes takes.
    for (let i = 0; i < 1100; i += 1) {
      const unit = typed[i % typed.length]!;
      act(() => {
        fireEvent.change(name, { target: { value: name.value + unit } });
      });
    }
    expect(new TextEncoder().encode(name.value).length).toBeLessThanOrEqual(1024);
    expect(name.value.startsWith('x'.repeat(31))).toBe(true);
    // 1100 renders take a while when the whole suite shares the machine.
  }, 20_000);

  it('shows the refusal and keeps the dialog open when Signal says no', async () => {
    const { snowdrop, admin } = await boot();
    const mock = (await snowdrop.backendReady) as unknown as { failNext(): void };
    await openModal(snowdrop, 'editGroup', { conversationId: admin.id });
    const d = await dialog();
    act(() => {
      fireEvent.change(within(d).getByRole('textbox', { name: 'Group name' }), {
        target: { value: 'Will fail' },
      });
    });
    mock.failNext();
    await click(within(d).getByRole('button', { name: 'Save' }));
    expect((await within(d).findByRole('alert')).textContent).toMatch(/Check your connection/u);
    expect(current(snowdrop, admin).title).not.toBe('Will fail');
    await noAxe(d);
  });
});

describe('a form that is working keeps focus (M15)', () => {
  /** A promise settled by hand, so the dialog can be looked at while it works. */
  const held = <T,>() => {
    let settle!: (value: T) => void;
    const promise = new Promise<T>((resolve) => {
      settle = resolve;
    });
    return { promise, settle };
  };

  it('Edit group keeps focus in the name field while it saves and after it fails, so Enter tries again', async () => {
    const { snowdrop, admin } = await boot();
    const wait = held<string | null>();
    const update = vi.spyOn(snowdrop.groups, 'update').mockReturnValueOnce(wait.promise);
    await openModal(snowdrop, 'editGroup', { conversationId: admin.id });
    const d = await dialog();
    const name = within(d).getByRole<HTMLInputElement>('textbox', { name: 'Group name' });
    const about = within(d).getByRole<HTMLTextAreaElement>('textbox', { name: 'Description' });
    act(() => {
      fireEvent.change(name, { target: { value: 'Will fail' } });
    });
    name.focus();
    await act(async () => {
      fireEvent.submit(name.form!);
      await Promise.resolve();
    });
    expect(update).toHaveBeenCalledTimes(1);
    for (const field of [name, about]) {
      expect(field.disabled).toBe(false);
      expect(field.readOnly).toBe(true);
      expect(field.getAttribute('aria-busy')).toBe('true');
    }
    expect(document.activeElement).toBe(name);
    await act(async () => {
      wait.settle('Check your connection and try again.');
      await Promise.resolve();
    });
    expect((await within(d).findByRole('alert')).textContent).toMatch(/Check your connection/u);
    expect(document.activeElement).toBe(name);
    expect(name.readOnly).toBe(false);
    expect(about.readOnly).toBe(false);
    expect(name.hasAttribute('aria-busy')).toBe(false);
    await act(async () => {
      fireEvent.submit(name.form!);
      await Promise.resolve();
    });
    expect(update).toHaveBeenCalledTimes(2);
  });

  it('New group keeps focus in the name field while it creates and after it fails', async () => {
    const { snowdrop } = await boot();
    const wait = held<{ ok: false; message: string }>();
    const create = vi.spyOn(snowdrop.groups, 'create').mockReturnValueOnce(wait.promise);
    await openModal(snowdrop, 'newGroup', {});
    await click(within(await dialog()).getByRole('button', { name: /^Next/u }));
    const named = await findAnyDialog({ name: 'Name this group' });
    const name = within(named).getByRole<HTMLInputElement>('textbox', { name: /Group name/u });
    act(() => {
      fireEvent.change(name, { target: { value: 'Offline crew' } });
    });
    name.focus();
    await act(async () => {
      fireEvent.submit(name.form!);
      await Promise.resolve();
    });
    expect(create).toHaveBeenCalledTimes(1);
    expect(name.disabled).toBe(false);
    expect(name.readOnly).toBe(true);
    expect(name.getAttribute('aria-busy')).toBe('true');
    expect(document.activeElement).toBe(name);
    await act(async () => {
      wait.settle({ ok: false, message: 'Check your connection and try again.' });
      await Promise.resolve();
    });
    expect((await within(named).findByRole('alert')).textContent).toMatch(/Check your connection/u);
    expect(document.activeElement).toBe(name);
    expect(name.readOnly).toBe(false);
    await act(async () => {
      fireEvent.submit(name.form!);
      await Promise.resolve();
    });
    expect(create).toHaveBeenCalledTimes(2);
  });

  it('Add members keeps focus in its search field while it adds', async () => {
    const { snowdrop, admin } = await boot();
    const wait = held<string | null>();
    vi.spyOn(snowdrop.groups, 'update').mockReturnValueOnce(wait.promise);
    await openModal(snowdrop, 'addMembers', { conversationId: admin.id });
    const d = await dialog();
    const search = within(d).getByRole<HTMLInputElement>('searchbox');
    search.focus();
    await click(within(d).getAllByRole('checkbox')[0]!);
    search.focus();
    await click(within(d).getByRole('button', { name: /^Add/u }));
    expect(search.disabled).toBe(false);
    expect(search.readOnly).toBe(true);
    await act(async () => {
      wait.settle('Check your connection and try again.');
      await Promise.resolve();
    });
    expect((await within(d).findByRole('alert')).textContent).toMatch(/Check your connection/u);
    expect(document.activeElement).toBe(search);
    expect(search.readOnly).toBe(false);
  });
});

describe('a group dialog whose action became impossible', () => {
  const toasts = (s: Snowdrop) => s.stores.ui.getState().toasts.map((t) => t.message);
  const demote = (s: Snowdrop, c: Conversation) => {
    act(() => {
      s.stores.conversations.getState().upsert({
        ...current(s, c),
        adminIds: [],
        permissions: {
          addMember: 'only-admins',
          editDetails: 'only-admins',
          sendMessages: 'every-member',
        },
      });
    });
  };

  it.each(['editGroup', 'addMembers', 'groupPermissions', 'groupLink'])(
    '%s closes with a short notice when you stop being allowed to use it',
    async (type) => {
      const { snowdrop, admin } = await boot();
      await openModal(snowdrop, type, { conversationId: admin.id });
      await dialog();
      demote(snowdrop, admin);
      await waitFor(() => {
        expectNoDialog();
      });
      expect(toasts(snowdrop)).toEqual(['You can no longer change this group.']);
    },
  );

  describe('a member action whose subject went', () => {
    const plain = (c: Conversation, selfId: string) =>
      c.memberIds.find((m) => m !== selfId && !c.adminIds.includes(m))!;
    const without = (list: readonly string[] | undefined, id: string) =>
      (list ?? []).filter((x) => x !== id);

    it.each(['remove', 'make-admin'])(
      '%s closes when the person left the group',
      async (action) => {
        const { snowdrop, admin, selfId } = await boot();
        const who = plain(admin, selfId);
        await openModal(snowdrop, 'groupMemberAction', {
          conversationId: admin.id,
          memberId: who,
          action,
        });
        await dialog();
        act(() => {
          snowdrop.stores.conversations
            .getState()
            .upsert({ ...current(snowdrop, admin), memberIds: without(admin.memberIds, who) });
        });
        await waitFor(() => {
          expectNoDialog();
        });
        expect(toasts(snowdrop)).toHaveLength(1);
        expect(toasts(snowdrop)[0]).toMatch(/^That person is no longer in this group/u);
      },
    );

    it('make-admin closes when the person is already an admin, remove-admin when they no longer are', async () => {
      const { snowdrop, admin, selfId } = await boot();
      const who = plain(admin, selfId);
      await openModal(snowdrop, 'groupMemberAction', {
        conversationId: admin.id,
        memberId: who,
        action: 'make-admin',
      });
      await dialog();
      act(() => {
        snowdrop.stores.conversations
          .getState()
          .upsert({ ...current(snowdrop, admin), adminIds: [...admin.adminIds, who] });
      });
      await waitFor(() => {
        expectNoDialog();
      });
      await openModal(snowdrop, 'groupMemberAction', {
        conversationId: admin.id,
        memberId: who,
        action: 'remove-admin',
      });
      await dialog();
      act(() => {
        snowdrop.stores.conversations.getState().upsert({
          ...current(snowdrop, admin),
          adminIds: without(current(snowdrop, admin).adminIds, who),
        });
      });
      await waitFor(() => {
        expectNoDialog();
      });
    });

    it.each(['approve', 'deny'])('%s closes when the request is gone', async (action) => {
      const { snowdrop, admin } = await boot();
      const asking = admin.requestingMemberIds![0]!;
      await openModal(snowdrop, 'groupMemberAction', {
        conversationId: admin.id,
        memberId: asking,
        action,
      });
      await dialog();
      act(() => {
        snowdrop.stores.conversations.getState().upsert({
          ...current(snowdrop, admin),
          requestingMemberIds: without(admin.requestingMemberIds, asking),
        });
      });
      await waitFor(() => {
        expectNoDialog();
      });
      expect(toasts(snowdrop)).toEqual(['That request is no longer there.']);
    });

    it('revoke closes when the invite is gone', async () => {
      const { snowdrop, admin } = await boot();
      const invited = 'invited-person';
      act(() => {
        snowdrop.stores.conversations
          .getState()
          .upsert({ ...current(snowdrop, admin), pendingMemberIds: [invited] });
      });
      await openModal(snowdrop, 'groupMemberAction', {
        conversationId: admin.id,
        memberId: invited,
        action: 'revoke',
      });
      await dialog();
      act(() => {
        snowdrop.stores.conversations
          .getState()
          .upsert({ ...current(snowdrop, admin), pendingMemberIds: [] });
      });
      await waitFor(() => {
        expectNoDialog();
      });
      expect(toasts(snowdrop)).toEqual(['That invite is no longer there.']);
    });
  });

  it('a read-only Group link opened by a plain member stays open', async () => {
    const { snowdrop, member } = await boot();
    await openModal(snowdrop, 'groupLink', { conversationId: member.id });
    await dialog();
    act(() => {
      snowdrop.stores.conversations
        .getState()
        .upsert({ ...current(snowdrop, member), adminIds: [] });
    });
    await settle();
    expect(screen.queryByRole('dialog')).not.toBeNull();
    expect(toasts(snowdrop)).toEqual([]);
  });

  it('Leave group closes with a notice when you left on another device, but not when you leave here', async () => {
    const { snowdrop, admin } = await boot();
    await openModal(snowdrop, 'leaveGroup', { conversationId: admin.id });
    await dialog();
    act(() => {
      snowdrop.stores.conversations.getState().upsert({ ...current(snowdrop, admin), left: true });
    });
    await waitFor(() => {
      expectNoDialog();
    });
    expect(toasts(snowdrop)).toEqual(['You are no longer in this group.']);
  });

  it('leaving from the dialog itself closes it without that notice', async () => {
    const { snowdrop, member } = await boot();
    await openModal(snowdrop, 'leaveGroup', { conversationId: member.id });
    const d = await dialog();
    await click(within(d).getByRole('button', { name: 'Leave group' }));
    await waitFor(() => {
      expectNoDialog();
    });
    expect(current(snowdrop, member).left).toBe(true);
    expect(toasts(snowdrop)).toEqual([]);
  });
});

describe('Add members', () => {
  it('lists contacts, fixes those already in, and adds the ones picked', async () => {
    const { snowdrop, admin, selfId } = await boot();
    const contacts = snowdrop.stores.contacts.getState().byId;
    const outsider = Object.values(contacts).find(
      (c) =>
        !c.isSelf &&
        c.id !== selfId &&
        !c.blocked &&
        !c.hidden &&
        !admin.memberIds.includes(c.id) &&
        !admin.pendingMemberIds?.includes(c.id) &&
        !admin.requestingMemberIds?.includes(c.id),
    )!;
    await openModal(snowdrop, 'addMembers', { conversationId: admin.id });
    const d = await dialog();
    await noAxe(d);
    const add = within(d).getByRole<HTMLButtonElement>('button', { name: 'Add members' });
    expect(add.disabled).toBe(true);
    const inGroup = admin.memberIds.find((m) => m !== selfId)!;
    const fixed = within(d).getByRole<HTMLInputElement>('checkbox', {
      name: new RegExp(contacts[inGroup]!.name.split(' ')[0]!, 'u'),
    });
    expect(fixed.disabled).toBe(true);
    await click(within(d).getByRole('checkbox', { name: new RegExp(outsider.name, 'u') }));
    expect(within(d).getByText('1 selected')).toBeTruthy();
    await click(within(d).getByRole('button', { name: 'Add 1 member' }));
    await waitFor(() => {
      expectNoDialog();
    });
    expect(current(snowdrop, admin).memberIds).toContain(outsider.id);
  });
});

describe('Add members: a contact joins meanwhile', () => {
  it('keeps focus on the checkbox, and drops them from the picks', async () => {
    const { snowdrop, admin, selfId } = await boot();
    const outsider = Object.values(snowdrop.stores.contacts.getState().byId).find(
      (c) =>
        !c.isSelf &&
        c.id !== selfId &&
        !c.blocked &&
        !c.hidden &&
        !admin.memberIds.includes(c.id) &&
        !admin.pendingMemberIds?.includes(c.id) &&
        !admin.requestingMemberIds?.includes(c.id),
    )!;
    await openModal(snowdrop, 'addMembers', { conversationId: admin.id });
    const d = await dialog();
    const box = within(d).getByRole<HTMLInputElement>('checkbox', {
      name: new RegExp(outsider.name, 'u'),
    });
    await click(box);
    expect(within(d).getByText('1 selected')).toBeTruthy();
    act(() => {
      box.focus();
    });
    act(() => {
      snowdrop.stores.conversations
        .getState()
        .upsert({ ...current(snowdrop, admin), memberIds: [...admin.memberIds, outsider.id] });
    });
    await settle();
    expect(document.activeElement).toBe(box);
    expect(box.getAttribute('aria-disabled')).toBe('true');
    expect(within(d).getByText('0 selected')).toBeTruthy();
    expect(within(d).queryByRole('button', { name: /^Add \d/u })).toBeNull();
    // Inert while it has focus: a click does not tick it again.
    await click(box);
    expect(within(d).getByText('0 selected')).toBeTruthy();
    // Once focus leaves it is disabled for real.
    act(() => {
      within(d).getByLabelText('Search contacts to add').focus();
    });
    expect(box.disabled).toBe(true);
  });
});

describe('Group link', () => {
  it('shows the link, copies it, resets it after asking, and turns it off', async () => {
    const { snowdrop, admin } = await boot();
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    await openModal(snowdrop, 'groupLink', { conversationId: admin.id });
    const d = await dialog();
    await noAxe(d);
    const link = current(snowdrop, admin).inviteLink!;
    expect(within(d).getByTestId('group-link').textContent).toBe(link);
    expect(within(d).getByRole('img', { name: /QR code/u })).toBeTruthy();
    await click(within(d).getByRole('button', { name: 'Copy link' }));
    expect(writeText).toHaveBeenCalledWith(link);

    await click(within(d).getByRole('button', { name: 'Reset link' }));
    const confirm = await findAnyDialog({ name: 'Reset the group link?' });
    await noAxe(confirm);
    await click(within(confirm).getByRole('button', { name: 'Reset link' }));
    await waitFor(() => {
      expect(current(snowdrop, admin).inviteLink).not.toBe(link);
    });

    const again = await findAnyDialog({ name: 'Group link' });
    await click(within(again).getByRole('switch', { name: /Group link/u }));
    await waitFor(() => {
      expect(current(snowdrop, admin).inviteLink).toBeUndefined();
    });
    expect(within(again).queryByTestId('group-link')).toBeNull();
  });

  it('sets approval mode and is read-only for a non-admin', async () => {
    const { snowdrop, admin, member } = await boot();
    await openModal(snowdrop, 'groupLink', { conversationId: admin.id });
    const d = await dialog();
    const approve = within(d).getByRole('button', { name: 'An admin approves them' });
    expect(approve.getAttribute('aria-pressed')).toBe('false');
    await click(approve);
    await waitFor(() => {
      expect(approve.getAttribute('aria-pressed')).toBe('true');
    });
    act(() => {
      snowdrop.stores.ui.getState().closeModal();
    });
    await settle();
    await openModal(snowdrop, 'groupLink', { conversationId: member.id });
    const ro = await dialog();
    expect(within(ro).getByRole<HTMLInputElement>('switch').disabled).toBe(true);
  });
});

describe('Permissions', () => {
  it('changes a rule, with the old value kept until it lands', async () => {
    const { snowdrop, admin } = await boot();
    await openModal(snowdrop, 'groupPermissions', { conversationId: admin.id });
    const d = await dialog();
    await noAxe(d);
    const sel = within(d).getByRole<HTMLSelectElement>('combobox', {
      name: 'Who can send messages',
    });
    expect(sel.value).toBe('every-member');
    await act(async () => {
      fireEvent.change(sel, { target: { value: 'only-admins' } });
      await new Promise((r) => setTimeout(r, 0));
    });
    await waitFor(() => {
      expect(current(snowdrop, admin).permissions?.sendMessages).toBe('only-admins');
    });
    expect(sel.value).toBe('only-admins');
  });

  it('is disabled for a plain member', async () => {
    const { snowdrop, member } = await boot();
    await openModal(snowdrop, 'groupPermissions', { conversationId: member.id });
    const d = await dialog();
    for (const s of within(d).getAllByRole<HTMLSelectElement>('combobox'))
      expect(s.disabled).toBe(true);
  });

  it('says why the rules are locked, and ties that to each control', async () => {
    const { snowdrop, member } = await boot();
    await openModal(snowdrop, 'groupPermissions', { conversationId: member.id });
    const d = await dialog();
    const why = within(d).getByText('Only admins can change these.');
    for (const s of within(d).getAllByRole<HTMLSelectElement>('combobox'))
      expect(s.getAttribute('aria-describedby')).toContain(why.id);
    await noAxe(d);
  });

  it('says so when signal-cli has not reported the permissions, even for an admin', async () => {
    const { snowdrop, admin } = await boot();
    const { permissions: _permissions, ...bare } = current(snowdrop, admin);
    act(() => {
      snowdrop.stores.conversations.getState().upsert(bare);
    });
    await openModal(snowdrop, 'groupPermissions', { conversationId: admin.id });
    const d = await dialog();
    const why = within(d).getByText(/hasn’t shared this group’s permissions yet/u);
    for (const s of within(d).getAllByRole<HTMLSelectElement>('combobox')) {
      expect(s.disabled).toBe(true);
      expect(s.getAttribute('aria-describedby')).toContain(why.id);
    }
    await noAxe(d);
  });

  it('shows no explanation while the rules can be changed', async () => {
    const { snowdrop, admin } = await boot();
    await openModal(snowdrop, 'groupPermissions', { conversationId: admin.id });
    const d = await dialog();
    expect(within(d).queryByText('Only admins can change these.')).toBeNull();
    expect(within(d).queryByText(/hasn’t shared/u)).toBeNull();
  });
});

describe('Members panel', () => {
  it('lets an admin approve a request through a confirmation', async () => {
    const { snowdrop, admin } = await boot();
    open(snowdrop, admin);
    await settle();
    const panel = document.querySelector<HTMLElement>('[data-snowdrop="members"]')!;
    expect(within(panel).getByRole('button', { name: 'Add members' })).toBeTruthy();
    const asking = admin.requestingMemberIds![0]!;
    const name = snowdrop.stores.contacts.getState().byId[asking]!.name;
    await noAxe(panel);
    await click(within(panel).getByRole('button', { name: `Approve request from ${name}` }));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 50));
    });
    const confirm = await findAnyDialog({ name: `Approve request from ${name}?` });
    await noAxe(confirm);
    await click(within(confirm).getByRole('button', { name: 'Approve request' }));
    await waitFor(() => {
      expect(current(snowdrop, admin).memberIds).toContain(asking);
    });
    expect(
      within(panel).queryByRole('button', { name: `Approve request from ${name}` }),
    ).toBeNull();
  });

  it('puts focus back in the member list after a request is approved, not on the sidebar', async () => {
    const { snowdrop, admin } = await boot();
    open(snowdrop, admin);
    await settle();
    const panel = document.querySelector<HTMLElement>('[data-snowdrop="members"]')!;
    const asking = admin.requestingMemberIds![0]!;
    const name = snowdrop.stores.contacts.getState().byId[asking]!.name;
    await click(within(panel).getByRole('button', { name: `Approve request from ${name}` }));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 50));
    });
    const confirm = await findAnyDialog({ name: `Approve request from ${name}?` });
    await click(within(confirm).getByRole('button', { name: 'Approve request' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: `Approve request from ${name}?` })).toBeNull();
    });
    await waitFor(() => {
      expect(panel.contains(document.activeElement)).toBe(true);
    });
  });

  it('hides requests and member actions from a non-admin', async () => {
    const { snowdrop, member } = await boot();
    open(snowdrop, member);
    await settle();
    const panel = document.querySelector<HTMLElement>('[data-snowdrop="members"]')!;
    expect(within(panel).queryByRole('button', { name: 'Add members' })).toBeNull();
    expect(within(panel).queryByRole('button', { name: /Approve request/u })).toBeNull();
  });

  it('offers make admin and remove from group in a member menu, and removes after asking', async () => {
    const { snowdrop, admin, selfId } = await boot();
    open(snowdrop, admin);
    await settle();
    const targetId = admin.memberIds.find((m) => m !== selfId && !admin.adminIds.includes(m))!;
    const name = snowdrop.stores.contacts.getState().byId[targetId]!.name;
    const panel = document.querySelector<HTMLElement>('[data-snowdrop="members"]')!;
    const row = within(panel)
      .getAllByRole('button')
      .find(
        (b) => b.getAttribute('data-snowdrop') === 'member-row' && b.textContent.includes(name),
      )!;
    act(() => {
      fireEvent.contextMenu(row);
    });
    const menu = await screen.findByRole('menu');
    expect(within(menu).getByRole('menuitem', { name: 'Make admin' })).toBeTruthy();
    await click(within(menu).getByRole('menuitem', { name: 'Remove from group' }));
    await act(async () => {
      await new Promise((r) => setTimeout(r, 50));
    });
    const confirm = await findAnyDialog({ name: `Remove ${name} from the group?` });
    expect(document.activeElement?.textContent).toBe('Cancel');
    await click(within(confirm).getByRole('button', { name: 'Remove from group' }));
    await waitFor(() => {
      expect(current(snowdrop, admin).memberIds).not.toContain(targetId);
    });
  });

  it('gives a plain member no admin entries in the menu', async () => {
    const { snowdrop, member, selfId } = await boot();
    open(snowdrop, member);
    await settle();
    const panel = document.querySelector<HTMLElement>('[data-snowdrop="members"]')!;
    const row = within(panel)
      .getAllByRole('button')
      .find(
        (b) => b.getAttribute('data-snowdrop') === 'member-row' && !b.textContent.includes('(you)'),
      )!;
    expect(selfId).toBeTruthy();
    act(() => {
      fireEvent.contextMenu(row);
    });
    const menu = await screen.findByRole('menu');
    expect(within(menu).queryByRole('menuitem', { name: 'Remove from group' })).toBeNull();
    expect(within(menu).queryByRole('menuitem', { name: 'Make admin' })).toBeNull();
  });
});

describe('Leave group', () => {
  it('asks, then leaves: the chat stays, read-only, with the left notice', async () => {
    const { snowdrop, member } = await boot();
    open(snowdrop, member);
    await settle();
    await openModal(snowdrop, 'leaveGroup', { conversationId: member.id });
    const d = await dialog();
    await noAxe(d);
    expect(document.activeElement?.textContent).toBe('Cancel');
    await click(within(d).getByRole('button', { name: 'Leave group' }));
    await waitFor(() => {
      expect(current(snowdrop, member).left).toBe(true);
    });
    await settle();
    expectNoDialog();
    expect(document.querySelector('[data-snowdrop="composer"]')).toBeNull();
    const notice = document.querySelector<HTMLElement>('[data-state="left"]')!;
    expect(notice.textContent).toBe('You are no longer a member of the group.');
    await noAxe(notice);
    await waitFor(async () => {
      expect((await snowdrop.repository.latest(member.id))?.systemText).toBe('You left the group.');
    });
    const panel = document.querySelector<HTMLElement>('[data-snowdrop="members"]')!;
    expect(within(panel).queryByRole('button', { name: 'Add members' })).toBeNull();
  });

  it('shows a left group no group actions, and no way to leave again', async () => {
    const { snowdrop, admin } = await boot();
    expect(await snowdrop.groups.create({ title: 'Gone', memberIds: [] })).toMatchObject({
      ok: true,
    });
    const made = Object.values(snowdrop.stores.conversations.getState().byId).find(
      (c) => c.title === 'Gone',
    )!;
    expect(admin).toBeTruthy();
    expect(await snowdrop.groups.leave(made.id)).toBeNull();
    const pop = await details(snowdrop, current(snowdrop, made));
    for (const name of ['Edit group', 'Add members', 'Group link', 'Permissions', 'Leave group'])
      expect(within(pop).queryByRole('button', { name: new RegExp(name, 'u') })).toBeNull();
    expect(within(pop).getByText('You left this group')).toBeTruthy();
    await noAxe(pop);
  });

  it('makes the only admin choose a new admin first', async () => {
    const { snowdrop } = await boot();
    const made = await snowdrop.groups.create({
      title: 'Solo admin',
      memberIds: Object.values(snowdrop.stores.contacts.getState().byId)
        .filter((c) => !c.isSelf)
        .slice(0, 2)
        .map((c) => c.id),
    });
    if (!made.ok) throw new Error('create');
    await openModal(snowdrop, 'leaveGroup', { conversationId: made.id });
    const d = await dialog();
    await noAxe(d);
    const leave = within(d).getByRole<HTMLButtonElement>('button', { name: 'Leave group' });
    expect(leave.disabled).toBe(true);
    await click(within(d).getAllByRole('checkbox')[0]!);
    expect(leave.disabled).toBe(false);
    await click(leave);
    await waitFor(() => {
      expect(current(snowdrop, { id: made.id } as Conversation).left).toBe(true);
    });
  });
});

describe('New group', () => {
  it('starts from New message, picks members, names the group and opens it', async () => {
    const { snowdrop } = await boot();
    key({ key: 'n', code: 'KeyN', ctrlKey: true });
    const input = await screen.findByRole('combobox', { name: 'Name, username or number' });
    expect(input).toBeTruthy();
    await click(await screen.findByRole('option', { name: /New group/u }));
    const d = await findAnyDialog({ name: 'New group' });
    await noAxe(d);
    const boxes = within(d).getAllByRole('checkbox');
    await click(boxes[0]!);
    await click(boxes[1]!);
    await click(within(d).getByRole('button', { name: 'Next' }));
    const named = await findAnyDialog({ name: 'Name this group' });
    await noAxe(named);
    const create = within(named).getByRole<HTMLButtonElement>('button', { name: 'Create group' });
    expect(create.disabled).toBe(true);
    act(() => {
      fireEvent.change(within(named).getByRole('textbox', { name: /Group name/u }), {
        target: { value: 'Fresh group' },
      });
    });
    await click(create);
    await waitFor(() => {
      expectNoDialog();
    });
    const made = Object.values(snowdrop.stores.conversations.getState().byId).find(
      (c) => c.title === 'Fresh group',
    )!;
    expect(made.memberIds).toHaveLength(3);
    expect(snowdrop.stores.ui.getState().selectedConversationBySpace[HOME]).toBe(made.id);
  });

  it('can go back to the members step', async () => {
    const { snowdrop } = await boot();
    await openModal(snowdrop, 'newGroup', {});
    const d = await dialog();
    await click(within(d).getByRole('button', { name: /^Next/u }));
    await click(within(await findAnyDialog()).getByRole('button', { name: 'Back' }));
    expect(await findAnyDialog({ name: 'New group' })).toBeTruthy();
  });
});
