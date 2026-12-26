import { test } from 'vitest';
import {
  avatarKey,
  classifyRecipientInput,
  composableContacts,
  normalizeProfileText,
  parsePhoneInput,
  parseUsernameInput,
  pinnedText,
  profileChangeText,
  requestAnswerText,
  type AvatarRef,
  type Contact,
  type ConversationId,
} from '@/core/domain';
import { contact, PEOPLE } from './fixtures';
import { golden, Random } from './golden';

const many = <T>(n: number, make: () => T): T[] => Array.from({ length: n }, make);

const NAMES = [
  ...['', ' ', 'a', 'A', 'á', 'a\u0301', 'ab', 'a b', 'a-b', 'a_b', 'Ana', 'ana', 'Anna', 'Bo'],
  ...['z', 'Zoë', 'Zoe', 'zoé', 'å', 'ä', 'ö', 'o', 'oe', 'ø', 'æ', 'ae', 'ß', 'ss', 'i', 'I'],
  ...['ı', 'İ', 'ç', 'č', 'ch', 'h', '+15550100', '+15550111', '1', '10', '2', '_x', '.x', '(x)'],
  ...[
    '👍',
    '🎉 Crew',
    '山田',
    'かな',
    'カナ',
    '한글',
    'Ωmega',
    'Яна',
    'אבי',
    'علي',
    '\u200bx',
    '©',
  ],
];

test('contacts', () => {
  const random = new Random(60);
  const person = (id: string): Contact => {
    const c = contact(random, id);
    c.name = random.pick(NAMES) + (random.chance(0.2) ? random.pick(NAMES) : '');
    return c;
  };
  const cases = ['en-GB', 'sv-SE', 'de-DE', 'da-DK', 'tr-TR', 'ja-JP'].flatMap((locale) =>
    many(locale === 'en-GB' ? 500 : 60, () => {
      const ids = [...PEOPLE, 'Ana', 'á', 'z9', 'z10'].filter(() => random.chance(0.6));
      return {
        locale,
        selfId: random.pick([null, 'me', 'ana']),
        contacts: ids.map(person),
      };
    }),
  );
  const plain = String.prototype.localeCompare;
  golden('domain', 'composable_contacts', cases, (it) => {
    const order = new Intl.Collator(it.locale);
    // The rule takes the system's order: stand each locale in for it.
    String.prototype.localeCompare = function (this: string, other: string) {
      return order.compare(this, other);
    };
    try {
      return composableContacts(
        Object.fromEntries(it.contacts.map((c) => [c.id, c])),
        it.selfId,
      ).map((c) => c.id);
    } finally {
      String.prototype.localeCompare = plain;
    }
  });
});

test('recipient', () => {
  const random = new Random(61);
  const WRITTEN = [
    ...['+1 (202) 555-0123', '+44 7911 123456', '  +49.30.1234567 ', '0044 7911 123456', '00'],
    ...['(202) 555-0123', '1 202 555 0123', '202-555-0123', '102 555 0123', '07911 123456'],
    ...['alice', '+', '+123456', '+1234567890123456', '+0123456789', '+1 202 555 0123 ext 4', ''],
    ...['555', '+4479', 'alice.42', '@alice.42', '  _bob_9.123  ', 'alice.', 'alice.4', 'al.42'],
    ...['9lives.42', `${'a'.repeat(33)}.42`, `${'a'.repeat(32)}.42`, 'alice-b.42', '202.555'],
    ...['alice.00', 'alice.007', 'alice.01', 'alice.012', '@@alice.42', 'abc.42.42', 'ábc.42'],
    ...['abc.٤٢', '+١٢٣٤٥٦٧٨', '+1\u00a0202\u3000555\n0123', '+1\u0085 2025550123'],
    ...['\ufeff+12025550123\ufeff', '12345678901', '2025550123', '12025550123', '22025550123'],
  ];
  const PIECES = [
    ...[
      '+',
      '0',
      '00',
      '1',
      '2',
      '5',
      '555',
      '0123',
      ' ',
      '(',
      ')',
      '.',
      '-',
      '@',
      '_',
      'a',
      'abc',
    ],
    ...['.42', '.00', '.0', '7', 'x', '\u00a0', '\t', '7911', '202'],
  ];
  const texts = [
    ...WRITTEN,
    ...many(3000, () => random.list(1, 8, () => random.pick(PIECES)).join('')),
  ];
  const self = () => random.pick([undefined, '+12025550100', '+447911123456', '+1', '12025550100']);
  const cases = texts.flatMap((text, i) =>
    i < WRITTEN.length
      ? [undefined, '+12025550100', '+447911123456'].map((selfNumber) => ({ text, selfNumber }))
      : [{ text, selfNumber: self() }],
  );
  golden('domain', 'recipient', cases, (it) => ({
    phone: parsePhoneInput(it.text, it.selfNumber),
    username: parseUsernameInput(it.text),
    classified: classifyRecipientInput(it.text, it.selfNumber),
  }));
});

test('wording', () => {
  const random = new Random(62);
  const texts = ['', ' a \r\n\r b\n', '\ufeffx\u0085', 'a\u2028b', '  ', '\u00a0y\u3000', 'a\n\n'];
  golden('domain', 'profile_text', texts, normalizeProfileText);
  const names = ['', 'Mira', 'You', 'Ana Ó'];
  golden(
    'domain',
    'timeline_lines',
    many(200, () => ({
      actor: random.pick(names),
      old: random.pick(names),
      now: random.pick(names),
      saved: random.pick([null, ...names]),
      answer: random.pick(['accepted', 'blocked', 'unblocked', 'reported'] as const),
      group: random.chance(0.5),
    })),
    (it) => ({
      pinned: pinnedText(it.actor),
      profile: profileChangeText({ oldName: it.old, newName: it.now }, it.saved ?? undefined),
      request: requestAnswerText(it.answer, it.group, it.saved ?? undefined),
    }),
  );
  const refs: AvatarRef[] = [
    { kind: 'contact', id: 'ana' },
    { kind: 'contact', id: '+15550100' },
    { kind: 'group', id: 'group:g1' as ConversationId },
  ];
  golden('domain', 'avatar_key', refs, avatarKey);
});
