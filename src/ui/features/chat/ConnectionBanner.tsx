import { Link2, RotateCw, WifiOff, LoaderCircle } from 'lucide-react';
import { useState } from 'react';
import { useStore } from 'zustand';
import { ignored } from '@/core/lib';
import { sessionSelectors } from '@/core/stores';
import { useHandOffWhenGone, useSnowdrop } from '@/ui/hooks';
import { friendlyAppError } from '@/ui/lib/connectionErrors';
import styles from './ConnectionBanner.module.css';

/**
 * Slim banner at the top of the chat column when the connection degrades.
 * The raw detail is never shown here, only the mapped copy —
 * and it's never logged here either: SyncService already logged it once,
 * at the right level, when the failure happened (see
 * `wasConnectionErrorReported`); logging it again on every render this
 * banner is visible would just be noise.
 */
export function ConnectionBanner() {
  const { stores, sync, backend: chat } = useSnowdrop();
  const status = useStore(stores.session, sessionSelectors.link);
  const ready = useStore(stores.session, sessionSelectors.ready);
  const error = useStore(stores.session, sessionSelectors.error);
  const retryingByItself = useStore(stores.session, sessionSelectors.retrying);
  const backend = useStore(stores.session, (s) => s.backendKind);
  const [retrying, setRetrying] = useState(false);

  // Before the first sync, "offline"/"connecting" is just booting; the shell shows skeletons.
  // A refused account is said whatever the link's state: the connection was closed on purpose.
  const refused = error?.kind === 'account-refused';
  const shown = refused || (status !== 'online' && (ready || status === 'error'));
  const retryShown = shown && status !== 'connecting';
  // Activating Retry takes the button away (the banner turns to "Reconnecting"): focus goes on to
  // where it was before, or the composer, never the page (M15).
  useHandOffWhenGone({
    identify: (el) => (el.closest('[data-snowdrop="connection-banner"] button') ? 'retry' : null),
    stillThere: () => retryShown,
  });
  if (!shown) return null;

  if (refused && chat.canRelink()) {
    return (
      <div className={styles.banner} role="status" data-snowdrop="connection-banner">
        <WifiOff size={16} aria-hidden />
        <span className={styles.text}>
          Signal no longer accepts this computer. Your messages stay on this computer.
        </span>
        <button
          type="button"
          className={styles.retry}
          onClick={() => {
            stores.ui.getState().setRelinking(true);
          }}
        >
          <Link2 size={14} aria-hidden />
          Link again
        </button>
      </div>
    );
  }

  const daemon = backend === 'signal-cli' ? 'the signal-cli daemon' : 'the demo backend';
  const message =
    status === 'connecting'
      ? `Reconnecting to ${daemon}…`
      : status === 'error'
        ? (error?.kind === 'connection-lost'
            ? `Lost the connection to ${daemon}.`
            : `Can't reach ${daemon}: ${friendlyAppError(error)}`) +
          (retryingByItself ? ' Retrying automatically.' : '')
        : `You're offline. A message that fails to send can be retried once ${daemon} is back.`;

  const retry = () => {
    setRetrying(true);
    sync
      .start()
      .catch(ignored('retry button: the banner already shows the failure'))
      .finally(() => {
        setRetrying(false);
      });
  };

  return (
    <div
      className={styles.banner}
      data-status={status}
      role="status"
      data-snowdrop="connection-banner"
    >
      {status === 'connecting' ? (
        <LoaderCircle className={styles.spin} size={16} aria-hidden />
      ) : (
        <WifiOff size={16} aria-hidden />
      )}
      <span className={styles.text}>{message}</span>
      {status !== 'connecting' && (
        <button type="button" className={styles.retry} onClick={retry} disabled={retrying}>
          <RotateCw size={14} aria-hidden className={retrying ? styles.spin : undefined} />
          Retry
        </button>
      )}
    </div>
  );
}
