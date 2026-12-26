import { test } from 'vitest';
import {
  canAddMembers,
  canEditGroupInfo,
  canEditMessage,
  canManageGroup,
  canSendToGroup,
  changeRefusal,
  editRefusal,
  isConversationAccepted,
  isConversationBlocked,
  isEditableContent,
  isForwardable,
  isForwardEditable,
  isGroupAdmin,
  isGroupMember,
  isNoteToSelf,
  isTooOldToEdit,
  isTrustedContact,
  isWithinDeleteWindow,
  messagePermissions,
  messageRequestState,
  mustChooseNewAdmin,
  normalizeGroupDescription,
  normalizeGroupTitle,
  retryCopy,
  sendRefusal,
  type Contact,
  type Conversation,
  type Message,
} from '@/core/domain';
import { contact, conversation, DAY_MS, message, NOW, PEOPLE } from './fixtures';
import { golden, Random } from './golden';

const many = <T>(n: number, make: () => T): T[] => Array.from({ length: n }, make);

/** A message more likely than not to be one that actions apply to. */
function actionable(random: Random, chat: Conversation | null): Message {
  const m = message(random);
  if (chat && random.chance(0.7)) m.conversationId = chat.id;
  if (random.chance(0.6)) {
    m.kind = 'normal';
    delete m.deleted;
    if (random.chance(0.7)) delete m.sticker;
    if (random.chance(0.7)) delete m.poll;
    if (random.chance(0.6)) m.attachments = [];
    if (random.chance(0.7)) m.body = 'hi';
  }
  return m;
}

const selfId = (random: Random) => random.pick([null, 'me', 'me', 'me', 'ana']);
const when = (random: Random) =>
  NOW + random.pick([-DAY_MS - 1, -1000, 0, 1000, DAY_MS - 1000, DAY_MS, 2 * DAY_MS]);

function chat(random: Random): Conversation {
  const c = conversation(random);
  if (random.chance(0.5)) c.memberIds = [...c.memberIds, 'me'];
  if (random.chance(0.3)) c.adminIds = [...c.adminIds, 'me'];
  return c;
}

const contacts = (random: Random): Contact[] =>
  PEOPLE.filter(() => random.chance(0.6)).map((id) => contact(random, id));

const lookup = (list: Contact[]) => (id: string) => list.find((c) => c.id === id);

test('editing', () => {
  const random = new Random(40);
  const cases = many(900, () => ({
    message: actionable(random, null),
    selfId: selfId(random),
    now: when(random),
  }));
  golden('domain', 'editing', cases, ({ message: m, selfId: me, now }) => ({
    note: isNoteToSelf(m.conversationId, me),
    content: isEditableContent(m, { selfId: me, now }),
    edit: canEditMessage(m, { selfId: me, now }),
    refusal: editRefusal(m, { selfId: me, now }) ?? null,
    tooOld: isTooOldToEdit(m, now, me),
    deletable: isWithinDeleteWindow(m, now, me),
    forwardable: isForwardable(m),
    forwardEditable: isForwardEditable(m),
    retry: retryCopy(m),
  }));
});

test('actions', () => {
  const random = new Random(41);
  const cases = many(1200, () => {
    const c = random.chance(0.1) ? null : chat(random);
    const accepted = random.chance(0.7);
    return {
      message: actionable(random, c),
      facts: {
        selfId: selfId(random),
        conversation: c,
        accepted,
        blocked: !accepted && random.chance(0.5),
        capabilities: {
          pin: random.chance(0.7),
          adminDelete: random.chance(0.7),
          polls: random.chance(0.7),
        },
        now: when(random),
      },
    };
  });
  golden('domain', 'permissions', cases, (it) =>
    messagePermissions(it.message, {
      ...it.facts,
      conversation: it.facts.conversation ?? undefined,
    }),
  );
});

test('groups and requests', () => {
  const random = new Random(42);
  const cases = many(700, () => ({
    conversation: random.chance(0.08) ? null : chat(random),
    selfId: selfId(random),
    contacts: contacts(random),
    acceptedHere: random.chance(0.15),
  }));
  golden('domain', 'group_roles', cases, (it) => {
    const c = it.conversation ?? undefined;
    return {
      member: isGroupMember(c, it.selfId),
      admin: isGroupAdmin(c, it.selfId),
      editInfo: canEditGroupInfo(c, it.selfId),
      addMembers: canAddMembers(c, it.selfId),
      manage: canManageGroup(c, it.selfId),
      send: canSendToGroup(c, it.selfId),
      newAdmin: mustChooseNewAdmin(c, it.selfId),
      sendRefusal: sendRefusal(c, lookup(it.contacts), it.selfId) ?? null,
      changeRefusal: changeRefusal(c, lookup(it.contacts)) ?? null,
    };
  });
  golden(
    'domain',
    'message_requests',
    cases.filter((it) => it.conversation),
    (it) => {
      const c = it.conversation!;
      const facts = {
        selfId: it.selfId,
        contact: lookup(it.contacts),
        acceptedHere: it.acceptedHere,
      };
      return {
        blocked: isConversationBlocked(c, facts.contact),
        accepted: isConversationAccepted(c, facts),
        state: messageRequestState(c, facts),
        trusted: it.contacts.map(isTrustedContact),
      };
    },
  );
  const titles = ['', ' a \r\n\r b\n', '\ufeffx\u0085', 'a\u2028b', '  ', '\u00a0y\u3000'];
  golden('domain', 'group_text', titles, (t) => ({
    title: normalizeGroupTitle(t),
    description: normalizeGroupDescription(t),
  }));
});
