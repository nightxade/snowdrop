import { useEffect, useState } from 'react';
import { useStore } from 'zustand';
import type { Message } from '@/core/domain';
import { messagesSelectors } from '@/core/stores';
import { useSnowdrop } from '@/ui/hooks';
import { useCanSendInto } from '@/ui/features/conversation';
import { useRowDialog, useRowState, type RowDialog } from '../list/rowState';
import * as act from './actions';
import { ConfirmDelete } from './ConfirmDelete';
import { ConfirmEndPoll } from './ConfirmEndPoll';
import { ConfirmPin } from './ConfirmPin';
import { CustomEmojiDialog } from './CustomEmojiPopover';
import { MessageDetails } from './MessageDetails';
import { PollVotesDialog } from './PollCard';
import { StickerPackDialog } from './StickerPackDialog';
import { rowElement, useRunDelete } from './useMessageDialogs';

/**
 * The dialog a message row opened (delete, pin or end-poll question, details, poll votes, sticker
 * pack, custom emoji). One for the whole list: it outlives the row, which goes when scrolled away.
 */
export function MessageDialogs() {
  const dialog = useRowDialog();
  const { stores } = useSnowdrop();
  const stored = useStore(stores.messages, (s) =>
    dialog ? messagesSelectors.message(dialog.conversationId, dialog.messageId)(s) : undefined,
  );
  // As in the row: while a sending message is swapped for its sent version there is a render with
  // neither; the list then points the dialog at the new one, or closes it if the message is gone.
  const [last, setLast] = useState(stored);
  if (stored !== last && (stored || !dialog)) setLast(stored);
  const m = stored ?? last;
  return dialog && m ? <OpenDialog dialog={dialog} message={m} /> : null;
}

/** Whether the dialog still has something to ask or show. */
function applies(dialog: RowDialog, m: Message, canSend: boolean): boolean {
  // Deleted for everyone (here or on another device): nothing to delete for everyone, pin or give
  // details of. The questions that send into the chat also go when it is blocked or left meanwhile.
  const gone = m.deleted === true;
  switch (dialog.kind) {
    case 'delete':
      return dialog.how === 'me' || (canSend && !gone);
    case 'pin':
      // Already as asked: pinned (or unpinned) meanwhile.
      return canSend && !gone && (m.pinned === true) !== dialog.pin;
    case 'details':
      return !gone;
    case 'end-poll':
      return canSend && m.poll !== undefined && !m.poll.ended;
    case 'poll-votes':
      return m.poll !== undefined;
    case 'sticker-pack':
      return m.sticker !== undefined;
    case 'emoji':
      return m.customEmoji?.some((d) => d.name === dialog.name) === true;
  }
}

function OpenDialog({ dialog, message: m }: { dialog: RowDialog; message: Message }) {
  const app = useSnowdrop();
  const rows = useRowState();
  const runDelete = useRunDelete(m);
  const canSend = useCanSendInto(m.conversationId);
  const close = () => {
    rows.setDialog(null);
  };
  const onOpenChange = (open: boolean) => {
    if (!open) close();
  };
  const shown = applies(dialog, m, canSend);
  // Closed for good: it does not come back when, say, the chat is unblocked.
  useEffect(() => {
    if (!shown && rows.dialog === dialog) rows.setDialog(null);
  }, [shown, rows, dialog]);
  if (!shown) return null;

  switch (dialog.kind) {
    case 'delete':
      return (
        <ConfirmDelete
          kind={dialog.how}
          message={m}
          onConfirm={() => {
            runDelete(dialog.how);
            close();
          }}
          onCancel={close}
        />
      );
    case 'pin':
      return (
        <ConfirmPin
          pin={dialog.pin}
          message={m}
          onConfirm={() => {
            close();
            act.setPinned(app, m, dialog.pin);
          }}
          onCancel={close}
        />
      );
    case 'details':
      return <MessageDetails message={m} onOpenChange={onOpenChange} />;
    case 'poll-votes':
      return m.poll ? (
        <PollVotesDialog
          poll={m.poll}
          conversationId={m.conversationId}
          onEnd={
            act.permissionsFor(app, m).canEndPoll
              ? () => {
                  rows.setDialog({
                    messageId: m.id,
                    conversationId: m.conversationId,
                    kind: 'end-poll',
                  });
                }
              : undefined
          }
          onOpenChange={onOpenChange}
        />
      ) : null;
    case 'end-poll':
      return m.poll ? (
        <ConfirmEndPoll
          question={m.poll.question}
          onConfirm={() => {
            close();
            void act.endPoll(app, m);
          }}
          onCancel={close}
        />
      ) : null;
    case 'sticker-pack':
      return m.sticker ? (
        <StickerPackDialog
          conversationId={m.conversationId}
          sticker={m.sticker}
          onOpenChange={onOpenChange}
          // The sticker button isn't always focused after a click (WebKit), so name it.
          returnFocus={() => {
            const row = rowElement(m.id);
            return row?.querySelector<HTMLElement>('[data-open-attachment]') ?? row;
          }}
        />
      ) : null;
    case 'emoji': {
      const delivery = m.customEmoji?.find((d) => d.name === dialog.name);
      return delivery ? (
        <CustomEmojiDialog
          conversationId={m.conversationId}
          delivery={delivery}
          onOpenChange={onOpenChange}
        />
      ) : null;
    }
  }
}
