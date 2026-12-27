/** How each kind of failure is told. */
import { test } from 'vitest';
import { AppError, type ErrorKind, type ErrorOutcome } from '@/core/lib';
import { describeFailure, describeSendFailure, friendlyAppError } from '@/ui/lib/connectionErrors';
import { golden } from './golden';

const KINDS: ErrorKind[] = [
  ...(['unreachable', 'connection-lost', 'timeout', 'http', 'not-installed', 'config'] as const),
  ...(['invalid-response', 'protocol', 'no-account', 'account-unavailable'] as const),
  ...(['account-required', 'account-refused', 'wrong-account', 'aborted', 'cancelled'] as const),
  ...(['too-large', 'user', 'unregistered', 'io', 'untrusted-identity', 'rate-limited'] as const),
  ...(['captcha-rejected', 'invalid-params', 'method-not-found', 'unsupported'] as const),
  ...(['internal', 'send-failed', 'keyring-unavailable', 'keyring-locked'] as const),
  ...(['keyring-corrupt', 'keyring-secret-missing', 'auth-failed', 'slot-missing'] as const),
  ...(['last-unlock-method', 'keys-file-corrupt', 'recovery-code-typo', 'vault-corrupt'] as const),
  ...(['vault-blob-corrupt', 'no-ram-dir', 'already-running', 'storage-locked'] as const),
  'unknown',
];

const DETAILS = [
  '',
  'Something else.',
  'A CheckSum mismatch: a, not b',
  'No space left on device',
  'Rejected the Host header',
  'User +15550001111 is not registered.',
  'Failed: User a-b is not registered',
  'The user +15550002222 is not registered.',
  'SuperUser x is not registered. User  is not registered',
];
const OUTCOMES: ErrorOutcome[] = ['not-sent', 'maybe-sent', 'unknown'];

test('failures', () => {
  const inputs = KINDS.flatMap((kind) =>
    DETAILS.flatMap((detail) =>
      [false, true].map((fromSignalCli) => ({ kind, detail, fromSignalCli })),
    ),
  );
  golden('app', 'failures', inputs, ({ kind, detail, fromSignalCli }) => {
    const error = (outcome?: ErrorOutcome) =>
      new AppError(kind, detail, {
        ...(outcome && { outcome }),
        ...(fromSignalCli && { source: 'signal-cli' }),
      });
    return {
      connection: friendlyAppError(error()),
      call: describeFailure(error(), 'Fallback'),
      sending: [undefined, ...OUTCOMES].map((o) => describeSendFailure(error(o), 'Fallback')),
    };
  });
});
