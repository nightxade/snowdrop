import { ShieldAlert } from 'lucide-react';
import { useState } from 'react';
import type { ConversationId, MessageRequestState } from '@/core/domain';
import { uiSelectors, type UiStore } from '@/core/stores';
import { useSnowdrop } from '@/ui/hooks';
import {
  BlockDialog,
  blockedNotice,
  ConversationAvatar,
  formatPhone,
  useConversationView,
  usePeer,
} from '@/ui/features/conversation';
import { Button, Modal } from '@/ui/primitives';
import { useChatController, type ChatController } from '../ChatController';
import styles from './MessageRequestBar.module.css';

type Action = 'accept' | 'delete';
type Confirm = 'delete' | 'block' | 'unblock';

const FAILED: Record<Action, string> = {
  accept: "Couldn't accept this request. Try again.",
  delete: "Couldn't delete this request. Try again.",
};

/**
 * After an answer that turns the bar into the composer (Accept, Unblock), which finishes some time
 * after the click: the composer takes focus only if focus is still where the user left it (on the
 * bar's button, or nowhere because the bar went) and this chat is still the open one. A user who
 * has moved on (opened another chat, clicked a row, is typing elsewhere) keeps their place (M15).
 */
function focusComposerIfLeftHere(
  stores: { ui: UiStore },
  chat: ChatController,
  conversationId: ConversationId,
): void {
  if (uiSelectors.selectedConversation(stores.ui.getState()) !== conversationId) return;
  const at = document.activeElement;
  const left =
    !(at instanceof HTMLElement) ||
    at === document.body ||
    !at.isConnected ||
    at.closest('[data-snowdrop="message-request"]') !== null;
  if (left) chat.focusComposer();
}

/**
 * Stands where the composer would be for a conversation the user hasn't
 * accepted (or blocked), like Signal Desktop: nothing can be written until
 * it is answered. Says who it is, what accepting does, and offers Accept,
 * Delete and Block (Unblock for a blocked one) — Delete and Block ask first.
 * Tab reaches every button; nothing takes focus by itself, so Enter can't
 * answer a request the user only meant to read.
 */
export function MessageRequestBar({
  conversationId,
  state,
}: {
  conversationId: ConversationId;
  state: Exclude<MessageRequestState, 'accepted'>;
}) {
  const { requests, stores } = useSnowdrop();
  const chat = useChatController();
  const view = useConversationView(conversationId);
  const peer = usePeer(view);
  const [busy, setBusy] = useState<Action | null>(null);
  const [failed, setFailed] = useState<Action | null>(null);
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  if (!view) return null;

  const group = view.kind === 'group';
  const name = group ? view.title : (peer?.name ?? view.title);
  const number = !group && peer?.number && peer.number !== name ? formatPhone(peer.number) : null;
  const detail = group
    ? `Group · ${view.memberIds.length} member${view.memberIds.length === 1 ? '' : 's'}`
    : number;

  const run = async (action: Action) => {
    setBusy(action);
    setFailed(null);
    const done = await {
      accept: () => requests.accept(conversationId),
      delete: () => requests.remove(conversationId),
    }[action]();
    setBusy(null);
    if (!done) setFailed(action);
    // The composer replaces this bar once the chat is accepted.
    else if (action === 'accept')
      window.setTimeout(() => {
        focusComposerIfLeftHere(stores, chat, conversationId);
      }, 0);
  };
  const working = busy !== null;

  const copy =
    state === 'blocked'
      ? blockedNotice({ group, name })
      : group
        ? "Nobody you know is in this group. If you accept, its members will see your name and photo, and will know when you've read their messages."
        : "If you accept, they will see your name and photo, and will know when you've read their messages. Photos and files from them stay hidden until you do.";

  return (
    <section
      className={styles.bar}
      data-snowdrop="message-request"
      data-pane-title={state === 'blocked' ? 'blocked' : 'message request'}
      data-state={state}
      aria-label={state === 'blocked' ? 'Blocked conversation' : 'Message request'}
    >
      <div className={styles.who} data-part="who">
        <span className={styles.avatar} data-part="avatar">
          <ConversationAvatar conversation={view} size={32} revealable />
        </span>
        <span className={styles.identity} data-part="identity">
          <strong className={styles.name}>
            <bdi>{name}</bdi>
          </strong>
          {detail && <span className={styles.detail}>{detail}</span>}
        </span>
        {state === 'request' && (
          <span className={styles.warning}>
            <ShieldAlert size={14} aria-hidden />
            Review before you accept
          </span>
        )}
      </div>
      <p className={styles.copy}>{copy}</p>
      {failed && (
        <p className={styles.error} role="alert">
          {FAILED[failed]}
        </p>
      )}
      <div className={styles.actions}>
        {state === 'request' && (
          <Button
            variant="ghost"
            className={styles.danger}
            busy={working}
            onClick={() => {
              setConfirm('block');
            }}
          >
            Block
          </Button>
        )}
        <Button
          variant="ghost"
          className={styles.danger}
          busy={working}
          onClick={() => {
            setConfirm('delete');
          }}
        >
          Delete
        </Button>
        {state === 'request' ? (
          <Button
            variant="primary"
            busy={working}
            onClick={() => {
              void run('accept');
            }}
          >
            Accept
          </Button>
        ) : (
          <Button
            variant="primary"
            busy={working}
            onClick={() => {
              setConfirm('unblock');
            }}
          >
            Unblock
          </Button>
        )}
      </div>
      {(confirm === 'block' || confirm === 'unblock') && (
        <BlockDialog
          conversationId={conversationId}
          unblock={confirm === 'unblock'}
          onClose={() => {
            setConfirm(null);
          }}
          onDone={() => {
            // The composer replaces this bar once the chat is unblocked.
            if (confirm === 'unblock')
              window.setTimeout(() => {
                focusComposerIfLeftHere(stores, chat, conversationId);
              }, 0);
          }}
        />
      )}
      {confirm === 'delete' && (
        <Modal
          open
          onOpenChange={(open) => {
            if (!open) setConfirm(null);
          }}
          size="sm"
          title={group ? 'Delete and leave?' : 'Delete this chat?'}
          description={
            group
              ? "You'll leave the group and its messages will be deleted from this device."
              : 'Its messages will be deleted from this device. They are not told.'
          }
          footer={
            <>
              <Button
                variant="ghost"
                onClick={() => {
                  setConfirm(null);
                }}
              >
                Cancel
              </Button>
              <Button
                variant="danger"
                data-autofocus
                onClick={() => {
                  setConfirm(null);
                  void run('delete');
                }}
              >
                {group ? 'Delete and leave' : 'Delete'}
              </Button>
            </>
          }
        />
      )}
    </section>
  );
}
