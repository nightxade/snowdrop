/**
 * The quick reply and quick edit keys: step a reply (Mod+↑ / Mod+↓) or an edit (Mod+Shift+↑ /
 * Mod+Shift+↓) through the messages of the open chat without leaving the composer or the list.
 *
 * "Older" and "newer" walk the loaded window, skipping what R and E refuse (system lines, deleted
 * or failed messages, a chat that cannot send, someone else's message, one past the 24 hour edit
 * window). The rules are the ones the message's own actions use (`permissionsFor`).
 */
import { uiSelectors } from '@/core/stores';
import type { ConversationId, Message, MessageId } from '@/core/domain';
import { describeFocus, type AppServices } from '@/ui/hooks';
import type { ChatController } from './ChatController';
import * as act from './message/actions';

export type QuickStep = 'older' | 'newer';

/** Where the keys work: focus in the composer or the message list (rows, their controls, the inline editor). */
const CHAT_FOCUS = '[data-message-scroller], [data-snowdrop="composer"]';

/**
 * Whether the quick keys may run now: a conversation is open, focus is in its composer or message
 * list, nothing modal (a dialog, a menu, a picker, the composer's suggestions) owns the keyboard,
 * and a voice message is not being recorded.
 */
export function quickKeysAvailable(app: AppServices): boolean {
  const ui = app.stores.ui.getState();
  if (uiSelectors.selectedConversation(ui) === null) return false;
  if (describeFocus(document, ui.modal !== null).overlay) return false;
  // The recorder owns Escape wherever focus is while it runs.
  if (document.querySelector('[data-owns-escape="always"]')) return false;
  const active = document.activeElement;
  return active instanceof Element && active.closest(CHAT_FOCUS) !== null;
}

/** The next message from `from` in `direction` (-1 older, 1 newer) that `accept` takes. */
function walk(
  ordered: readonly Message[],
  from: number,
  direction: 1 | -1,
  accept: (m: Message) => boolean,
): Message | undefined {
  for (let i = from + direction; i >= 0 && i < ordered.length; i += direction) {
    const m = ordered[i];
    if (m && accept(m)) return m;
  }
  return undefined;
}

/** The loaded messages of the open chat, oldest first. */
function loaded(app: AppServices, conversationId: ConversationId): Message[] {
  const w = app.stores.messages.getState().windows[conversationId];
  if (!w) return [];
  const out: Message[] = [];
  for (const id of w.ids) {
    const m = w.byId[id];
    if (m) out.push(m);
  }
  return out;
}

/** Scrolls the message into view when it is off screen (it is left alone when it can be seen). */
function scrollIntoViewIfHidden(
  chat: ChatController,
  conversationId: ConversationId,
  id: MessageId,
): void {
  const scroller = document.querySelector('[data-message-scroller]');
  const row = scroller?.querySelector(`[data-message-id="${CSS.escape(id)}"]`);
  if (scroller && row) {
    const view = scroller.getBoundingClientRect();
    const box = row.getBoundingClientRect();
    const whole = box.top >= view.top && box.bottom <= view.bottom;
    // A message taller than the list can never fit: seeing part of it is on screen.
    const tall = box.height > view.height && box.top < view.bottom && box.bottom > view.top;
    if (whole || tall) return;
  }
  void chat.reveal(conversationId, id, { flash: false });
}

/**
 * Mod+↑ / Mod+↓. With no reply pending, ↑ starts one to the newest message that can be replied to;
 * then ↑ moves it to the next older one and ↓ to the next newer one, and ↓ past the newest
 * cancels it. ↑ at the oldest loaded message loads older history and stays. What is typed in the
 * composer is untouched.
 */
export function quickReply(app: AppServices, chat: ChatController, step: QuickStep): void {
  const { ui } = app.stores;
  const conversationId = uiSelectors.selectedConversation(ui.getState());
  if (conversationId === null) return;
  const ordered = loaded(app, conversationId);
  const canReply = (m: Message) => act.permissionsFor(app, m).canReply;
  const current = ui.getState().replyTo[conversationId];
  const at = current === undefined ? -1 : ordered.findIndex((m) => m.id === current);
  let target: Message | undefined;
  if (step === 'older') {
    // From nothing (or a message no longer loaded) the walk starts at the newest.
    target = walk(ordered, at < 0 ? ordered.length : at, -1, canReply);
    if (!target) {
      // Already at the oldest one that can be replied to: ask for older history, as ↑ on the list does.
      if (at >= 0) chat.navigation?.loadOlder();
      return;
    }
  } else {
    if (at < 0) return;
    target = walk(ordered, at, 1, canReply);
    if (!target) {
      ui.getState().setReplyTo(conversationId, null);
      return;
    }
  }
  act.reply(app, chat, target);
  scrollIntoViewIfHidden(chat, conversationId, target.id);
}

/**
 * Mod+Shift+↑ / Mod+Shift+↓. With no edit open, ↑ starts editing the newest message the edit
 * rules allow; then ↑ / ↓ move to the next older / newer editable one (the text typed in the
 * edit being left is kept for when it is edited again), and ↓ past the newest closes the edit,
 * also keeping what was typed. ↑ at the oldest one stays.
 */
export function quickEdit(app: AppServices, chat: ChatController, step: QuickStep): void {
  const { ui } = app.stores;
  const conversationId = uiSelectors.selectedConversation(ui.getState());
  if (conversationId === null) return;
  const ordered = loaded(app, conversationId);
  const canEdit = (m: Message) => act.permissionsFor(app, m).canEdit;
  const open = ui.getState().editing;
  const current = open?.conversationId === conversationId ? open.messageId : undefined;
  const at = current === undefined ? -1 : ordered.findIndex((m) => m.id === current);
  let target: Message | undefined;
  if (step === 'older') {
    target = walk(ordered, at < 0 ? ordered.length : at, -1, canEdit);
    if (!target) return;
  } else {
    if (current === undefined) return;
    target = at < 0 ? undefined : walk(ordered, at, 1, canEdit);
    if (!target) {
      endEdit(chat, app, current);
      return;
    }
  }
  if (!act.startEdit(app, target)) return;
  scrollIntoViewIfHidden(chat, conversationId, target.id);
}

/**
 * Closes the open edit, keeping its typed text. Focus that was in its editor goes where closing
 * it any other way sends it (the composer, or the message list with Vim's navigation keys on);
 * focus elsewhere stays.
 */
function endEdit(chat: ChatController, app: AppServices, messageId: MessageId): void {
  const active = document.activeElement;
  const inEditor =
    active instanceof Element &&
    active.closest('[data-message-id]')?.getAttribute('data-message-id') === messageId;
  app.stores.ui.getState().closeEditingKeepingDraft();
  if (inEditor) chat.focusAfterPanel();
}
