import type { ReactNode } from 'react';
import { Button } from '@/ui/primitives';
import styles from './rows.module.css';

/**
 * The one way a Settings page that commits explicitly shows it has unsaved changes (DECISIONS
 * T20): a bar at the bottom of the page, shown only while there is something to save, with
 * Discard and the page's own commit button (`children`). `form` ties a button outside a form to it.
 */
export function UnsavedBar({
  message,
  onDiscard,
  discardDisabled,
  children,
}: {
  message: ReactNode;
  onDiscard: () => void;
  discardDisabled?: boolean;
  children: ReactNode;
}) {
  return (
    <div className={styles.unsavedBar} role="region" aria-label="Unsaved changes">
      <p>{message}</p>
      <div className={styles.unsavedActions}>
        <Button disabled={discardDisabled ?? false} onClick={onDiscard}>
          Discard changes
        </Button>
        {children}
      </div>
    </div>
  );
}
