import { memo, useEffect } from 'react';
import { useStore } from 'zustand';
import { canSendToGroup, type ConversationId } from '@/core/domain';
import { sessionSelectors } from '@/core/stores';
import { useCanSendInto, useMessageRequestState } from '@/ui/features/conversation';
import { useHandOffWhenGone, useStores } from '@/ui/hooks';
import { composerOrMessageList, messageListStop } from '@/ui/primitives';
import { useChatController } from './ChatController';
import { Composer } from './composer/Composer';
import { DropOverlay, useFileDrop } from './DropOverlay';
import { MessagePane } from './MessagePane';
import { GroupNoticeBar } from './request/GroupNoticeBar';
import { MessageRequestBar } from './request/MessageRequestBar';
import styles from './ConversationArea.module.css';

const COMPOSER = '[data-snowdrop="composer"]';
const BAR = '[data-snowdrop="message-request"]';
const EDITOR = '[data-snowdrop="message"] textarea[aria-label="Edit message"]';

/**
 * Whether an element is the composer's: in it, or in a popover or menu opened from it (the sticker
 * picker, the emoji picker, "More options"). Those are portalled out of the composer, but the
 * trigger of an open Radix surface names it in `aria-controls`, so no popover has to say so.
 */
function inComposer(el: Element): boolean {
  if (el.closest(COMPOSER)) return true;
  const id = el.closest('[data-radix-popper-content-wrapper]')?.firstElementChild?.id;
  if (!id) return false;
  const trigger = [...document.querySelectorAll('[aria-controls]')].find(
    (t) => t.getAttribute('aria-controls') === id,
  );
  return trigger?.closest(COMPOSER) != null;
}

/** Messages + composer of the open conversation, with the file drop target over both. */
export const ConversationArea = memo(function ConversationArea({
  conversationId,
}: {
  conversationId: ConversationId;
}) {
  const stores = useStores();
  const chat = useChatController();
  const title = useStore(stores.conversations, (s) => {
    const c = s.byId[conversationId];
    if (!c) return '';
    return c.kind === 'group' ? `#${c.title}` : `@${c.title}`;
  });
  const requestState = useMessageRequestState(conversationId);
  const selfId = useStore(stores.session, sessionSelectors.selfId);
  // An announcement group: only admins can write. Unknown rules mean anyone can.
  const canSend = useStore(stores.conversations, (s) =>
    canSendToGroup(s.byId[conversationId], selfId),
  );
  const left = useStore(stores.conversations, (s) => s.byId[conversationId]?.left === true);
  const writable = requestState === 'accepted' && canSend;
  // An open inline edit is sent into the chat like a message: when the chat is blocked (or left)
  // meanwhile the editor goes with the composer, not left to save into it.
  const canSendInto = useCanSendInto(conversationId);
  const editingHere = useStore(stores.ui, (s) => s.editing?.conversationId === conversationId);
  useEffect(() => {
    if (editingHere && !canSendInto) stores.ui.getState().setEditing(null);
  }, [editingHere, canSendInto, stores]);
  // What had focus at the bottom of the chat is replaced: the composer by a notice or the request
  // bar (made admins-only, left, blocked), a request bar's button by the composer (answered on the
  // phone) or by another bar. Focus goes to the composer if one shows, else the message list, never
  // the page (M15).
  useHandOffWhenGone({
    scope: conversationId,
    identify: (el) => {
      if (inComposer(el)) return 'composer';
      if (el.matches(EDITOR)) return 'editor';
      const button = el.closest(`${BAR} button`);
      return button ? `button:${button.textContent.trim()}` : null;
    },
    stillThere: (id) =>
      id === 'composer'
        ? document.querySelector(COMPOSER) !== null
        : id === 'editor'
          ? document.querySelector(EDITOR) !== null
          : [...document.querySelectorAll(`${BAR} button`)].some(
              (b) => `button:${b.textContent.trim()}` === id,
            ),
    replacement: (gone) =>
      gone === 'composer' || gone === 'editor' ? messageListStop() : composerOrMessageList(),
  });
  const drop = useFileDrop((files) => {
    chat.addFiles(files);
    chat.focusComposer();
  });
  return (
    <div
      className={styles.area}
      data-tui-flatten
      // Nothing can be attached where nothing can be written.
      {...(writable ? drop.handlers : {})}
    >
      <MessagePane conversationId={conversationId} />
      {requestState !== 'accepted' ? (
        <MessageRequestBar conversationId={conversationId} state={requestState} />
      ) : canSend ? (
        <Composer conversationId={conversationId} />
      ) : (
        <GroupNoticeBar reason={left ? 'left' : 'announcement'} />
      )}
      {drop.dragging && writable && <DropOverlay target={title} />}
    </div>
  );
});
