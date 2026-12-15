/**
 * What the user may do with one message: the single place every surface that
 * offers an action (keyboard and command layers, the context menu, the hover
 * bar, poll cards) asks, so they cannot disagree. Pure: it reads only what it
 * is handed.
 */
import { isForwardable } from './forward';
import { canSendToGroup } from './groups';
import { isPendingMessageId } from './ids';
import { canEditMessage, isWithinDeleteWindow } from './editing';
import { isConversationBlocked } from './messageRequests';
import type { Contact, Conversation, Message } from './types';

/**
 * Why nothing can be sent into this conversation right now, or undefined when something can: it is
 * blocked, a group the user left, or an announcement group the user may not write in. One rule for
 * the services (checked at the moment of sending) and for what the UI offers. A message request is
 * not refused: writing to one accepts it. An unknown conversation is not refused either.
 */
export function sendRefusal(
  conversation:
    | (Pick<Conversation, 'id' | 'kind' | 'adminIds' | 'memberIds'> &
        Partial<Pick<Conversation, 'left' | 'permissions' | 'blocked'>>)
    | undefined,
  contact: (id: string) => Contact | undefined,
  selfId: string | null,
): string | undefined {
  if (!conversation) return undefined;
  const refused = changeRefusal(conversation, contact);
  if (refused !== undefined) return refused;
  if (!canSendToGroup(conversation, selfId)) return 'Only admins can send messages in this group.';
  return undefined;
}

/**
 * Why the chat's settings (disappearing-messages timer, group name, description) can't be changed
 * for everyone, or undefined: a blocked chat or a group the user left. Unlike `sendRefusal`, an
 * announcement-only group doesn't refuse: who may edit its details is a permission of its own.
 */
export function changeRefusal(
  conversation:
    | (Pick<Conversation, 'id' | 'kind'> & Partial<Pick<Conversation, 'left' | 'blocked'>>)
    | undefined,
  contact: (id: string) => Contact | undefined,
): string | undefined {
  if (!conversation) return undefined;
  if (isConversationBlocked(conversation, contact))
    return 'This chat is blocked. Unblock it to send anything here.';
  if (conversation.kind === 'group' && conversation.left) return 'You left this group.';
  return undefined;
}

export interface MessagePermissions {
  own: boolean;
  failed: boolean;
  pending: boolean;
  /** The chat has a composer to answer in (accepted, and the user may write there). */
  canCompose: boolean;
  /** A failed send can be sent again (Retry, Review safety number): the chat is not blocked, left or read-only. */
  canRetry: boolean;
  /** Reply fills the composer's quote, so it needs one (not a request, blocked or read-only chat). */
  canReply: boolean;
  canEdit: boolean;
  /** Reacting needs a chat that can send, as do edit, pin and delete for everyone. */
  canReact: boolean;
  /** Forwarding needs the message's files, so (like reacting) not before the chat is accepted. */
  canForward: boolean;
  /** There is text to copy. */
  canCopy: boolean;
  /** Delete for me: any message that has gone out (an unsent one is discarded instead). */
  canDelete: boolean;
  /** Our own message, still inside the 24 hour window, and not note-to-self; otherwise delete is for me only. */
  canDeleteForEveryone: boolean;
  canAdminDelete: boolean;
  canPin: boolean;
  /** Message details (times, who it is from or went to, files): any normal message that did not fail. */
  canShowDetails: boolean;
  /** A poll that is open, sent, and one the user may answer. */
  canVotePoll: boolean;
  /** One of the user's own polls that is open and sent. */
  canEndPoll: boolean;
}

export interface MessageActionFacts {
  selfId: string | null;
  conversation:
    | (Pick<Conversation, 'id' | 'kind' | 'adminIds' | 'memberIds'> &
        Partial<Pick<Conversation, 'left' | 'permissions'>>)
    | undefined;
  /** The conversation is accepted (not a message request, not blocked). */
  accepted: boolean;
  /** The user blocked it (also not `accepted`): sending into it is off, forwarding out of it is not. */
  blocked?: boolean;
  capabilities: { pin: boolean; adminDelete: boolean; polls: boolean };
  /** Epoch ms; edit limits depend on it. */
  now: number;
}

/** How a failed send's retry is worded, everywhere it is offered. */
export interface RetryCopy {
  /** What the failed row says. */
  status: string;
  /** The short button beside the status. */
  button: string;
  /** The menu / toolbar label (it carries the warning when there is one). */
  menuLabel: string;
  /** Said when sending again could deliver the message twice. */
  warning?: string;
}

/**
 * A send that timed out may have gone out, so its retry is "Send again" with a
 * warning (`Message.sendUnconfirmed`); any other failure is a plain retry.
 */
export function retryCopy(m: Pick<Message, 'sendUnconfirmed'>): RetryCopy {
  if (m.sendUnconfirmed) {
    return {
      status: 'May have sent',
      button: 'Send again',
      menuLabel: 'Send again (may have sent)',
      warning:
        'No answer came back, so it may have been sent. Sending again could deliver it twice.',
    };
  }
  return { status: 'Failed to send', button: 'Retry', menuLabel: 'Retry sending' };
}

export function messagePermissions(m: Message, facts: MessageActionFacts): MessagePermissions {
  const { selfId, conversation, accepted, blocked = false, capabilities: caps } = facts;
  const own = selfId !== null && m.authorId === selfId;
  const failed = m.status === 'failed' && own;
  const pending = isPendingMessageId(m.id);
  const admin = selfId !== null && (conversation?.adminIds.includes(selfId) ?? false);
  const normal = m.kind === 'normal' && !m.deleted;
  const deletable = isWithinDeleteWindow(m, facts.now, selfId);
  const canCompose = accepted && canSendToGroup(conversation, selfId);
  // What the services refuse: a request is not (writing to it accepts it), a blocked chat is.
  const sendable = !blocked && canSendToGroup(conversation, selfId);
  // Answering or ending a poll needs it to exist for everyone already: unsent and failed ones can't be.
  const openPoll = normal && m.poll !== undefined && m.poll.ended !== true && !pending && !failed;
  return {
    own,
    failed,
    pending,
    canCompose,
    canRetry: failed && sendable,
    canReply: normal && !failed && canCompose,
    // Editing, reacting, pinning and deleting for everyone send something to the other side: not
    // before the user has accepted them (a message request is read-only), and not where the chat
    // cannot send (a group left or announcement-only, a blocked chat).
    canEdit: canCompose && canEditMessage(m, { selfId, now: facts.now }),
    canReact: normal && !failed && canCompose,
    // Forwarding sends elsewhere: a blocked chat's messages can go, a request's (media is held) cannot.
    canForward: (accepted || blocked) && isForwardable(m),
    canCopy: normal && m.body !== '',
    canDelete: !failed,
    canDeleteForEveryone: own && normal && deletable && canCompose,
    canAdminDelete:
      normal &&
      !own &&
      admin &&
      canCompose &&
      conversation?.kind === 'group' &&
      caps.adminDelete &&
      deletable,
    canPin: normal && !failed && canCompose && caps.pin,
    canShowDetails: !failed && normal,
    canVotePoll: openPoll && accepted && caps.polls,
    // The author may end their own poll in a request, but it is sent into the chat: not where that is refused.
    canEndPoll: openPoll && own && caps.polls && sendable,
  };
}
