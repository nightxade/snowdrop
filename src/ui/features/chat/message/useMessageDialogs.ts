import type { Message, MessageId } from '@/core/domain';
import { conversationFocusPolicyActive, useSnowdrop } from '@/ui/hooks';
import { useChatController } from '../ChatController';
import { useRowState } from '../list/rowState';
import * as act from './actions';

export interface MessageDialogCallbacks {
  /** Asks first; a surface that skips the question (Ctrl+Shift) calls `runDelete` instead. */
  confirmDelete: (kind: act.DeleteKind) => void;
  /** Deletes now, then settles keyboard focus. */
  runDelete: (kind: act.DeleteKind) => void;
  openDetails: () => void;
  requestEndPoll: () => void;
  /** Asks first, always: pin (true) or unpin (false) is seen by everyone in the chat. */
  requestPin: (pin: boolean) => void;
  openStickerPack: () => void;
  openCustomEmoji: (name: string) => void;
  openPollVotes: () => void;
}

/** Opens the dialogs about one message (`MessageDialogs` shows them), or deletes it at once. */
export function useMessageDialogs(m: Message | undefined): MessageDialogCallbacks {
  const rows = useRowState();
  const runDelete = useRunDelete(m);
  const subject = m && { messageId: m.id, conversationId: m.conversationId };
  const open = (kind: 'details' | 'end-poll' | 'poll-votes' | 'sticker-pack') => () => {
    if (subject) rows.setDialog({ ...subject, kind });
  };
  return {
    confirmDelete: (how) => {
      if (subject) rows.setDialog({ ...subject, kind: 'delete', how });
    },
    runDelete,
    openDetails: open('details'),
    requestEndPoll: open('end-poll'),
    requestPin: (pin) => {
      if (subject) rows.setDialog({ ...subject, kind: 'pin', pin });
    },
    openStickerPack: open('sticker-pack'),
    openCustomEmoji: (name) => {
      if (subject) rows.setDialog({ ...subject, kind: 'emoji', name });
    },
    openPollVotes: open('poll-votes'),
  };
}

/** The message's row, if the list is showing it. */
export function rowElement(id: MessageId): HTMLElement | null {
  return document.querySelector<HTMLElement>(
    `[data-snowdrop="message-log"] [data-message-id="${CSS.escape(id)}"]`,
  );
}

export function useRunDelete(m: Message | undefined): (kind: act.DeleteKind) => void {
  const app = useSnowdrop();
  const chat = useChatController();
  const rows = useRowState();
  /**
   * After a delete, keep the keyboard somewhere sensible: the next message, else the previous one,
   * else the composer (with Vim's navigation keys on, the message list: M11).
   */
  const focusAfterDelete = (row: HTMLElement | null) => {
    const all = [
      ...(row
        ?.closest('[data-snowdrop="message-log"]')
        ?.querySelectorAll<HTMLElement>('[data-roving-item]') ?? []),
    ];
    const at = row ? all.indexOf(row) : -1;
    const around = [all[at + 1], all[at - 1]];
    // After the confirm dialog has closed and restored its own focus.
    setTimeout(() => {
      const target =
        at === -1 ? undefined : around.find((el) => el?.isConnected && el.dataset.messageId);
      const id = target?.dataset.messageId as MessageId | undefined;
      if (target && id) {
        rows.setActive(id);
        target.focus();
      } else if (conversationFocusPolicyActive()) chat.navigation?.focus();
      else chat.focusComposer();
    }, 60);
  };
  return (kind) => {
    if (!m) return;
    const row = rowElement(m.id);
    if (kind === 'everyone') act.deleteForEveryone(app, m);
    else if (kind === 'admin') act.adminDelete(app, m);
    else act.deleteForMe(app, m);
    focusAfterDelete(row);
  };
}
