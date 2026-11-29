/**
 * listContacts / listGroups results → domain contacts and conversations, and
 * the diff that turns a group update into a readable system line.
 *
 * Group-update envelopes don't say *what* changed (signal-cli only reports
 * `groupInfo.type = "UPDATE"`), so we re-list the group and compare with what
 * we knew before.
 */
import {
  colorForId,
  directConversationId,
  groupConversationId,
  type Contact,
  type Conversation,
  type GroupMemberLabel,
  type GroupPermission,
} from '@/core/domain';
import { stripInvisible } from '@/core/lib';
import { addressId, type WireContact, type WireGroup } from '../wire';

/**
 * Text another person chose (a name, title, description, label), cleaned once
 * here at ingestion of bidi controls and invisible characters, so every
 * plain-text surface (notifications, system lines) is safe; undefined when
 * nothing visible is left.
 */
const visible = (value: string | undefined): string | undefined => {
  const cleaned = value === undefined ? '' : stripInvisible(value).trim();
  return cleaned === '' ? undefined : cleaned;
};

const joinName = (...parts: (string | undefined)[]): string =>
  parts
    .map(visible)
    .filter((p): p is string => p !== undefined)
    .join(' ')
    .trim();

/** Signal's display-name precedence: nickname → contact name → profile name → number. */
export function toContact(c: WireContact, selfId: string): Contact | null {
  const id = addressId(c.uuid, c.number);
  if (!id) return null;
  const nickname = visible(c.nickName) ?? joinName(c.nickGivenName, c.nickFamilyName);
  const contactName = visible(c.name) ?? joinName(c.givenName, c.familyName);
  const profileName = joinName(c.profile?.givenName, c.profile?.familyName);
  const name =
    nickname || contactName || profileName || c.number || visible(c.username) || 'Unknown';
  const given = visible(c.profile?.givenName);
  const family = visible(c.profile?.familyName);
  const about = visible(c.profile?.about);
  const aboutEmoji = visible(c.profile?.aboutEmoji);
  const contact: Contact = { id, name, color: colorForId(id) };
  if (c.number) contact.number = c.number;
  if (profileName) contact.profileName = profileName;
  if (given) contact.profileGivenName = given;
  if (family) contact.profileFamilyName = family;
  if (about) contact.about = about;
  if (aboutEmoji) contact.aboutEmoji = aboutEmoji;
  if (c.profile?.hasAvatar === true) {
    contact.hasAvatar = true;
    if (c.profile.lastUpdateTimestamp) contact.avatarVersion = c.profile.lastUpdateTimestamp;
  }
  if (c.isBlocked) contact.blocked = true;
  if (c.isHidden) contact.hidden = true;
  if (c.unregistered) contact.unregistered = true;
  if (c.profileSharing) contact.profileSharing = true;
  // A name from the contact sync is one the user (or their address book) gave
  // the person; the profile name is the one the person chose for themselves.
  if (nickname || contactName) contact.inContacts = true;
  if (id === selfId) contact.isSelf = true;
  return contact;
}

const permissionOf = (name: string | undefined): GroupPermission =>
  name === 'ONLY_ADMINS' ? 'only-admins' : 'every-member';

/** Sorted and de-duplicated: signal-cli lists these from a set, in no stable order. */
function addressIds(
  addresses: readonly { uuid?: string | undefined; number?: string | undefined }[],
  resolve: (id: string) => string,
): string[] {
  const ids = addresses.flatMap((a) => {
    const id = addressId(a.uuid, a.number);
    return id ? [resolve(id)] : [];
  });
  return [...new Set(ids)].sort();
}

export function toGroupConversation(
  g: WireGroup,
  resolve: (id: string) => string,
  lastActivityAt: number,
): Conversation {
  const members = g.members.flatMap((m) => {
    const id = addressId(m.uuid, m.number);
    return id ? [{ id: resolve(id), isAdmin: m.isAdmin === true }] : [];
  });
  let adminIds = members.filter((m) => m.isAdmin).map((m) => m.id);
  if (adminIds.length === 0) {
    adminIds = g.admins.flatMap((a) => {
      const id = addressId(a.uuid, a.number);
      return id ? [resolve(id)] : [];
    });
  }
  const conv: Conversation = {
    id: groupConversationId(g.id),
    kind: 'group',
    title: visible(g.name) ?? 'Unnamed group',
    memberIds: members.map((m) => m.id),
    adminIds,
    expireTimerSec: g.messageExpirationTime,
    lastActivityAt,
  };
  const description = visible(g.description);
  if (description) conv.description = description;
  if (g.isBlocked) conv.blocked = true;
  // Each of these is only set when the daemon reported it, so an older
  // signal-cli reads as "unknown" rather than as "no pending invites".
  if (g.pendingMembers) conv.pendingMemberIds = addressIds(g.pendingMembers, resolve);
  if (g.requestingMembers) conv.requestingMemberIds = addressIds(g.requestingMembers, resolve);
  if (g.banned) conv.bannedIds = addressIds(g.banned, resolve);
  if (g.permissionAddMember || g.permissionEditDetails || g.permissionSendMessage) {
    conv.permissions = {
      addMember: permissionOf(g.permissionAddMember),
      editDetails: permissionOf(g.permissionEditDetails),
      sendMessages: permissionOf(g.permissionSendMessage),
    };
  }
  if (g.groupInviteLink) conv.inviteLink = g.groupInviteLink;
  const labels: Record<string, GroupMemberLabel> = {};
  for (const m of g.members) {
    const id = addressId(m.uuid, m.number);
    const emoji = visible(m.labelEmoji);
    const label = visible(m.label);
    if (!id || (!label && !emoji)) continue;
    labels[resolve(id)] = {
      ...(emoji ? { emoji } : {}),
      ...(label ? { label } : {}),
    };
  }
  if (Object.keys(labels).length > 0) conv.memberLabels = labels;
  return conv;
}

export function toDirectConversation(
  peerId: string,
  selfId: string,
  contact: Contact | undefined,
  expireTimerSec: number,
  lastActivityAt: number,
): Conversation {
  return {
    id: directConversationId(peerId),
    kind: 'direct',
    title: peerId === selfId ? 'Note to Self' : (contact?.name ?? peerId),
    memberIds: peerId === selfId ? [selfId] : [selfId, peerId],
    adminIds: [],
    expireTimerSec,
    lastActivityAt,
  };
}

export { describeGroupChange, timerSentence } from '../../groupLines';
