/**
 * "Sign out…" / "Leave demo…" / "Disconnect…": one dialog for all three
 * flows (docs/agents/ENCRYPTION.md, "Sign out"), picked by `signOutFlowFor` from
 * whatever backend is actually running — not from an unapplied Settings →
 * Connection edit. Shared by the user panel's menu (sidebar bottom-left),
 * Settings → Connection, and the `core.signOut` command, so there's one
 * place that gets the copy and the ordering right.
 */
import { describeFailure } from '@/ui/lib/connectionErrors';
import { NotDeleted } from '@/ui/lib/NotDeleted';
import { RotateCw } from 'lucide-react';
import { useState } from 'react';
import { useStore } from 'zustand';
import { sessionSelectors } from '@/core/stores';
import { useSnowdrop } from '@/ui/hooks';
import { Button, Modal } from '@/ui/primitives';
import {
  disconnectExternalDaemon,
  leaveDemo,
  signOutDesktop,
  SignOutRestartFailed,
  signOutFlowFor,
} from './signOutFlow';
import styles from './pages.module.css';

export interface SignOutDialogProps {
  onClose: () => void;
}

export function SignOutDialog({ onClose }: SignOutDialogProps) {
  const app = useSnowdrop();
  const flow = signOutFlowFor(app);
  const self = useStore(app.stores.session, sessionSelectors.self);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Sign-out itself went through, but the restart failed
  // (`SignOutRestartFailed`) or waits until the user has seen what could not
  // be deleted: from here the only thing left is the restart — never re-offer
  // "Sign out" on an account that's already gone.
  const [needsRestart, setNeedsRestart] = useState(false);
  const [notDeleted, setNotDeleted] = useState<readonly string[]>([]);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
      // Every flow either reloads the page or restarts the whole app
      // process on success, so there's nothing left for this component to
      // do — it's about to be torn down either way.
    } catch (e) {
      if (e instanceof SignOutRestartFailed) {
        setNeedsRestart(true);
        setError(e.message);
        setBusy(false);
        return;
      }
      setError(describeFailure(e));
      setBusy(false);
    }
  };

  const signOut = async () => {
    const left = await signOutDesktop(app);
    if (left.length === 0) return;
    setNotDeleted(left);
    setNeedsRestart(true);
    setBusy(false);
  };

  const retryRestart = async () => {
    setBusy(true);
    setError(null);
    try {
      await app.storageAdmin?.restart();
    } catch (e) {
      setError(describeFailure(e));
      setBusy(false);
    }
  };

  const close = () => {
    // Nothing to cancel back to: the desktop vault is already signed out.
    if (!busy && !needsRestart) onClose();
  };

  if (needsRestart) {
    return (
      <Modal
        open
        size="sm"
        // No dismiss: there's nothing left to go back to.
        dismissible={false}
        onOpenChange={() => undefined}
        title="Restart Snowdrop to finish"
        description="You're signed out on this computer. Snowdrop needs to restart once before it can be used again."
        footer={
          <Button
            variant="primary"
            icon={busy ? <RotateCw size={16} className={styles.spin} /> : <RotateCw size={16} />}
            autoFocus
            busy={busy}
            onClick={() => void retryRestart()}
          >
            Restart Snowdrop
          </Button>
        }
      >
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
        <NotDeleted failures={notDeleted} />
        {error && (
          <p className={styles.muted}>
            If this keeps happening, close Snowdrop and reopen it yourself.
          </p>
        )}
      </Modal>
    );
  }

  if (flow === 'demo') {
    return (
      <Modal
        open
        size="sm"
        onOpenChange={(open) => {
          if (!open) close();
        }}
        title="Leave the demo?"
        description="Snowdrop goes back to the Welcome screen. Your settings, themes and spaces are kept."
        footer={
          <>
            <Button variant="ghost" data-autofocus busy={busy} onClick={close}>
              Cancel
            </Button>
            <Button variant="primary" busy={busy} onClick={() => void run(() => leaveDemo(app))}>
              {busy ? 'Leaving…' : 'Leave demo'}
            </Button>
          </>
        }
      >
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
      </Modal>
    );
  }

  if (flow === 'browser') {
    return (
      <Modal
        open
        size="sm"
        onOpenChange={(open) => {
          if (!open) close();
        }}
        title="Disconnect from signal-cli?"
        description="Snowdrop goes back to the Welcome screen. It never owned this daemon's data, so nothing about it changes."
        footer={
          <>
            <Button variant="ghost" data-autofocus busy={busy} onClick={close}>
              Cancel
            </Button>
            <Button
              variant="danger"
              busy={busy}
              onClick={() => void run(() => disconnectExternalDaemon(app))}
            >
              {busy ? 'Disconnecting…' : 'Disconnect'}
            </Button>
          </>
        }
      >
        {error && (
          <p className={styles.error} role="alert">
            {error}
          </p>
        )}
      </Modal>
    );
  }

  return (
    <Modal
      open
      size="sm"
      onOpenChange={(open) => {
        if (!open) close();
      }}
      title="Sign out of Signal on this computer?"
      description="This removes this computer's Signal keys, contacts and message history, and this account's contact notes, pins and drafts. Your Snowdrop settings, themes and spaces stay."
      footer={
        <>
          <Button variant="ghost" data-autofocus busy={busy} onClick={close}>
            Cancel
          </Button>
          <Button variant="danger" busy={busy} onClick={() => void run(signOut)}>
            {busy ? 'Signing out…' : 'Sign out'}
          </Button>
        </>
      }
    >
      <p className={styles.muted}>
        Also remove this computer from your phone: Signal → Settings → Linked devices.
      </p>
      {self?.name && (
        <p className={styles.muted}>
          Currently signed in as <strong className={styles.strong}>{self.name}</strong>.
        </p>
      )}
      {error && (
        <p className={styles.error} role="alert">
          {error}
        </p>
      )}
    </Modal>
  );
}
