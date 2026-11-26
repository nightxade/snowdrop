import { ignored } from '@/core/lib';
import { describeFailure } from '@/ui/lib/connectionErrors';
import { useCallback, useEffect, useRef, useState } from 'react';
import { Check, Copy, LoaderCircle } from 'lucide-react';
import type { DaemonProbe } from '@/ui/hooks';
import { Button, IconButton, TextInput } from '@/ui/primitives';
import styles from './ConnectForm.module.css';

/** Accepts the same-origin proxy path ("/signal-cli") or an http(s) URL. */
export function validateDaemonUrl(value: string): string | null {
  const url = value.trim();
  if (!url) return 'Enter the address of your signal-cli daemon.';
  if (url.startsWith('/')) return null;
  try {
    const parsed = new URL(url);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:'
      ? null
      : 'Use an http:// or https:// address.';
  } catch {
    return 'That doesn’t look like an address. Try /signal-cli or http://127.0.0.1:8080.';
  }
}

const DAEMON_COMMAND = 'signal-cli daemon --http 127.0.0.1:8080';

/** A shell command on one line (scrolls rather than wraps) with a copy button. */
function CommandChip({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <span className={styles.command}>
      {/* It scrolls sideways on narrow screens, so keyboard users can focus and scroll it too. */}
      <code className={styles.commandText} tabIndex={0} role="group" aria-label="Command to run">
        {command}
      </code>
      <IconButton
        size="sm"
        label={copied ? 'Copied' : 'Copy command'}
        icon={copied ? <Check /> : <Copy />}
        onClick={() => {
          void navigator.clipboard.writeText(command).then(() => {
            setCopied(true);
          }, ignored('the clipboard is unavailable; the address can be copied by hand'));
        }}
      />
    </span>
  );
}

export function ConnectForm({
  defaultUrl,
  onConnect,
  probe,
}: {
  defaultUrl: string;
  onConnect: (daemonUrl: string) => void;
  /** Checks the daemon before committing (and reloading), so typos fail fast. */
  probe?: ((url: string, signal?: AbortSignal) => Promise<DaemonProbe>) | undefined;
}) {
  const [url, setUrl] = useState(defaultUrl);
  const [touched, setTouched] = useState(false);
  const [checking, setChecking] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const error = validateDaemonUrl(url);
  // The in-flight daemon check. Aborted when the address is edited or the form goes away, so a
  // late answer neither connects nor keeps "Checking…" up.
  const inFlight = useRef<AbortController | null>(null);
  const cancelCheck = useCallback(() => {
    inFlight.current?.abort();
    inFlight.current = null;
    setChecking(false);
  }, []);
  useEffect(
    () => () => {
      inFlight.current?.abort();
      inFlight.current = null;
    },
    [],
  );
  const submit = async (force: boolean) => {
    setTouched(true);
    if (error) return;
    const target = url.trim();
    if (!probe || force) {
      onConnect(target);
      return;
    }
    cancelCheck();
    const controller = new AbortController();
    inFlight.current = controller;
    setChecking(true);
    let result: DaemonProbe;
    try {
      result = await probe(target, controller.signal);
    } catch (e) {
      // Probing reports failures as a result; a rejection must not leave the form checking forever.
      result = { ok: false, kind: 'network', message: describeFailure(e) };
    }
    // The form was left or the address edited while the daemon answered: that answer is for an
    // address nobody asked about any more.
    if (controller.signal.aborted) return;
    inFlight.current = null;
    setChecking(false);
    // No account yet is fine: Snowdrop walks you through linking next.
    if (result.ok) onConnect(target);
    else setFailure(result.message);
  };
  return (
    <form
      className={styles.form}
      onSubmit={(e) => {
        e.preventDefault();
        void submit(false);
      }}
    >
      <h2 className={styles.title}>Connect to signal-cli</h2>
      <ol className={styles.steps}>
        <li>Install signal-cli and register or link your number with it.</li>
        <li>
          Start the daemon:
          <CommandChip command={DAEMON_COMMAND} />
        </li>
        <li>
          Keep the address below unless you changed the dev proxy. The daemon has no CORS support,
          so Snowdrop reaches it through the same-origin path{' '}
          <code className={styles.code}>/signal-cli</code>.
        </li>
      </ol>
      <TextInput
        label="Daemon address"
        value={url}
        spellCheck={false}
        autoComplete="off"
        autoFocus
        error={touched ? error : undefined}
        hint="A path on this app (the dev proxy) or a full URL to the daemon."
        onChange={(e) => {
          cancelCheck();
          setUrl(e.target.value);
          setFailure(null);
        }}
        onBlur={() => {
          setTouched(true);
        }}
      />
      {failure && (
        <div className={styles.failure} role="alert">
          <p>
            Couldn’t reach signal-cli at that address: {failure}. Check the daemon is running and
            try again.
          </p>
          <button
            type="button"
            className={styles.anyway}
            onClick={() => {
              void submit(true);
            }}
          >
            Connect anyway
          </button>
        </div>
      )}
      <Button
        type="submit"
        variant="primary"
        size="lg"
        fullWidth
        disabled={checking}
        icon={checking ? <LoaderCircle className={styles.spin} size={18} /> : undefined}
      >
        {checking ? 'Checking…' : 'Connect'}
      </Button>
    </form>
  );
}
