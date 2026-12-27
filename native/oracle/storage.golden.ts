/** What the screens about encryption say of a passphrase and a recovery key. */
import { test } from 'vitest';
import {
  groupRecoveryCode,
  passphraseFieldProblem,
  passphraseProblem,
  passphraseStrength,
  unlockReasonCopy,
  tryAgainLabel,
} from '@/ui/features/onboarding/storageCopy';
import { golden } from './golden';

const PASSPHRASES = [
  ...[
    '',
    ' ',
    '         ',
    '\u00a0\u2003\ufeff',
    'a',
    'abcdefg',
    'abcdefgh',
    'Abcdefg1',
    '12345678901',
  ],
  ...[
    'abcdefghijkl',
    'abcdefghijk1',
    'ABCDEFGHIJKL',
    'abcdefghijklmno',
    'abcdefghijklmnop',
    'ääääääää',
  ],
  ...['ääääääääääää', '🎉🎉🎉', '🎉🎉🎉🎉', '🎉🎉🎉🎉🎉🎉', 'correct horse', ' padded  '],
];
const CODES = [
  '',
  '0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ-7K2M',
  '0123456789abcdefghjkmnpqrstvwxyz7k2m',
  ' ab-c d_e·f ',
  'abcde',
];
const REASONS = [
  ...(['keyringUnavailable', 'keyringLocked', 'keyringSecretMissing'] as const),
  ...(['passphraseRequired', null] as const),
];

test('passphrases', () => {
  golden('view', 'passphrases', PASSPHRASES, (value) => ({
    strength: passphraseStrength(value),
    problem: passphraseFieldProblem(value),
    confirmed: passphraseProblem(value, value),
    other: passphraseProblem(value, `${value}x`),
  }));
});

test('recovery keys', () => {
  golden('view', 'recovery-keys', CODES, groupRecoveryCode);
});

test('locked', () => {
  const inputs = REASONS.flatMap((reason) => [true, false].map((open) => ({ reason, open })));
  golden('view', 'locked', inputs, ({ reason, open }) => ({
    ...unlockReasonCopy(reason, open),
    again: tryAgainLabel(reason),
  }));
});
