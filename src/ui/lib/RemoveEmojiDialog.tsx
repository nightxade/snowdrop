import { ConfirmDialog } from '@/ui/primitives';

/**
 * Asks before a custom emoji leaves the collection (no Undo: adding it back means finding the
 * image again). Messages already sent keep showing it. Shared by Settings and the composer's
 * "My emoji" tab.
 */
export function RemoveEmojiDialog({
  name,
  onRemove,
  onClose,
}: {
  name: string;
  onRemove: () => void;
  onClose: () => void;
}) {
  return (
    <ConfirmDialog
      title={`Remove :${name}:?`}
      description="It leaves your collection on this device. Messages you already sent keep it."
      confirmLabel="Remove"
      danger
      run={() => {
        onRemove();
        return Promise.resolve(null);
      }}
      onClose={onClose}
    />
  );
}
