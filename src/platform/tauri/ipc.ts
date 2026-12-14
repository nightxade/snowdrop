/**
 * The webview side of Snowdrop's Tauri commands (src-tauri/src/commands.rs).
 * The only module that touches `@tauri-apps/api`; everything else in the
 * desktop platform layer takes a `TauriIpc`, so tests pass a fake.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { DesktopErrorKind } from '@/core/backend';
import { AppError, createLogger, toAppError } from '@/core/lib';
import type { DesktopConnection } from '@/core/stores';

export interface TauriIpc {
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  /** Resolves (with an unlisten function) once the listener is registered. */
  // The payload type is the caller's to state, as with Tauri's own listen.
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters
  listen<T>(event: string, handler: (payload: T) => void): Promise<() => void>;
}

const perfLog = createLogger('perf');

/** A command slower than this logs a `perf` warning (never its args or result). */
const SLOW_IPC_MS = 200;

/** A command's name and when it started, in `performance.now()` units. */
export interface LastIpcCommand {
  command: string;
  startedAt: number;
}

let lastIpcCommand: LastIpcCommand | null = null;

/**
 * The most recently *started* real IPC command, whether or not it has
 * resolved yet — command name only, never args or results. Read by the
 * main-thread stall detector (`src/app/perf.ts`) to report, as context for
 * a stall, whichever command was in flight when the gap began.
 */
export function getLastIpcCommand(): LastIpcCommand | null {
  return lastIpcCommand;
}

/** `TauriIpc` plus commands whose whole request body is raw bytes (no JSON, no base64); `headers` carry the rest. */
export interface TauriBytesIpc extends TauriIpc {
  invokeBytes<T>(command: string, bytes: ArrayBuffer, headers: Record<string, string>): Promise<T>;
}

export const tauriIpc: TauriBytesIpc = {
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    const startedAt = performance.now();
    lastIpcCommand = { command, startedAt };
    const reportIfSlow = (): void => {
      const ms = performance.now() - startedAt;
      if (ms > SLOW_IPC_MS) perfLog.warn(`slow IPC ${command} ${Math.round(ms)} ms`);
    };
    return invoke<T>(command, args).then(
      (value) => {
        reportIfSlow();
        return value;
      },
      (error: unknown) => {
        reportIfSlow();
        throw error;
      },
    );
  },
  invokeBytes<T>(command: string, bytes: ArrayBuffer, headers: Record<string, string>): Promise<T> {
    lastIpcCommand = { command, startedAt: performance.now() };
    return invoke<T>(command, bytes, { headers });
  },
  listen: (event, handler) =>
    listen(event, (e) => {
      handler(e.payload as never);
    }),
};

/** Event names emitted by the Rust side (src-tauri/src/lib.rs). */
export const EVENT_RECEIVE = 'signal-cli://event';
export const EVENT_STATE = 'signal-cli://state';

/** An error from a command: `{ kind, message }` (src-tauri/src/error.rs). */
export interface CommandError {
  kind: DesktopErrorKind;
  message: string;
}

/** An error from a command, as the UI-facing `{ kind, message }`; anything unrecognised is `internal`. */
export function asCommandError(error: unknown): CommandError {
  const { kind, message } = toAppError(error);
  return { kind: kind === 'unknown' ? 'internal' : (kind as CommandError['kind']), message };
}

/** A reply from the Rust side that isn't the shape its command promises; a real `Error`, so it is safe to `throw`. */
export class IpcValidationError extends AppError {
  override readonly name = 'IpcValidationError';

  constructor(message: string) {
    super('invalid-response', message);
  }
}

/** The connect configuration the Rust side expects (`ConnectConfig`). */
export function connectConfig(desktop: DesktopConnection): Record<string, unknown> {
  if (desktop.mode === 'external') return { mode: 'external', url: desktop.externalUrl.trim() };
  return {
    mode: 'spawn',
    binaryPath: desktop.binaryPath.trim() || null,
    account: desktop.account.trim() || null,
  };
}
