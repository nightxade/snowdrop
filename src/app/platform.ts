/**
 * Desktop (Tauri) services for the composition root. The platform module is
 * imported dynamically, and only inside Tauri (`isTauri()`), so the browser
 * build and the tests never load `@tauri-apps/*`.
 */
import type { DesktopAdmin, OutgoingLinkPreview, StorageAdmin } from '@/core/backend';
import {
  addLogSink,
  createLogger,
  setStartupSink,
  type LogAdmin,
  ignore,
  ignored,
} from '@/core/lib';
import type { ConfigTierPort } from '@/core/configTier';
import type { NotificationApi, ShownNotification } from '@/core/services';
import { isTauri } from '@/platform/detect';
import { deferredAsync } from './deferredRepository';
import type { LastIpcCommand } from '@/platform/tauri';

export { isTauri };
export type { LastIpcCommand };

// Cached: several callers (desktop admin, storage admin, notifications,
// external links) each reach for this module, and it must resolve to the
// exact same module object for all of them — including under `vi.mock`,
// which replaces the module for one underlying `import()` call, not
// necessarily for every call site that happens to share a specifier.
const importPlatform = () => import('@/platform/tauri');
let platformModule: ReturnType<typeof importPlatform> | null = null;
const platform = () => (platformModule ??= importPlatform());

/**
 * Encrypted storage (docs/agents/ENCRYPTION.md): lazily wraps the real
 * `StorageAdmin` so `StorageGate` can call it before anything else in the
 * desktop app has loaded, without this module (or the browser build) ever
 * loading `@tauri-apps/*` directly.
 */
export function desktopStorageAdmin(): StorageAdmin {
  return deferredAsync(
    platform().then((m) => m.createStorageAdmin()),
    'StorageAdmin',
  );
}

/**
 * The plain config tier (docs/agents/ENCRYPTION.md, "Two tiers"): Snowdrop's config folder, read, written
 * and watched by the Rust side. Lazy, like the other desktop services, so `StorageGate` can read it
 * before anything else has loaded.
 */
export function desktopConfigTier(): ConfigTierPort {
  const port = platform().then((m) => m.tauriConfigTier());
  return {
    read: async () => (await port).read(),
    write: async (rel, text, base) => (await port).write(rel, text, base),
    remove: async (rel, base) => (await port).remove(rel, base),
    onChange: async (handler) => (await port).onChange(handler),
  };
}

/**
 * Native notifications. `permission()` reads "default" until the plugin has
 * answered and "unsupported" if it never will; `subscribe` says when that
 * changes, so a page showing it can correct itself.
 */
export function desktopNotificationApi(): NotificationApi {
  let api: NotificationApi | null = null;
  let failed = false;
  const listeners = new Set<() => void>();
  const changed = () => {
    for (const listener of [...listeners]) listener();
  };
  const loading = platform()
    .then((m) => m.tauriNotificationApi())
    .then((loaded) => {
      api = loaded;
    })
    .catch((error: unknown) => {
      failed = true;
      createLogger('app').error('native notifications unavailable', error);
    })
    .then(changed);
  return {
    permission: () => (api ? api.permission() : failed ? 'unsupported' : 'default'),
    whenReady: () => (api || failed ? null : loading),
    request: async () => {
      await loading;
      const result = api ? await api.request() : 'unsupported';
      changed();
      return result;
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    show: (content, onClick) => {
      if (api) return api.show(content, onClick);
      if (failed) return null;
      // The plugin is still loading: hold the notification for it instead of
      // dropping it. Closing before then cancels it.
      let inner: ShownNotification | null = null;
      let closed = false;
      const delivered = loading.then(async () => {
        if (closed || !api) return false;
        inner = api.show(content, onClick);
        if (!inner) return false;
        return inner.delivered ? await inner.delivered : true;
      });
      return {
        close: () => {
          closed = true;
          inner?.close();
        },
        delivered,
      };
    },
  };
}

/**
 * The most recently started real IPC command, for the main-thread stall
 * detector (`src/app/perf.ts`) to report as context. Best-effort: until
 * `@/platform/tauri` has actually finished loading (normally already true
 * by the time the UI is interactive, since several other desktop services
 * above trigger it at boot), this returns null rather than waiting — a
 * missing command in one stall's log line is a fine trade for never
 * blocking on it. Always null outside Tauri, where there's no IPC at all.
 */
let ipcDiagnostics: Pick<Awaited<ReturnType<typeof importPlatform>>, 'getLastIpcCommand'> | null =
  null;
export function desktopLastIpcCommand(): LastIpcCommand | null {
  if (!isTauri()) return null;
  if (!ipcDiagnostics) {
    void platform()
      .then((m) => {
        ipcDiagnostics = m;
      })
      .catch(ignored('IPC diagnostics are optional when the desktop module fails to load'));
    return null;
  }
  return ipcDiagnostics.getLastIpcCommand();
}

export function desktopAdmin(): DesktopAdmin {
  return deferredAsync(
    platform().then((m) => m.createDesktopAdmin()),
    'DesktopAdmin',
  );
}

/** Web links open in the system browser instead of navigating the app. */
export function installDesktopLinks(): void {
  void platform().then((m) => m.installExternalLinks());
}

/**
 * Mirrors the total unread count to the tray badge, taskbar/dock badge and
 * window title (src-tauri/src/tray.rs). Fire-and-forget, same as every
 * other platform-gated call here — `src/app/unreadSync.ts` is what
 * debounces and de-duplicates calls into this.
 */
export function desktopSetUnread(count: number, mentions: number): void {
  void platform()
    .then((m) => m.appSetUnread(count, mentions))
    .catch(ignored('best-effort tray badge'));
}

/** Calls `handler` when "Mark all as read" is chosen in the tray menu. Returns what stops that. */
export function onDesktopMarkAllRead(handler: () => void): () => void {
  let stopped = false;
  let stop = (): void => undefined;
  void platform()
    .then((m) => m.onMarkAllRead(handler))
    .then((off) => {
      stop = off;
      if (stopped) off();
    })
    .catch(ignored('the tray item does nothing'));
  return () => {
    stopped = true;
    stop();
  };
}

/**
 * Mirrors Settings → Behaviour's "Keep running in the tray" setting into
 * Rust, which decides hide-vs-quit at the main window's close
 * (src-tauri/src/tray.rs).
 */
export function desktopSetCloseToTray(enabled: boolean): void {
  void platform()
    .then((m) => m.appSetCloseToTray(enabled))
    .catch(ignored('best-effort close-to-tray setting'));
}

/**
 * The close handshake (docs/agents/ENCRYPTION.md, "Close handshake"): lazily wires
 * up `onFlushBeforeClose` the same way the other desktop services above do,
 * so `StorageGate` (the one caller) never has to load `@tauri-apps/*`
 * directly. A no-op in the browser build, where there's no close handshake
 * to answer.
 */
export function installFlushBeforeClose(handler: () => Promise<void>): () => void {
  if (!isTauri()) return () => undefined;
  let cancelled = false;
  let unlisten: (() => void) | null = null;
  void platform()
    .then((m) => m.onFlushBeforeClose(handler))
    .then((off) => {
      // Unregistered before the registration finished: undo it as soon as it exists.
      if (cancelled) off();
      else unlisten = off;
    })
    .catch((error: unknown) => {
      createLogger('app').error('failed to register the close handshake', error);
    });
  return () => {
    cancelled = true;
    unlisten?.();
    unlisten = null;
  };
}

/**
 * Whether the desktop app's own log floor is currently raised to Debug
 * (Settings → Data & storage → Diagnostics → "Verbose logging"). Read by
 * the Tauri sink below, so info/debug lines don't make the IPC round trip
 * at all when nobody's asked for them — Rust would drop them anyway
 * (`log_set_verbose` raises the same floor on that side).
 */
let verboseLogging = false;
let desktopLogSinkInstalled = false;

/**
 * Routes the scoped logger's lines (`src/core/lib/log.ts`) to the desktop
 * app's own log via `frontend_log`: warn/error always, info/debug only
 * while verbose logging is on. Installed once, unconditionally (a no-op
 * outside Tauri) — so logging reaches the terminal/log file even for
 * errors that happen before a Snowdrop instance exists.
 */
function installDesktopLogSink(): void {
  if (!isTauri() || desktopLogSinkInstalled) return;
  desktopLogSinkInstalled = true;
  addLogSink({
    write: (level, scope, message) => {
      if ((level === 'info' || level === 'debug') && !verboseLogging) return;
      void platform()
        .then((m) => {
          m.sendFrontendLog(level, scope, message);
        })
        // The log sink cannot log its own failure: that would feed it again.
        // eslint-disable-next-line no-restricted-syntax
        .catch(() => {});
    },
  });
  // Startup phase timing is always sent (at info, so it only reaches the log
  // under `SNOWDROP_LOG=info` or verbose logging) — not gated on the
  // verbose toggle, which the persisted setting only applies much later.
  setStartupSink((name, elapsedMs) => {
    void platform()
      .then((m) => {
        m.sendFrontendLog('info', 'startup', `${name} at ${elapsedMs} ms`);
      })
      // The log sink cannot log its own failure: that would feed it again.
      // eslint-disable-next-line no-restricted-syntax
      .catch(() => {});
  });
}

/**
 * Settings → Data & storage → Diagnostics (desktop only; null in the
 * browser build via `AppServices.logs`). `setVerbose` updates both the
 * Rust-side floor and this module's own gating flag above, so the sink's
 * behaviour follows it immediately — `createSnowdrop` calls it once at
 * boot with the persisted setting, and again whenever
 * `behaviour.verboseLogging` changes (including from the Diagnostics
 * switch, which just updates that setting).
 */
export function desktopLogAdmin(): LogAdmin {
  return {
    recent: (maxBytes) =>
      platform()
        .then((m) => m.logRecent(maxBytes))
        .catch((error: unknown) => {
          ignore(error, 'the log is unreadable; show an empty tail');
          return '';
        }),
    setVerbose: (verbose) => {
      verboseLogging = verbose;
      return platform()
        .then((m) => m.logSetVerbose(verbose))
        .catch(ignored('best-effort verbose logging switch'));
    },
    openFolder: () => {
      void platform()
        .then((m) => m.logOpenFolder())
        .catch(ignored('best-effort open of the log folder'));
    },
  };
}

/**
 * Benign browser noise some WebKitGTK (and older Chromium) builds still
 * report as a real `window.onerror`, not just a console warning — logging
 * it floods the desktop log with something nobody can act on. Matched by
 * message only (both the current and the older Chromium wording), never by
 * type, so nothing else gets swallowed with it.
 */
const BENIGN_WINDOW_ERRORS = new Set([
  'ResizeObserver loop completed with undelivered notifications.',
  'ResizeObserver loop limit exceeded',
]);

function isBenignWindowError(event: ErrorEvent): boolean {
  const message = event.error instanceof Error ? event.error.message : event.message;
  return BENIGN_WINDOW_ERRORS.has(message);
}

/**
 * Desktop and browser alike: an uncaught window error, an unhandled
 * rejection, or (via the returned reporter) a caught render error is logged
 * at scope `app` — console always (dev visibility), the desktop sink too
 * once `installDesktopLogSink` has registered it, so a blank window run
 * from a terminal still says what failed. Returns the reporter for React's
 * root error callbacks (`main.tsx`, `AppErrorBoundary`).
 */
export function installTerminalErrorLog(): (error: unknown, where: string) => void {
  installDesktopLogSink();
  const log = createLogger('app');
  const report = (error: unknown, where: string): void => {
    log.error(where, error);
  };
  window.addEventListener('error', (event) => {
    if (isBenignWindowError(event)) return;
    report(event.error ?? event.message, 'uncaught error');
  });
  window.addEventListener('unhandledrejection', (event) => {
    report(event.reason, 'unhandled rejection');
  });
  return report;
}

/** Native formats absent from WebKit's ClipboardEvent (Linux screenshots and file-manager copies). */
export async function desktopClipboardFiles(): Promise<File[]> {
  return (await platform()).readClipboardFiles();
}

/**
 * Settings → Behaviour → "Link previews" (desktop only; see
 * `src-tauri/src/link_preview.rs`). Resolves to `undefined` for "no preview"
 * — a blocked scraper, a timeout, a page with nothing usable — never an
 * error for those ordinary cases.
 */
export async function desktopLinkPreviewFetch(
  url: string,
  signal?: AbortSignal,
): Promise<OutgoingLinkPreview | undefined> {
  signal?.throwIfAborted();
  const preview = await (await platform()).linkPreviewFetch(url);
  // The Rust fetch itself cannot be cancelled (no cancellation in the command), so an aborted one
  // finishes unseen: its picture's object URL is released here, as nobody will show it.
  if (signal?.aborted) {
    if (preview?.image?.previewUrl) URL.revokeObjectURL(preview.image.previewUrl);
    signal.throwIfAborted();
  }
  return preview;
}
