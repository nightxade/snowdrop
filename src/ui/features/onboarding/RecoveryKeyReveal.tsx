/**
 * The recovery key itself, once created: the grouped code, Copy/Save
 * buttons, and the "type the last group to confirm" step
 * (docs/agents/ENCRYPTION.md, "Recovery slot"). Shared by `StorageSetup` (first
 * run) and Settings → Privacy & security (create/replace) — the caller owns
 * the surrounding heading and lede, since those differ by context; this is
 * only the part that was previously duplicated.
 */
import { Copy, Save } from 'lucide-react';
import { useState } from 'react';
import { Button, TextInput } from '@/ui/primitives';
import { groupRecoveryCode } from './storageCopy';
import styles from './Storage.module.css';

export interface RecoveryKeyRevealProps {
  /** The plaintext code, shown once. Never log it. */
  code: string;
  /**
   * The last group matched what was typed. May be async (it commits the key): the form waits for
   * it, and shows what went wrong when it rejects, so the user can try again.
   */
  onConfirmed: () => void | Promise<void>;
  /**
   * Leave without confirming. Offered only once confirming has failed, so a key that cannot be
   * written is never a dead end: the staged key was never written, so nothing is changed.
   */
  onDiscard?: () => void;
}

export function downloadRecoveryKey(code: string): void {
  const url = URL.createObjectURL(new Blob([`${code}\n`], { type: 'text/plain' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = 'snowdrop-recovery-key.txt';
  a.rel = 'noopener';
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 1000);
}

export function RecoveryKeyReveal({ code, onConfirmed, onDiscard }: RecoveryKeyRevealProps) {
  const [confirm, setConfirm] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const groups = groupRecoveryCode(code);
  const lastGroup = groups[groups.length - 1] ?? '';
  const grouped = groups.join('-');

  return (
    <>
      <div className={styles.recoveryCode} role="group" aria-label="Recovery key">
        {groups.map((group, i) => (
          <span
            key={i}
            className={styles.recoveryGroup}
            data-checksum={i === groups.length - 1 ? '' : undefined}
          >
            {group}
          </span>
        ))}
      </div>
      <div className={styles.recoveryActions}>
        <Button
          type="button"
          icon={<Copy size={16} />}
          onClick={() => {
            // The clipboard can refuse (no permission, no secure context): say so,
            // because the user is relying on this copy to keep the key.
            void Promise.resolve()
              .then(() => navigator.clipboard.writeText(grouped))
              .then(
                () => {
                  setCopied(true);
                },
                () => {
                  setCopied(false);
                },
              );
          }}
        >
          Copy
        </Button>
        <Button
          type="button"
          icon={<Save size={16} />}
          onClick={() => {
            downloadRecoveryKey(grouped);
          }}
        >
          Save as file…
        </Button>
      </div>
      {copied === true && (
        <p className={styles.hint} role="status">
          Copied. Paste it somewhere safe, then clear your clipboard.
        </p>
      )}
      {copied === false && (
        <p className={styles.error} role="alert">
          Couldn’t copy. Select the key and copy it yourself, or save it as a file.
        </p>
      )}
      <form
        className={styles.confirmRow}
        onSubmit={(e) => {
          e.preventDefault();
          if (busy) return;
          if (confirm.trim().toUpperCase() !== lastGroup) {
            setError("That doesn't match the last group.");
            return;
          }
          setBusy(true);
          setSaveError(null);
          void Promise.resolve()
            .then(onConfirmed)
            .catch((e: unknown) => {
              setSaveError(
                e instanceof Error && e.message !== ''
                  ? e.message
                  : 'Couldn’t save the recovery key. Try again.',
              );
            })
            .finally(() => {
              setBusy(false);
            });
        }}
      >
        <TextInput
          label="Type the last group to confirm"
          placeholder="Last 4 characters"
          autoFocus
          autoComplete="off"
          spellCheck={false}
          value={confirm}
          error={error ?? undefined}
          onChange={(e) => {
            setConfirm(e.target.value);
            setError(null);
          }}
        />
        <Button type="submit" variant="primary" disabled={busy}>
          Confirm
        </Button>
      </form>
      {saveError !== null && (
        <>
          <p className={styles.error} role="alert">
            {saveError}
          </p>
          {onDiscard && (
            <>
              <p className={styles.hint}>This key was never saved, so nothing changed.</p>
              <div className={styles.recoveryActions}>
                <Button type="button" variant="ghost" disabled={busy} onClick={onDiscard}>
                  Discard this key
                </Button>
              </div>
            </>
          )}
        </>
      )}
    </>
  );
}
