import type { AppServices } from './SnowdropContext';

/** Which confirm copy and which steps apply when leaving the running backend. */
export type SignOutFlow =
  /** The demo (`BackendKind` `'mock'`): no account, nothing to disconnect. */
  | 'demo'
  /** signal-cli run by the desktop app itself: Snowdrop owns the vault. */
  | 'desktop'
  /** signal-cli through an external daemon (the browser build, or the desktop app pointed at one Snowdrop doesn't manage): Snowdrop owns none of that daemon's data. */
  | 'browser';

/** Decides the flow from what's actually running, not from an unapplied Settings → Connection edit. */
export function signOutFlowFor(
  app: Pick<AppServices, 'storageAdmin'> & { backend: Pick<AppServices['backend'], 'kind'> },
): SignOutFlow {
  if (app.backend.kind !== 'signal-cli') return 'demo';
  return app.storageAdmin ? 'desktop' : 'browser';
}

/** The name of the way out of the running backend: Settings and the command palette both show it. */
export function signOutLabel(flow: SignOutFlow): string {
  if (flow === 'demo') return 'Leave demo…';
  return flow === 'browser' ? 'Disconnect…' : 'Sign out…';
}
