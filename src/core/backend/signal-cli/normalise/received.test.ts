/**
 * What a sender controls in a received message (the time, a reaction, how
 * many files, the names around it) and how far it is trusted.
 */
import { describe, expect, it } from 'vitest';
import { messageId, MAX_ATTACHMENTS } from '@/core/domain';
import {
  ALICE,
  ALICE_NUMBER,
  dataMessage,
  GROUP_ID,
  receive,
  SELF_ACI,
  SELF_NUMBER,
  T0,
} from '../fixtures/envelopes';
import { decodeOrThrow } from '../validate';
import { wireContact, wireGroup } from '../wire';
import { toContact, toGroupConversation } from './directory';
import { normaliseReceive } from './envelope';
import type { AdapterEvent, NormaliseContext } from './types';

const NOW = T0 + 1_000;

function run(payload: unknown, overrides: Partial<NormaliseContext> = {}): AdapterEvent[] {
  const context: NormaliseContext = {
    selfId: SELF_ACI,
    selfAliases: new Set([SELF_ACI, SELF_NUMBER]),
    resolvePeer: (id) => id,
    now: NOW,
    nameOf: (id) => ({ [ALICE]: 'Alice' })[id],
    debug: () => undefined,
    ...overrides,
  };
  return normaliseReceive(payload, context);
}

function message(events: AdapterEvent[]) {
  expect(events.map((e) => e.kind)).toEqual(['message']);
  return (events[0] as Extract<AdapterEvent, { kind: 'message' }>).payload;
}

const HUGE = 9e15; // beyond the Date range (8.64e15)

describe('a sender time outside the Date range', () => {
  const huge = (fields: object, envelope: object = {}) =>
    receive('alice', {
      timestamp: HUGE,
      dataMessage: dataMessage({ timestamp: HUGE, message: 'hi', ...fields }),
      ...envelope,
    });

  it('becomes the server receive time', () => {
    const m = message(run(huge({}, { serverReceivedTimestamp: T0 + 150 })));
    expect(m.sentAt).toBe(T0 + 150);
    expect(m.id).toBe(messageId(ALICE, T0 + 150));
  });

  it('becomes the local receive time when the server time is missing or itself out of range', () => {
    expect(message(run(huge({}, { serverReceivedTimestamp: null }))).sentAt).toBe(NOW);
    expect(message(run(huge({}, { serverReceivedTimestamp: HUGE }))).sentAt).toBe(NOW);
  });

  it('is replaced for the user’s own synced message and for an edit too', () => {
    const own = receive('self', {
      timestamp: HUGE,
      syncMessage: {
        sentMessage: {
          destination: ALICE,
          destinationNumber: null,
          destinationUuid: ALICE,
          ...dataMessage({ timestamp: HUGE, message: 'mine' }),
        },
      },
    });
    expect(message(run(own)).sentAt).toBe(T0 + 150);
    const edit = receive('alice', {
      timestamp: HUGE,
      editMessage: {
        targetSentTimestamp: T0 - 1,
        dataMessage: dataMessage({ timestamp: HUGE, message: 'edited' }),
      },
    });
    const events = run(edit);
    expect(events.map((e) => e.kind)).toEqual(['messageEdited']);
    expect((events[0] as Extract<AdapterEvent, { kind: 'messageEdited' }>).payload.editedAt).toBe(
      T0 + 150,
    );
  });

  it('is replaced on a system line too', () => {
    const timer = huge({ message: null, isExpirationUpdate: true, expiresInSeconds: 60 });
    const events = run(timer);
    const line = events.find((e) => e.kind === 'message') as Extract<
      AdapterEvent,
      { kind: 'message' }
    >;
    expect(line.payload.sentAt).toBe(T0 + 150);
  });

  it('leaves a real time alone', () => {
    const ok = receive('alice', {
      dataMessage: dataMessage({ timestamp: T0 + 5, message: 'hi' }),
    });
    expect(message(run(ok)).sentAt).toBe(T0 + 5);
  });
});

describe('reactions', () => {
  const react = (emoji: string) =>
    receive('alice', {
      dataMessage: dataMessage({
        timestamp: T0 + 40,
        reaction: {
          emoji,
          targetAuthor: SELF_NUMBER,
          targetAuthorNumber: SELF_NUMBER,
          targetAuthorUuid: SELF_ACI,
          targetSentTimestamp: T0 - 5,
          isRemove: false,
        },
      }),
    });

  it.each(['👍', '❤️', '❤', '👍🏽', '🇫🇮', '👨‍👩‍👧‍👦', '🏳️‍🌈', '1️⃣', '🏴󠁧󠁢󠁥󠁮󠁧󠁿'])(
    'keeps the single emoji %s',
    (emoji) => {
      expect(run(react(emoji)).map((e) => e.kind)).toEqual(['reaction']);
    },
  );

  it.each([
    ['text', 'FREE CRYPTO click here'],
    ['empty', ''],
    ['two emoji', '👍👍'],
    ['emoji and text', '👍 ok'],
    ['a digit', '2'],
    ['a letter', 'a'],
    ['a long run', '👍'.repeat(40)],
    ['a long sequence of joined emoji', '👍\u200D'.repeat(40)],
    ['960 characters', 'x'.repeat(960)],
    ['a zero-width space', '\u200B'],
  ])('drops %s', (_name, emoji) => {
    expect(run(react(emoji))).toEqual([]);
  });
});

describe('how much one message may carry', () => {
  const attachment = (i: number) => ({
    contentType: 'image/jpeg',
    filename: `f${i}.jpg`,
    id: `id${i}.jpg`,
    size: 10,
    width: 10,
    height: 10,
  });
  const many = (n: number) => Array.from({ length: n }, (_, i) => attachment(i));

  it('keeps at most MAX_ATTACHMENTS attachments, the first ones', () => {
    const m = message(
      run(receive('alice', { dataMessage: dataMessage({ message: 'x', attachments: many(500) }) })),
    );
    expect(m.attachments).toHaveLength(MAX_ATTACHMENTS);
    expect(m.attachments[0]?.id).toBe('id0.jpg');
    const fewer = message(
      run(receive('alice', { dataMessage: dataMessage({ message: 'x', attachments: many(3) }) })),
    );
    expect(fewer.attachments).toHaveLength(3);
  });

  it('keeps one link preview', () => {
    const previews = Array.from({ length: 50 }, (_, i) => ({
      url: `https://example.com/${i}`,
      title: `t${i}`,
    }));
    const m = message(
      run(receive('alice', { dataMessage: dataMessage({ message: 'x', previews }) })),
    );
    expect(m.previews).toEqual([{ url: 'https://example.com/0', title: 't0' }]);
  });

  it('keeps one quoted attachment', () => {
    const quote = {
      id: T0 - 1,
      author: ALICE_NUMBER,
      authorNumber: ALICE_NUMBER,
      authorUuid: ALICE,
      text: 'hello',
      attachments: Array.from({ length: 40 }, (_, i) => ({
        contentType: 'image/jpeg',
        filename: `q${i}.jpg`,
      })),
    };
    const m = message(run(receive('alice', { dataMessage: dataMessage({ message: 'x', quote }) })));
    expect(m.quote?.attachments).toEqual([{ contentType: 'image/jpeg', fileName: 'q0.jpg' }]);
  });
});

describe('names and titles from the directory', () => {
  const contact = (extra: object) =>
    toContact(
      decodeOrThrow(wireContact, { uuid: ALICE, number: ALICE_NUMBER, ...extra }),
      SELF_ACI,
    );
  const group = (extra: object) =>
    toGroupConversation(
      decodeOrThrow(wireGroup, {
        id: GROUP_ID,
        members: [{ uuid: ALICE, number: ALICE_NUMBER }],
        ...extra,
      }),
      (id) => id,
      0,
    );

  it('strips bidi controls and zero-width characters from a contact name', () => {
    expect(contact({ name: 'Ana \u202Eevil\u200B' })?.name).toBe('Ana evil');
    expect(contact({ givenName: 'Ana\u2067', familyName: '\u2060Li' })?.name).toBe('Ana Li');
    expect(
      contact({ profile: { givenName: 'Bo\u200Eb', familyName: null, about: 'hi\u202E' } }),
    ).toMatchObject({ name: 'Bob', profileGivenName: 'Bob', about: 'hi' });
  });

  it.each(['\u200B', '\u3164', '\u115F\u1160', '\uFFA0', '\uFEFF', ' \u200D ', '\u2062'])(
    'treats a name of only invisible characters (%j) as none and falls back to the number',
    (blank) => {
      expect(contact({ name: blank })?.name).toBe(ALICE_NUMBER);
      expect(contact({ nickName: blank, givenName: 'Ana' })?.name).toBe('Ana');
    },
  );

  it('falls back to the username, then to Unknown, for an invisible name', () => {
    const wire = (extra: object) =>
      toContact(decodeOrThrow(wireContact, { uuid: ALICE, ...extra }), SELF_ACI);
    expect(wire({ name: '\u3164', username: 'ana.42' })?.name).toBe('ana.42');
    expect(wire({ name: '\u3164' })?.name).toBe('Unknown');
  });

  it('keeps joined emoji and flags inside a name intact', () => {
    expect(contact({ name: 'Fam 👨‍👩‍👧‍👦 🏳️‍🌈 🇫🇮' })?.name).toBe('Fam 👨‍👩‍👧‍👦 🏳️‍🌈 🇫🇮');
  });

  it('keeps a zero-width non-joiner between letters (Persian spelling)', () => {
    expect(contact({ name: 'می\u200Cخواهم' })?.name).toBe('می\u200Cخواهم');
  });

  it('cleans a group title, description and member labels', () => {
    const g = group({
      name: 'Club \u2067group\u200B',
      description: 'about\u202E us',
      members: [{ uuid: ALICE, number: ALICE_NUMBER, label: 'Lead\u200F', labelEmoji: '\u200B' }],
    });
    expect(g.title).toBe('Club group');
    expect(g.description).toBe('about us');
    expect(g.memberLabels).toEqual({ [ALICE]: { label: 'Lead' } });
  });

  it('gives a group whose title is only invisible characters the unnamed title', () => {
    expect(group({ name: '\u3164' }).title).toBe('Unnamed group');
  });

  it('cleans the sender name used in a decrypt-failure line', () => {
    const failure = {
      account: SELF_NUMBER,
      exception: { message: 'No session', type: 'ProtocolNoSessionException' },
      envelope: {
        sourceNumber: ALICE_NUMBER,
        sourceUuid: ALICE,
        sourceName: 'Eve \u202Edoom',
        sourceDevice: 1,
        timestamp: T0 + 7,
      },
    };
    const m = message(run(failure, { nameOf: () => undefined }));
    expect(m.systemText).toBe(
      "Couldn't decrypt a message from Eve doom. Check the safety number on your phone.",
    );
    const blank = { ...failure, envelope: { ...failure.envelope, sourceName: '\u3164' } };
    expect(message(run(blank, { nameOf: () => undefined })).systemText).toContain(ALICE);
  });
});

describe('numbers a sender controls', () => {
  const at = (timestamp: number, fields: object = {}) =>
    receive('alice', {
      dataMessage: dataMessage({ timestamp, message: 'hi', ...fields }),
      serverReceivedTimestamp: T0 + 150,
    });

  it.each([T0 + 0.5, -5, 0, 1e300])(
    'treats a sent time of %s as not a real time and uses the server receive time',
    (timestamp) => {
      const m = message(run(at(timestamp)));
      expect(m.sentAt).toBe(T0 + 150);
      expect(m.id).toBe(messageId(ALICE, T0 + 150));
    },
  );

  it('drops a target time that is not a positive whole number, with the reaction that names it', () => {
    const react = (targetSentTimestamp: number) =>
      receive('alice', {
        dataMessage: dataMessage({
          timestamp: T0 + 40,
          reaction: {
            emoji: '👍',
            targetAuthor: SELF_NUMBER,
            targetAuthorNumber: SELF_NUMBER,
            targetAuthorUuid: SELF_ACI,
            targetSentTimestamp,
            isRemove: false,
          },
        }),
      });
    expect(run(react(T0 - 5)).map((e) => e.kind)).toEqual(['reaction']);
    for (const bad of [T0 + 0.5, -5, 0]) expect(run(react(bad))).toEqual([]);
  });

  it('clamps a disappearing-message timer to what the protocol can carry', () => {
    const MAX = 4_294_967_295;
    const peer = message(run(at(T0 + 5, { expiresInSeconds: 1e300 })));
    expect(peer.expiresAfterReadMs).toBe(MAX * 1000);
    const own = message(
      run(
        receive('self', {
          timestamp: T0 + 5,
          serverReceivedTimestamp: T0 + 150,
          syncMessage: {
            sentMessage: {
              destination: ALICE,
              destinationNumber: null,
              destinationUuid: ALICE,
              ...dataMessage({ timestamp: T0 + 5, message: 'mine', expiresInSeconds: 1e300 }),
            },
          },
        }),
      ),
    );
    expect(own.expiresAt).toBe(T0 + 150 + MAX * 1000);
    expect(Number.isNaN(new Date(own.expiresAt ?? Number.NaN).getTime())).toBe(false);
    const update = run(
      at(T0 + 6, { message: null, isExpirationUpdate: true, expiresInSeconds: 1e300 }),
    );
    expect(update.find((e) => e.kind === 'expirationChanged')).toMatchObject({ seconds: MAX });
  });

  it('never turns a group message with an empty group id into a direct message', () => {
    const group = (groupId: unknown) =>
      receive('alice', {
        dataMessage: dataMessage({
          message: 'hi',
          groupInfo: { groupId, groupName: null, revision: 1, type: 'DELIVER' },
        }),
      });
    expect(run(group(''))).toEqual([]);
    expect(run(group(5))).toEqual([]);
    expect(message(run(group(GROUP_ID))).conversationId).toBe(`group:${GROUP_ID}`);
    const typing = receive('alice', {
      typingMessage: { action: 'STARTED', timestamp: T0 + 900, groupId: '' },
      serverReceivedTimestamp: T0 + 900,
    });
    expect(run(typing)).toEqual([]);
  });
});

describe('a sync message from someone else', () => {
  const body = {
    syncMessage: {
      sentMessage: {
        destination: ALICE,
        destinationNumber: null,
        destinationUuid: ALICE,
        ...dataMessage({ message: 'forged' }),
      },
      readMessages: [{ sender: ALICE, senderNumber: null, senderUuid: ALICE, timestamp: T0 }],
      messageRequestResponse: { type: 'BLOCK', threadAci: ALICE },
      verified: { destinationAci: ALICE, state: 'VERIFIED' },
    },
  };

  it('is not acted on, whatever it carries', () => {
    expect(run(receive('alice', body))).toEqual([]);
  });

  it('is acted on when it comes from one of our own devices', () => {
    expect(run(receive('self', body)).map((e) => e.kind)).toEqual([
      'message',
      'readSync',
      'messageRequestResponse',
      'identityVerified',
    ]);
  });
});
