/**
 * Typed failures of the signal-cli transport, so callers (and the UI via
 * `error.kind`) can tell "daemon not running" from "rate limited" from
 * "that person isn't on Signal" without parsing strings.
 */
import { AppError, describeError, type ErrorOutcome } from '@/core/lib/errors';
import type { RecipientFailure } from '../types';

export { describeError };

export type SignalCliErrorKind =
  /** fetch failed: daemon not running, wrong URL, proxy down. */
  | 'unreachable'
  | 'timeout'
  /** Non-2xx HTTP status (421 = Host header rejected, 400 = unknown account on /events). */
  | 'http'
  /** No signal-cli program was found (desktop app; the message says how to install it). */
  | 'not-installed'
  /** A connection setting was rejected (desktop app: signal-cli path, account, daemon URL). */
  | 'config'
  /** The daemon answered with something that isn't the JSON we expect. */
  | 'invalid-response'
  /** The transport resolved something that isn't a valid JSON-RPC reply at all (not an object, or missing both `result` and `error`). */
  | 'protocol'
  /** The daemon has no registered/linked account (start the link flow). */
  | 'no-account'
  /**
   * A previously-linked account (`connection.account`) didn't come back from
   * `listAccounts` — signal-cli's own MultiAccountManager dropped it after a
   * transient failure checking it against the server on startup, and never
   * retries on its own. Distinct from `no-account`: never route this to the
   * (destructive) relink screen, only reconnect with backoff.
   */
  | 'account-unavailable'
  /**
   * Single-account daemon (`signal-cli -a +X daemon`): it can't tell us which
   * account it serves, so the user must enter it (settings `connection.account`).
   */
  | 'account-required'
  /**
   * The server refuses this computer's account: the phone removed the device. Only ever said on
   * evidence (signal-cli's own `registered: false`, or the daemon's "User … is not registered."),
   * never for a network failure or an account that has merely not loaded.
   */
  | 'account-refused'
  /** Linking again reached a different account; nothing of it was kept. */
  | 'wrong-account'
  // JSON-RPC error codes (SignalJsonRpcCommandHandler):
  | 'user' // -1  bad input, group not found, …
  | 'unregistered' // -1 with "is not registered"
  | 'io' // -3
  | 'untrusted-identity' // -4
  | 'rate-limited' // -5
  | 'captcha-rejected' // -6
  | 'invalid-params' // -32602 / -32600
  | 'method-not-found' // -32601 (older daemon)
  | 'internal' // -32603
  /** A send reached nobody; see `recipientFailures`. */
  | 'send-failed'
  | 'aborted'
  /** The file is bigger than we'll pull through JSON; rejected locally, before any RPC call. */
  | 'too-large'
  // Desktop app: the local, encrypted signal-cli data (src-tauri/src/vault/). `connect`
  // returns the first and third; `getAttachment` the second, for that one file only.
  /** The vault's manifests can't be read: nothing was touched, and a retry changes nothing. */
  | 'vault-corrupt'
  /** One blob in the vault is missing or fails to decrypt. */
  | 'vault-blob-corrupt'
  /** No RAM-backed directory to run signal-cli in. */
  | 'no-ram-dir';

export interface SignalCliErrorInit {
  code?: number;
  status?: number;
  data?: unknown;
  recipientFailures?: RecipientFailure[];
  retryAfterSec?: number;
  cause?: unknown;
  /** The request reached the daemon and was answered, so what it asked for may have happened. */
  requestSent?: boolean;
  /** Overrides what the kind and `requestSent` say (an abort before anything was sent: `not-sent`). */
  outcome?: ErrorOutcome;
}

export class SignalCliError extends AppError {
  override name = 'SignalCliError';
  readonly code: number | undefined;
  readonly status: number | undefined;
  readonly data: unknown;
  readonly recipientFailures: RecipientFailure[] | undefined;
  readonly retryAfterSec: number | undefined;
  /**
   * Set only where the code can tell the request was written and answered
   * (the reply's body then failed). A failed `fetch` can't say whether the
   * request left, so `unreachable` never sets it.
   */
  readonly requestSent: boolean;

  declare readonly kind: SignalCliErrorKind;

  constructor(kind: SignalCliErrorKind, message: string, init: SignalCliErrorInit = {}) {
    super(kind, message, {
      transient: isTransient(kind, init.status),
      outcome: init.outcome ?? outcomeOf(kind, init.requestSent === true),
      source: 'signal-cli',
      ...(init.cause === undefined ? {} : { cause: init.cause }),
    });
    this.code = init.code;
    this.status = init.status;
    this.data = init.data;
    this.recipientFailures = init.recipientFailures;
    this.retryAfterSec = init.retryAfterSec;
    this.requestSent = init.requestSent === true;
  }
}

/** Worth retrying automatically (transient transport trouble). */
function isTransient(kind: SignalCliErrorKind, status: number | undefined): boolean {
  return (
    kind === 'unreachable' ||
    kind === 'timeout' ||
    kind === 'io' ||
    kind === 'account-unavailable' ||
    (kind === 'http' && (status ?? 0) >= 500)
  );
}

/**
 * A timeout, or a request that was written and then failed to be answered
 * properly, may have been carried out; a failed connection or an aborted
 * call can't say; anything else was answered with a refusal.
 */
function outcomeOf(kind: SignalCliErrorKind, requestSent: boolean): ErrorOutcome {
  if (kind === 'timeout' || requestSent) return 'maybe-sent';
  if (kind === 'unreachable' || kind === 'aborted') return 'unknown';
  return 'not-sent';
}

export function isSignalCliError(error: unknown): error is SignalCliError {
  return error instanceof SignalCliError;
}

/** Maps a JSON-RPC error object to our error kind. */
export function kindForRpcCode(code: number, message: string): SignalCliErrorKind {
  switch (code) {
    case -1:
      return /not registered/iu.test(message) ? 'unregistered' : 'user';
    case -3:
      return 'io';
    case -4:
      return 'untrusted-identity';
    case -5:
      return 'rate-limited';
    case -6:
      return 'captcha-rejected';
    case -32600:
    case -32602:
      return 'invalid-params';
    case -32601:
      return 'method-not-found';
    default:
      return 'internal';
  }
}
