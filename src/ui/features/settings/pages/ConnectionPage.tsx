import { CircleCheck, CircleX, LoaderCircle, LogOut, PlugZap, RefreshCw } from 'lucide-react';
import { useState } from 'react';
import { useStore } from 'zustand';
import type { BackendKind } from '@/core/backend';
import { sessionSelectors, type DesktopConnection } from '@/core/stores';
import { validateDaemonUrl } from '@/ui/features/onboarding';
import { signOutLabel, useSnowdrop, type DaemonProbe } from '@/ui/hooks';
import { friendlyErrorMessage, describeFailure } from '@/ui/lib/connectionErrors';
import { Button, Modal, Segmented, Switch, TextInput } from '@/ui/primitives';
import { useDiscardDrafts, useSettingsDraft } from '../drafts';
import { SettingRow } from '../rows/SettingRow';
import { SettingsSection } from '../rows/SettingsSection';
import { UnsavedBar } from '../rows/UnsavedBar';
import { useSettingsSection } from '../useSettingsSection';
import { DesktopConnectionRows } from './DesktopConnectionRows';
import { SignOutDialog } from './SignOutDialog';
import { signOutFlowFor } from './signOutFlow';
import styles from './pages.module.css';

const STATUS_TEXT = {
  online: 'Connected',
  connecting: 'Connecting…',
  offline: 'Offline',
  error: 'Can’t connect',
} as const;

/** The desktop fields as they will be used: stray spaces around a path, account or address mean nothing. */
function trimmedDesktop(desktop: DesktopConnection): DesktopConnection {
  return {
    ...desktop,
    binaryPath: desktop.binaryPath.trim(),
    account: desktop.account.trim(),
    externalUrl: desktop.externalUrl.trim(),
  };
}

const CONNECTION_DRAFTS = [
  'connection.backend',
  'connection.url',
  'connection.account',
  'connection.desktop',
] as const;

export function ConnectionPage() {
  const app = useSnowdrop();
  const [saved, set] = useSettingsSection('connection');
  const status = useStore(app.stores.session, (s) => s.link);
  const self = useStore(app.stores.session, sessionSelectors.self);
  const running = app.backend.kind;
  // Every registered transport (app/backends.ts), in registration order.
  const options = app.backends.options();
  const runningLabel = options.find((o) => o.kind === running)?.label ?? running;
  // Unapplied choices are kept outside the page, so leaving it never loses them (DECISIONS T20).
  const [backend, setBackend] = useSettingsDraft<BackendKind>(
    'connection.backend',
    saved.backend ?? running,
  );
  const [url, setUrl] = useSettingsDraft('connection.url', saved.daemonUrl);
  const [account, setAccount] = useSettingsDraft('connection.account', saved.account ?? '');
  const discardDrafts = useDiscardDrafts(CONNECTION_DRAFTS);
  const [probe, setProbe] = useState<DaemonProbe | 'testing' | null>(null);
  const [syncState, setSyncState] = useState<'idle' | 'busy' | 'done'>('idle');
  const [confirm, setConfirm] = useState(false);
  const [signOutOpen, setSignOutOpen] = useState(false);
  const [applying, setApplying] = useState(false);
  const [applyError, setApplyError] = useState<string | null>(null);
  // The desktop app runs signal-cli itself: no daemon URL, its own settings.
  const desktopAdmin = app.desktop;
  const [desktop, setDesktop] = useSettingsDraft<DesktopConnection>(
    'connection.desktop',
    saved.desktop,
  );
  const signOutFlow = signOutFlowFor(app);
  const signOutText = signOutLabel(signOutFlow);

  const urlError = backend === 'signal-cli' && !desktopAdmin ? validateDaemonUrl(url) : null;
  const draft = trimmedDesktop(desktop);
  const desktopChanged = (Object.keys(draft) as (keyof DesktopConnection)[]).some(
    (key) => draft[key] !== saved.desktop[key],
  );
  // Specifically the account or daemon address, not e.g. a binary path edit:
  // this computer's cached history (the shared IDB name in app/backends.ts)
  // belongs to whichever signal-cli account last used it, and switching to
  // a different one would otherwise show that account's messages under the
  // new one.
  const signalCliTargetChanged =
    backend === 'signal-cli' &&
    (desktopAdmin
      ? draft.account !== saved.desktop.account || draft.externalUrl !== saved.desktop.externalUrl
      : url.trim() !== saved.daemonUrl || (account.trim() || null) !== saved.account);
  const changed =
    backend !== running ||
    (backend === 'signal-cli' && (desktopAdmin ? desktopChanged : signalCliTargetChanged));

  // Set once `disconnect()` has run for an account switch: until the page
  // reloads, Snowdrop is no longer syncing the old account.
  const [disconnected, setDisconnected] = useState(false);

  // Leaving the dialog after a failed switch reloads, which reconnects to the
  // saved (old) account; otherwise Snowdrop would stay silently offline.
  const cancelApply = () => {
    setApplyError(null);
    if (!disconnected) {
      setConfirm(false);
      return;
    }
    setApplying(true);
    app.admin.reload().catch((error: unknown) => {
      setApplyError(describeFailure(error));
      setApplying(false);
    });
  };

  const apply = async () => {
    setApplying(true);
    setApplyError(null);
    try {
      // Clear before saving or reloading: never let the next account's first
      // paint show messages that belonged to the previous one. Nothing is
      // saved until the clear has succeeded, so a failure leaves the draft
      // unapplied and a retry runs the clear again (saved first, the retry
      // would see no change and skip it).
      // Disconnect first so a straggler event from the old account can't be
      // written after the clear.
      if (signalCliTargetChanged) {
        await app.admin.disconnect();
        setDisconnected(true);
        await app.admin.clearHistory();
      }
      set({
        backend,
        ...(backend === 'signal-cli'
          ? desktopAdmin
            ? { desktop: draft }
            : { daemonUrl: url.trim(), account: account.trim() || null }
          : {}),
      });
      await app.admin.reload();
      // A successful reload leaves the page; this stays busy until it does.
    } catch (error) {
      setApplyError(describeFailure(error));
      setApplying(false);
    }
  };

  return (
    <>
      <SettingsSection>
        <SettingRow
          id="connection.backend"
          label="Source"
          description={
            <>
              Now using{' '}
              <strong className={styles.strong}>
                {running === 'mock' ? 'the demo' : runningLabel}
              </strong>
              :{' '}
              <span data-status={status} className={styles.status}>
                {STATUS_TEXT[status]}
              </span>
            </>
          }
          control={(ids) => (
            <Segmented
              labelledBy={ids.labelId}
              label="Source"
              value={backend}
              options={options.map((o) => ({ value: o.kind, label: o.label }))}
              onValueChange={(v) => {
                setBackend(v);
                setProbe(null);
              }}
            />
          )}
        />
        {backend === 'signal-cli' && desktopAdmin && (
          <DesktopConnectionRows admin={desktopAdmin} value={desktop} onChange={setDesktop} />
        )}
        {backend === 'signal-cli' && !desktopAdmin && (
          <>
            <SettingRow
              id="connection.url"
              label="Daemon address"
              description="The same-origin proxy path (/signal-cli) unless you’ve set up your own. The daemon has no CORS support."
              stacked
              control={(ids) => (
                <TextInput
                  id={ids.id}
                  className={styles.wide}
                  value={url}
                  spellCheck={false}
                  autoComplete="off"
                  error={urlError ?? undefined}
                  onChange={(e) => {
                    setUrl(e.target.value);
                    setProbe(null);
                  }}
                />
              )}
            />
            <SettingRow
              id="connection.account"
              label="Account"
              description="Phone number (+44…) or ACI. Leave empty to use the daemon’s first account; required for a daemon started with -a."
              stacked
              control={(ids) => (
                <TextInput
                  id={ids.id}
                  className={styles.wide}
                  value={account}
                  placeholder="Automatic"
                  spellCheck={false}
                  autoComplete="off"
                  onChange={(e) => {
                    setAccount(e.target.value);
                  }}
                />
              )}
            />
            <SettingRow
              id="connection.test"
              label="Test connection"
              description="Checks the daemon answers and has an account. Nothing is sent."
              control={
                <Button
                  icon={
                    probe === 'testing' ? (
                      <LoaderCircle size={16} className={styles.spin} />
                    ) : (
                      <PlugZap size={16} />
                    )
                  }
                  disabled={probe === 'testing' || urlError !== null}
                  onClick={() => {
                    setProbe('testing');
                    void app.admin.probeDaemon(url.trim()).then(setProbe);
                  }}
                >
                  {probe === 'testing' ? 'Testing…' : 'Test'}
                </Button>
              }
              noteTone={
                probe && probe !== 'testing'
                  ? probe.ok
                    ? probe.accounts === 0
                      ? 'warning'
                      : 'success'
                    : 'danger'
                  : 'info'
              }
              note={
                probe && probe !== 'testing' ? (
                  probe.ok ? (
                    <>
                      <CircleCheck size={14} aria-hidden />
                      {probe.accounts === null
                        ? 'The daemon is running (single-account mode: enter the account above).'
                        : probe.accounts === 0
                          ? 'The daemon is running but has no account yet. After switching, Snowdrop will help you link this device.'
                          : `The daemon is running with ${probe.accounts} account${probe.accounts === 1 ? '' : 's'}.`}
                    </>
                  ) : (
                    <>
                      <CircleX size={14} aria-hidden />
                      {friendlyErrorMessage(probe.kind, probe.message)}
                      <details className={styles.muted}>
                        <summary>Details</summary>
                        {probe.message}
                      </details>
                    </>
                  )
                ) : undefined
              }
            />
          </>
        )}
        {running === 'mock' && backend === 'mock' && (
          <SettingRow
            id="connection.liveliness"
            label="Simulated activity"
            description="People in the demo keep chatting, typing and reacting."
            control={(ids) => (
              <Switch
                id={ids.id}
                aria-describedby={ids.descriptionId}
                checked={saved.mockLiveliness}
                onCheckedChange={(mockLiveliness) => {
                  set({ mockLiveliness });
                }}
              />
            )}
          />
        )}
        {running === 'signal-cli' && self && (
          <SettingRow
            id="connection.syncContactsAndGroups"
            label="Sync contacts and groups"
            description="Asks your phone to resend your contacts, groups and block list. Useful right after linking, while Snowdrop is still catching up."
            control={
              <Button
                icon={
                  syncState === 'busy' ? (
                    <LoaderCircle size={16} className={styles.spin} />
                  ) : (
                    <RefreshCw size={16} />
                  )
                }
                disabled={syncState === 'busy'}
                onClick={() => {
                  setSyncState('busy');
                  void app.admin
                    .syncContactsAndGroups()
                    .then(() => {
                      setSyncState('done');
                    })
                    .catch((error: unknown) => {
                      setSyncState('idle');
                      app.stores.ui.getState().pushToast({
                        message: `Sync failed: ${describeFailure(error)}`,
                        kind: 'error',
                        source: 'core',
                      });
                    });
                }}
              >
                {syncState === 'busy' ? 'Syncing…' : syncState === 'done' ? 'Synced' : 'Sync now'}
              </Button>
            }
          />
        )}
        <SettingRow
          id="connection.signOut"
          label={signOutFlow === 'demo' ? 'Leave the demo' : 'Sign out'}
          description={
            self?.name ? (
              <>
                Signed in as <strong className={styles.strong}>{self.name}</strong>.
              </>
            ) : signOutFlow === 'demo' ? (
              'Return to the Welcome screen.'
            ) : (
              'Signed in; account unknown.'
            )
          }
          control={
            <Button
              variant="danger"
              icon={<LogOut size={16} />}
              onClick={() => {
                setSignOutOpen(true);
              }}
            >
              {signOutText}
            </Button>
          }
        />
      </SettingsSection>
      {signOutOpen && (
        <SignOutDialog
          onClose={() => {
            setSignOutOpen(false);
          }}
        />
      )}
      {changed && (
        <UnsavedBar
          message="Connection changes take effect after Snowdrop reloads."
          onDiscard={() => {
            discardDrafts();
            setProbe(null);
          }}
        >
          <Button
            variant="primary"
            icon={<RefreshCw size={16} />}
            disabled={urlError !== null}
            onClick={() => {
              setConfirm(true);
            }}
          >
            Apply and reload
          </Button>
        </UnsavedBar>
      )}
      {confirm && (
        <Modal
          open
          size="sm"
          onOpenChange={(open) => {
            if (!open && !applying) cancelApply();
          }}
          title="Reload Snowdrop?"
          description={
            backend === 'mock'
              ? `Snowdrop will reload into the demo. Your signal-cli history stays stored ${desktopAdmin ? 'on this computer' : 'in this browser'}.`
              : signalCliTargetChanged
                ? "Snowdrop will reload and connect to signal-cli. Switching accounts clears this computer's cached history for the previous one."
                : 'Snowdrop will reload and connect to signal-cli. Unsent drafts are kept.'
          }
          footer={
            <>
              <Button variant="ghost" data-autofocus disabled={applying} onClick={cancelApply}>
                {disconnected ? 'Cancel and reconnect' : 'Cancel'}
              </Button>
              <Button
                variant="primary"
                disabled={applying}
                onClick={() => {
                  void apply();
                }}
              >
                {applying ? 'Reloading…' : 'Reload now'}
              </Button>
            </>
          }
        >
          {applyError && (
            <p className={styles.error} role="alert">
              Couldn&rsquo;t apply the change: {applyError}. Nothing was saved.{' '}
              {disconnected
                ? 'Snowdrop has stopped syncing the current account; try again, or cancel to reload and reconnect.'
                : ''}
            </p>
          )}
        </Modal>
      )}
    </>
  );
}
