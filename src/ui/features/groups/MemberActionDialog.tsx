import { useEffect, useRef } from 'react';
import { useStore } from 'zustand';
import type { GroupChange } from '@/core/backend';
import type { Conversation, ConversationId } from '@/core/domain';
import { stripBidiControls } from '@/core/lib';
import {
  type GroupMemberAction,
  memberListTabStop,
  memberRowButton,
  pendingRowControl,
} from '@/ui/features/conversation';
import { useSnowdrop } from '@/ui/hooks';
import { ConfirmDialog } from '@/ui/primitives';
import { useCloseWhenImpossible } from './useCloseWhenImpossible';
import { nameOf, useGroup } from './useGroup';

interface Copy {
  title: (who: string) => string;
  body: (who: string, group: string) => string;
  confirm: string;
  busy: string;
  danger: boolean;
  change: (id: string) => GroupChange;
}

const COPY: Record<GroupMemberAction, Copy> = {
  remove: {
    title: (who) => `Remove ${who} from the group?`,
    body: (who, group) => `${who} will be removed from “${group}”.`,
    confirm: 'Remove from group',
    busy: 'Removing…',
    danger: true,
    change: (id) => ({ removeMemberIds: [id] }),
  },
  'make-admin': {
    title: (who) => `Make ${who} an admin?`,
    body: (who) => `${who} will be able to edit this group and its members.`,
    confirm: 'Make admin',
    busy: 'Saving…',
    danger: false,
    change: (id) => ({ addAdminIds: [id] }),
  },
  'remove-admin': {
    title: (who) => `Remove ${who} as admin?`,
    body: (who) => `${who} will stay in the group but can no longer manage it.`,
    confirm: 'Remove as admin',
    busy: 'Saving…',
    danger: true,
    change: (id) => ({ removeAdminIds: [id] }),
  },
  approve: {
    title: (who) => `Approve request from ${who}?`,
    body: (who, group) => `${who} will join “${group}” and see new messages.`,
    confirm: 'Approve request',
    busy: 'Approving…',
    danger: false,
    change: (id) => ({ addMemberIds: [id] }),
  },
  deny: {
    title: (who) => `Deny request from ${who}?`,
    body: (who, group) => `${who} will not join “${group}”.`,
    confirm: 'Deny request',
    busy: 'Denying…',
    danger: true,
    change: (id) => ({ removeMemberIds: [id] }),
  },
  revoke: {
    title: (who) => `Revoke the invite for ${who}?`,
    body: (who, group) => `${who} will no longer be able to join “${group}” with that invite.`,
    confirm: 'Revoke invite',
    busy: 'Revoking…',
    danger: true,
    change: (id) => ({ removeMemberIds: [id] }),
  },
};

/** Whether the action still makes sense for that person, as the group stands now. */
function applies(
  group: Conversation | undefined,
  memberId: string,
  action: GroupMemberAction,
): boolean {
  if (!group) return false;
  const member = group.memberIds.includes(memberId);
  switch (action) {
    case 'remove':
      return member;
    case 'make-admin':
      return member && !group.adminIds.includes(memberId);
    case 'remove-admin':
      return member && group.adminIds.includes(memberId);
    case 'approve':
    case 'deny':
      return group.requestingMemberIds?.includes(memberId) ?? false;
    case 'revoke':
      return group.pendingMemberIds?.includes(memberId) ?? false;
  }
}

const GONE: Record<GroupMemberAction, string> = {
  remove: 'That person is no longer in this group.',
  'make-admin': 'That person is no longer in this group, or is already an admin.',
  'remove-admin': 'That person is no longer in this group, or is no longer an admin.',
  approve: 'That request is no longer there.',
  deny: 'That request is no longer there.',
  revoke: 'That invite is no longer there.',
};

/** Asks before one person-level admin action (remove, promote, demote, approve, deny, revoke), then does it. */
export function MemberActionDialog({
  conversationId,
  memberId,
  action,
  onClose,
}: {
  conversationId: ConversationId;
  memberId: string;
  action: GroupMemberAction;
  onClose: () => void;
}) {
  const app = useSnowdrop();
  const { group, canManage } = useGroup(conversationId);
  useCloseWhenImpossible(canManage, onClose);
  // Its own action is running: the change it makes is not a reason to close it, it shows the result.
  const acting = useRef(false);
  const stands = applies(group, memberId, action);
  useCloseWhenImpossible(stands, onClose, { message: GONE[action], acting });
  // For a request or an invite that is answered: the rows after it, as they were while it was there.
  const following = useRef<string[]>([]);
  useEffect(() => {
    if (!group || !stands || (action !== 'approve' && action !== 'deny' && action !== 'revoke'))
      return;
    const order = [
      ...(canManage ? (group.requestingMemberIds ?? []) : []),
      ...(group.pendingMemberIds ?? []),
    ];
    following.current = order.slice(order.indexOf(memberId) + 1);
  }, [group, stands, action, canManage, memberId]);
  const contacts = useStore(app.stores.contacts, (s) => s.byId);
  if (!group) return null;
  const copy = COPY[action];
  const who = stripBidiControls(nameOf(contacts, memberId));
  return (
    <ConfirmDialog
      title={copy.title(who)}
      description={copy.body(who, stripBidiControls(group.title))}
      confirmLabel={copy.confirm}
      busyLabel={copy.busy}
      danger={copy.danger}
      disabled={!canManage || !stands}
      run={async () => {
        acting.current = true;
        try {
          return await app.groups.update(conversationId, copy.change(memberId));
        } finally {
          acting.current = false;
        }
      }}
      returnFocus={() => {
        if (action !== 'approve' && action !== 'deny' && action !== 'revoke') return undefined;
        // The row that was answered is gone, and with it the button that opened this: on to the
        // next request or invite, else the person it made a member, else the list's tab stop.
        if (pendingRowControl(memberId)) return undefined;
        for (const id of following.current) {
          const next = pendingRowControl(id);
          if (next) return next;
        }
        return memberRowButton(memberId) ?? memberListTabStop() ?? undefined;
      }}
      onClose={onClose}
    />
  );
}
