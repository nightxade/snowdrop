/** Whom the new message window lists for what is typed. */
import { test } from 'vitest';
import { composableContacts, type Contact } from '@/core/domain';
import { searchNewMessage } from '@/ui/features/newChat/model';
import { golden, Random } from './golden';

const NAMES = [
  ...['Ada Lovelace', 'Ben Franklin', 'Cal Newport', 'Zoë Åberg', 'zoe', 'Bea', 'Beatrix Holm'],
  ...['山田', '🎉 Crew', 'Ana Lima', 'ana lima', '+1 202 555 0123', 'O’Neil-Smith', ''],
];
const NUMBERS = [
  ...['+12025550123', '+12025550190', '+442071234567', '+447911123456', '+33 1 55 55 01 23'],
];
const QUERIES = [
  ...['', '  ', 'a', 'be', 'ben', 'zoe', 'al', '山', 'zzz', '555', '55', '555 01', '+44 20', '+1'],
  ...['+1 (202) 555-0123', '(202) 555-0190', '202-555-0190', '07911 123456', '+44 7911 123456'],
  ...['0044 7911 123456', '@carol.42', 'carol.42', 'carol', ' @ada ', '12345', '1234', '🎉'],
];

interface Case {
  query: string;
  own: string | null;
  contacts: {
    id: string;
    name: string;
    number: string | null;
    not: 'isSelf' | 'blocked' | 'hidden' | 'unregistered' | null;
  }[];
}

test('new message', () => {
  const random = new Random(43);
  const cases = Array.from({ length: 500 }, (): Case => ({
    query: random.pick(QUERIES),
    own: random.pick([null, '+12025550100', '+447911123400']),
    contacts: Array.from({ length: random.int(0, 9) }, (_, n) => ({
      id: `person-${n}`,
      name: random.pick(NAMES),
      number: random.chance(0.6) ? random.pick(NUMBERS) : null,
      not: random.chance(0.15)
        ? random.pick(['isSelf', 'blocked', 'hidden', 'unregistered'] as const)
        : null,
    })),
  }));
  golden('view', 'new_message', cases, (it) => {
    const contacts = it.contacts.map(({ number, not, ...contact }): Contact => ({
      ...contact,
      color: '#123456',
      ...(number ? { number } : {}),
      ...(not ? { [not]: true } : {}),
    }));
    const listed = composableContacts(
      Object.fromEntries(contacts.map((contact) => [contact.id, contact])),
      null,
    );
    const { find, needsCountryCode, ...found } = searchNewMessage(
      it.query,
      listed,
      it.own ?? undefined,
    );
    return {
      people: found.contacts.map((match) => [match.contact.id, match.indices]),
      find: find && (find.kind === 'phone' ? { phone: find.e164 } : { username: find.username }),
      needsCountryCode,
    };
  });
});
