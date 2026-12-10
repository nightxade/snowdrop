import { useStore } from 'zustand';
import { bodyToPlainText, type Message } from '@/core/domain';
import { contactsSelectors, UNKNOWN_CONTACT_NAME } from '@/core/stores';
import { useStores } from '@/ui/hooks';
import { Button, Modal } from '@/ui/primitives';
import styles from './ConfirmDelete.module.css';

/**
 * Pinning or unpinning is seen by everyone in the chat at once, so it asks first (the menu, the
 * touch sheet, the pin command and Vim's `p` all come here). `pin` is what confirming does.
 */
export function ConfirmPin({
  pin,
  message,
  onConfirm,
  onCancel,
}: {
  pin: boolean;
  message: Message;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const stores = useStores();
  const name =
    useStore(stores.contacts, contactsSelectors.displayName(message.authorId)) ||
    UNKNOWN_CONTACT_NAME;
  const byId = useStore(stores.contacts, contactsSelectors.byId);
  const text = bodyToPlainText(
    message.body,
    message.ranges,
    (id) => byId[id]?.name ?? UNKNOWN_CONTACT_NAME,
  );
  return (
    <Modal
      open
      onOpenChange={(open) => {
        if (!open) onCancel();
      }}
      size="sm"
      role="alertdialog"
      title={pin ? 'Pin message' : 'Unpin message'}
      description={
        pin
          ? 'Everyone in the chat will see this message pinned.'
          : 'Everyone in the chat will see this message unpinned.'
      }
      footer={
        <>
          <Button variant="ghost" onClick={onCancel}>
            Cancel
          </Button>
          <Button variant="primary" onClick={onConfirm} data-autofocus>
            {pin ? 'Pin' : 'Unpin'}
          </Button>
        </>
      }
    >
      <blockquote className={styles.preview}>
        <span className={styles.author}>{name}</span>
        <span className={styles.text}>{text || 'Attachment'}</span>
      </blockquote>
    </Modal>
  );
}
