import { describe, it } from 'vitest';
import {
  featuresForVersion,
  supportsHistoryStickerPack,
} from '@/core/backend/signal-cli/capabilities';
import { AVATAR_CONCURRENCY, sniffAvatarType } from '@/core/backend/signal-cli/avatars';
import {
  base64ToBytes,
  safeMediaType,
  sniffStickerMediaType,
  thumbnailEdge,
} from '@/core/backend/signal-cli/attachments';
import { kindForRpcCode, SignalCliError } from '@/core/backend/signal-cli/errors';
import { fixtures } from '@/core/backend/signal-cli/fixtures/envelopes';
import { GroupChangeTracker } from '@/core/backend/signal-cli/groupChanges';
import { BackupDirectory, backupUuid } from '@/core/backend/signal-cli/history/directory';
import { backupMessage } from '@/core/backend/signal-cli/history/messages';
import { decimal, hexBytes, sentTime, uint32 } from '@/core/backend/signal-cli/history/wire';
import { SelfIdentity } from '@/core/backend/signal-cli/identity';
import {
  toContact,
  toDirectConversation,
  toGroupConversation,
} from '@/core/backend/signal-cli/normalise/directory';
import { normaliseReceive } from '@/core/backend/signal-cli/normalise/envelope';
import type { AdapterEvent } from '@/core/backend/signal-cli/normalise/types';
import {
  enrichSendError,
  groupChangeParams,
  messageParams,
  newGroupParams,
  pinDurationParam,
  pollCreateParams,
  pollVoteParams,
  profileParams,
  quoteAttachmentParams,
  recipientFailures,
  stickerParam,
  summariseReadReplies,
  targetParams,
  toDataUri,
} from '@/core/backend/signal-cli/params';
import { DirectPeers } from '@/core/backend/signal-cli/peers';
import { SseParser } from '@/core/backend/signal-cli/sse';
import { decode } from '@/core/backend/signal-cli/validate';
import {
  wireContact,
  wireSendResult,
  wireStickerPacks,
  wireIdentities,
  wireContacts,
  wireGroups,
} from '@/core/backend/signal-cli/wire';
import { serverReceivedAt } from '@/core/backend/serverTime';
import type { ConversationId } from '@/core/domain';
import { createMemoryStorage } from '@/core/persistence';
import { golden, Random } from './golden';

const CRATE = 'signal-cli';

const SELF = 'f0000000-0000-4000-8000-000000000000';
const SELF_NUMBER = '+15550000000';
const ALICE = 'a1111111-1111-4111-8111-111111111111';
const ALICE_NUMBER = '+15550001111';
const BOB = 'b2222222-2222-4222-8222-222222222222';
const BOB_NUMBER = '+15550002222';
const GROUP = 'Z3JvdXAtb25l';
const T0 = 1_790_000_000_000;

type Json = Record<string, unknown>;
const isObj = (v: unknown): v is Json => typeof v === 'object' && v !== null && !Array.isArray(v);

/** Values no field expects, to put where one is. */
const JUNK: unknown[] = [null, '', 'x', 0, -1, 1.5, 1e300, true, false, [], {}, [null], '12', ' '];

const TEXTS = [
  '',
  'hi',
  'hello there',
  'hey \ufffc, look',
  '\ufffc\ufffc',
  '👨‍👩‍👧 family',
  'e\u0301cole 🇫🇮 ok',
  ' \u202eevil\u202c ',
  'a\u200bb',
  '\ufeff',
  'می\u200cخوام',
  'x\u200dy',
  '👩\u200d🚀',
  '\u3164',
  'line\nbreak',
];
const NAMES = [
  'Ana',
  'Zoë',
  '  Bo  ',
  '',
  '\u200b',
  '\u202eeve',
  '👨‍👩‍👧‍👦 Cy',
  'می\u200cخوا',
  'a\u200db',
  '\u115f\u1160',
];
const EMOJI = [
  '👍',
  '❤️',
  '❤',
  '👍🏽',
  '🇫🇮',
  '1️⃣',
  '#⃣',
  '1',
  '#',
  'ok',
  '👍👍',
  '',
  ' 👍',
  '🏳️‍🌈',
  '👨‍👩‍👧‍👦',
  '©',
  '™️',
  '🐱‍👤',
  'a👍',
];
const STYLES = [
  'BOLD',
  'ITALIC',
  'STRIKETHROUGH',
  'MONOSPACE',
  'SPOILER',
  'NONE',
  'bold',
  'Italic',
  'ſpoiler',
  'constructor',
  '',
];
const TYPES = [
  'image/jpeg',
  'video/mp4',
  'audio/aac',
  'application/pdf',
  '',
  'Image/PNG',
  'image/svg+xml',
  'text/html; charset=x',
];

class Gen {
  constructor(readonly r: Random) {}

  maybe(target: Json, key: string, make: () => unknown, p = 0.5): void {
    if (this.r.chance(p)) target[key] = make();
  }

  uuid(): string {
    return this.r.pick([SELF, ALICE, BOB]);
  }
  number(): string {
    return this.r.pick([SELF_NUMBER, ALICE_NUMBER, BOB_NUMBER, '+15550009999']);
  }
  /** A person as the daemon addresses them: uuid and number, each sometimes absent. */
  address(target: Json, uuidKey: string, numberKey: string, legacy?: string, p = 0.75): void {
    this.maybe(target, uuidKey, () => (this.r.chance(0.05) ? '' : this.uuid()), p);
    this.maybe(target, numberKey, () => this.number(), p);
    if (legacy)
      this.maybe(target, legacy, () => this.r.pick([this.number(), this.uuid(), 'legacy']), 0.3);
  }

  time(): number {
    const near = T0 + this.r.int(-100, 100);
    if (this.r.chance(0.85)) return near;
    return this.r.pick([
      0,
      -5,
      1.5,
      1e300,
      8.64e15,
      8.64e15 + 2,
      2 ** 53,
      2 ** 53 - 1,
      1,
      near + 0.5,
    ]);
  }
  /** A small number, sometimes absurd. */
  num(): number {
    return this.r.chance(0.8)
      ? this.r.int(0, 2000)
      : this.r.pick([-1, -1000, 0.5, 1e300, 4_294_967_295, 4_294_967_296, 2 ** 53, -1e300]);
  }
  text(): string {
    return this.r.chance(0.7)
      ? this.r.pick(TEXTS)
      : this.r.list(0, 5, () => this.r.pick(TEXTS)).join(' ');
  }
  offset(): number {
    return this.r.chance(0.85) ? this.r.int(-3, 24) : this.r.pick([1.5, 1e300, -1e300, 2 ** 53]);
  }

  mention(): Json {
    const m: Json = { start: this.offset(), length: this.offset() };
    this.address(m, 'uuid', 'number', 'name', 0.6);
    return m;
  }
  style(): unknown {
    if (this.r.chance(0.2))
      return this.r.pick([
        '0:4:BOLD',
        '2:3:italic',
        '1:1:',
        'x',
        '-1:2:BOLD',
        '0:2:BOLD\n',
        '99999999999999999999:1:BOLD',
        '0:3:SPOILER',
      ]);
    return { style: this.r.pick(STYLES), start: this.offset(), length: this.offset() };
  }
  attachment(): Json {
    const a: Json = {};
    this.maybe(a, 'contentType', () => this.r.pick(TYPES), 0.85);
    this.maybe(a, 'filename', () => this.r.pick(['a.jpg', '', '\u202egpj.exe', 'x:y.pdf']));
    this.maybe(a, 'id', () => this.r.pick(['att1.jpg', 'att2', '']), 0.7);
    this.maybe(a, 'size', () => this.num());
    this.maybe(a, 'width', () => this.num());
    this.maybe(a, 'height', () => this.num());
    this.maybe(a, 'isVoiceNote', () => this.r.chance(0.5), 0.3);
    this.maybe(a, 'clientUuid', () => this.r.pick(['', 'Y2xpZW50']), 0.2);
    this.maybe(a, 'digest', () => this.r.pick(['', 'ZGlnZXN0']), 0.2);
    this.maybe(a, 'uploadTimestamp', () => this.time(), 0.2);
    this.maybe(a, 'caption', () => 'cap', 0.1);
    return a;
  }
  preview(): Json {
    const p: Json = {};
    this.maybe(p, 'url', () => this.r.pick(['https://example.com/a', '', 'x']), 0.85);
    this.maybe(p, 'title', () => this.r.pick(['T', '', '\u202eT']));
    this.maybe(p, 'description', () => this.r.pick(['D', '']));
    this.maybe(p, 'image', () => this.attachment(), 0.4);
    return p;
  }
  quote(): Json {
    const q: Json = {};
    this.maybe(q, 'id', () => this.time(), 0.93);
    this.address(q, 'authorUuid', 'authorNumber', 'author', 0.6);
    this.maybe(q, 'text', () => this.text(), 0.6);
    this.maybe(q, 'mentions', () => this.r.list(0, 2, () => this.mention()), 0.3);
    this.maybe(q, 'textStyles', () => this.r.list(0, 2, () => this.style()), 0.3);
    this.maybe(
      q,
      'attachments',
      () =>
        this.r.list(0, 3, () => {
          const a: Json = {};
          this.maybe(a, 'contentType', () => this.r.pick(TYPES), 0.8);
          this.maybe(a, 'filename', () => this.r.pick(['', 'n.png', '\u202ex']));
          this.maybe(a, 'thumbnail', () =>
            this.r.chance(0.8) ? { id: this.r.pick(['t1', 't2', '']) } : 'no',
          );
          return a;
        }),
      0.4,
    );
    return q;
  }
  target(): Json {
    const t: Json = {};
    this.address(t, 'targetAuthorUuid', 'targetAuthorNumber', 'targetAuthor', 0.6);
    this.maybe(t, 'targetSentTimestamp', () => this.time(), 0.93);
    return t;
  }
  groupInfo(): Json {
    const g: Json = {};
    this.maybe(g, 'groupId', () => (this.r.chance(0.95) ? GROUP : this.r.pick(['', 5])), 0.96);
    this.maybe(g, 'type', () => this.r.pick(['DELIVER', 'UPDATE', 'UPDATE', 'other']), 0.7);
    this.maybe(g, 'revision', () => this.num(), 0.2);
    this.maybe(g, 'groupName', () => 'Club', 0.2);
    return g;
  }

  /** One kind of content laid onto a data message. */
  readonly content: ((d: Json) => void)[] = [
    (d) => (d.message = this.text()),
    (d) => (d.message = this.text()),
    (d) => (d.attachments = this.r.list(0, 3, () => this.attachment())),
    (d) => (d.quote = this.quote()),
    (d) => (d.mentions = this.r.list(0, 3, () => this.mention())),
    (d) => (d.textStyles = this.r.list(0, 4, () => this.style())),
    (d) => (d.previews = this.r.list(0, 2, () => this.preview())),
    (d) => {
      const s: Json = {};
      this.maybe(s, 'packId', () => this.r.pick(['a1b2', '']), 0.9);
      this.maybe(s, 'stickerId', () => this.num(), 0.9);
      d.sticker = s;
    },
    (d) => {
      const x = this.target();
      this.maybe(x, 'emoji', () => this.r.pick(EMOJI), 0.95);
      this.maybe(x, 'isRemove', () => this.r.chance(0.5));
      d.reaction = x;
    },
    (d) => (d.remoteDelete = this.r.chance(0.85) ? { timestamp: this.time() } : {}),
    (d) => (d.adminDelete = this.target()),
    (d) => (d.pinMessage = { ...this.target(), pinDurationSeconds: this.num() }),
    (d) => (d.unpinMessage = this.target()),
    (d) => {
      const p: Json = {};
      this.maybe(
        p,
        'question',
        () =>
          this.r.pick(['Where?', '', '\u202e', 'q'.repeat(200), 'q'.repeat(201), '👨‍👩‍👧'.repeat(200)]),
        0.95,
      );
      this.maybe(p, 'allowMultiple', () => this.r.chance(0.5));
      this.maybe(
        p,
        'options',
        () => {
          const n = this.r.pick([0, 1, 2, 2, 3, 10, 11]);
          const options = Array.from({ length: n }, (_, i) => `o${i}`) as unknown[];
          if (n > 0 && this.r.chance(0.3))
            options[0] = this.r.pick(['', 5, 'é'.repeat(100), 'e\u0301'.repeat(101), '\u202e']);
          return options;
        },
        0.95,
      );
      d.pollCreate = p;
    },
    (d) => {
      const v: Json = {};
      this.address(v, 'authorUuid', 'authorNumber', 'author', 0.6);
      this.maybe(v, 'targetSentTimestamp', () => this.time(), 0.93);
      this.maybe(v, 'optionIndexes', () =>
        this.r.list(0, 4, () => this.r.pick([0, 1, 2, 2, 9, 12, -1, 0.5, 'a'])),
      );
      this.maybe(v, 'voteCount', () => this.num());
      d.pollVote = v;
    },
    (d) => (d.pollTerminate = this.r.chance(0.85) ? { targetSentTimestamp: this.time() } : {}),
    (d) => {
      d.isExpirationUpdate = this.r.chance(0.85);
      this.maybe(
        d,
        'expiresInSeconds',
        () => this.r.pick([0, 1, 30, 90, 3600, 604800, 2419200, 45000, this.num()]),
        0.8,
      );
    },
    (d) => (d.expiresInSeconds = this.r.pick([0, 5, 3600, this.num()])),
    (d) => (d.viewOnce = this.r.chance(0.8)),
    (d) => (d.payment = this.r.pick([{}, null, 1])),
    (d) => (d.groupCallUpdate = this.r.pick([{ eraId: 'e' }, null, {}])),
    (d) =>
      (d.contacts = this.r.list(0, 3, () => {
        const c: Json = {};
        this.maybe(c, 'name', () => {
          const n: Json = {};
          this.maybe(n, 'nickname', () => this.r.pick(NAMES), 0.3);
          this.maybe(n, 'given', () => this.r.pick(NAMES));
          this.maybe(n, 'family', () => this.r.pick(NAMES), 0.3);
          return n;
        });
        this.maybe(c, 'organization', () => this.r.pick(['Org', '']), 0.3);
        this.maybe(
          c,
          'avatar',
          () => ({ attachment: this.r.pick([{ id: 'c1' }, { id: '' }, null, {}]) }),
          0.3,
        );
        return c;
      })),
    (d) =>
      (d.customEmoji = this.r.list(0, 2, () => {
        const e: Json = {};
        this.maybe(e, 'name', () => this.r.pick(['party', '']), 0.9);
        this.maybe(e, 'attachment', () => this.attachment(), 0.9);
        return e;
      })),
    (d) => (d.isProfileKeyUpdate = true),
    (d) => (d.storyContext = { sentTimestamp: T0 }),
  ];

  data(withTimestamp = true): Json {
    const d: Json = {};
    if (withTimestamp) d.timestamp = this.time();
    if (this.r.chance(0.5)) d.message = this.text();
    const n = this.r.pick([0, 1, 1, 1, 2, 2, 3, 5]);
    for (let i = 0; i < n; i++) this.r.pick(this.content)(d);
    this.maybe(d, 'groupInfo', () => this.groupInfo(), 0.35);
    this.maybe(d, 'unknownField', () => ({ nested: [1] }), 0.05);
    return d;
  }

  edit(): Json {
    const e: Json = {};
    this.maybe(e, 'targetSentTimestamp', () => this.time(), 0.94);
    this.maybe(e, 'dataMessage', () => this.data(this.r.chance(0.95)), 0.94);
    return e;
  }

  conversationRef(): Json {
    const c: Json = {};
    this.maybe(c, 'threadServiceId', () => this.r.pick([ALICE, `PNI:${BOB}`, '', 'PNI:']), 0.4);
    this.maybe(c, 'threadE164', () => this.number(), 0.4);
    this.maybe(c, 'threadGroupId', () => this.r.pick([GROUP, '']), 0.3);
    return c;
  }
  messageRef(): Json {
    const m: Json = {};
    this.maybe(m, 'authorServiceId', () => this.r.pick([ALICE, `PNI:${BOB}`, SELF, '']), 0.6);
    this.maybe(m, 'authorE164', () => this.number(), 0.4);
    this.maybe(m, 'sentTimestamp', () => this.time(), 0.93);
    return m;
  }
  deleteForMe(): Json {
    const d: Json = {};
    const refs = () => this.r.list(0, 2, () => this.messageRef());
    this.maybe(
      d,
      'messageDeletes',
      () =>
        this.r.list(0, 2, () => ({
          conversation: this.r.chance(0.9) ? this.conversationRef() : null,
          messages: refs(),
        })),
      0.4,
    );
    this.maybe(
      d,
      'conversationDeletes',
      () =>
        this.r.list(0, 2, () => {
          const x: Json = { conversation: this.conversationRef(), mostRecentMessages: refs() };
          this.maybe(x, 'mostRecentNonExpiringMessages', refs);
          this.maybe(x, 'isFullDelete', () => this.r.chance(0.5));
          return x;
        }),
      0.3,
    );
    this.maybe(
      d,
      'localOnlyConversationDeletes',
      () => this.r.list(0, 2, () => ({ conversation: this.conversationRef() })),
      0.2,
    );
    this.maybe(
      d,
      'attachmentDeletes',
      () =>
        this.r.list(0, 2, () => {
          const x: Json = {};
          this.maybe(x, 'conversation', () => this.conversationRef(), 0.9);
          this.maybe(x, 'targetMessage', () => this.messageRef(), 0.9);
          this.maybe(x, 'clientUuid', () => this.r.pick(['u', '']), 0.4);
          this.maybe(x, 'fallbackDigest', () => this.r.pick(['d', '']), 0.4);
          this.maybe(x, 'fallbackPlaintextHash', () => this.r.pick(['h', '']), 0.3);
          return x;
        }),
      0.3,
    );
    return d;
  }

  sync(): Json {
    const s: Json = {};
    const parts: (() => void)[] = [
      () => {
        const sent: Json = {};
        this.address(sent, 'destinationUuid', 'destinationNumber', 'destination', 0.55);
        if (this.r.chance(0.75)) Object.assign(sent, this.data(this.r.chance(0.95)));
        this.maybe(sent, 'editMessage', () => this.edit(), 0.2);
        s.sentMessage = sent;
      },
      () =>
        (s.readMessages = this.r.list(0, 3, () => {
          const m: Json = {};
          this.address(m, 'senderUuid', 'senderNumber', 'sender', 0.5);
          this.maybe(m, 'timestamp', () => this.time(), 0.93);
          return m;
        })),
      () => (s.deleteForMe = this.deleteForMe()),
      () => {
        const a: Json = {};
        this.maybe(
          a,
          'type',
          () =>
            this.r.pick([
              'ACCEPT',
              'DELETE',
              'BLOCK',
              'BLOCK_AND_DELETE',
              'SPAM',
              'BLOCK_AND_SPAM',
              'UNBLOCK_AND_ACCEPT',
              'UNKNOWN',
              'accept',
            ]),
          0.9,
        );
        this.maybe(a, 'threadAci', () => this.r.pick([ALICE, '', SELF]), 0.5);
        this.maybe(a, 'threadE164', () => this.number(), 0.4);
        this.maybe(a, 'groupId', () => this.r.pick([GROUP, GROUP, '']), 0.2);
        s.messageRequestResponse = a;
      },
      () => {
        const v: Json = {};
        this.maybe(v, 'destinationAci', () => this.r.pick([ALICE, '', SELF]), 0.6);
        this.maybe(v, 'destinationNumber', () => this.number(), 0.4);
        this.maybe(
          v,
          'state',
          () => this.r.pick(['DEFAULT', 'VERIFIED', 'UNVERIFIED', 'other']),
          0.9,
        );
        s.verified = v;
      },
      () =>
        (s.type = this.r.pick([
          'CONTACTS_SYNC',
          'GROUPS_SYNC',
          'REQUEST_SYNC',
          '',
          'x'.repeat(80),
        ])),
      () => (s.blockedNumbers = this.r.list(0, 2, () => this.r.pick([ALICE_NUMBER, 5]))),
      () => (s.blockedGroupIds = this.r.list(0, 2, () => GROUP)),
    ];
    const n = this.r.pick([0, 1, 1, 1, 2, 3]);
    for (let i = 0; i < n; i++) this.r.pick(parts)();
    return s;
  }

  envelope(): Json {
    const e: Json = {};
    const who = this.r.pick([SELF, ALICE, ALICE, BOB]);
    const number = who === SELF ? SELF_NUMBER : who === ALICE ? ALICE_NUMBER : BOB_NUMBER;
    this.maybe(e, 'sourceUuid', () => who, 0.85);
    this.maybe(e, 'sourceNumber', () => number, 0.7);
    this.maybe(e, 'source', () => number, 0.3);
    this.maybe(e, 'sourceName', () => this.r.pick(NAMES), 0.5);
    this.maybe(e, 'sourceDevice', () => this.num(), 0.2);
    this.maybe(e, 'timestamp', () => this.time(), 0.98);
    this.maybe(
      e,
      'serverReceivedTimestamp',
      () => (this.r.chance(0.7) ? T0 + this.r.int(-20_000, 2000) : this.time()),
      0.7,
    );
    const kinds: (() => void)[] = [
      () => (e.dataMessage = this.data(this.r.chance(0.97))),
      () => (e.dataMessage = this.data(true)),
      () => (e.dataMessage = this.data(true)),
      () => (e.editMessage = this.edit()),
      () => {
        e.syncMessage = this.sync();
        e.sourceUuid = this.r.chance(0.9) ? SELF : ALICE;
      },
      () => {
        e.syncMessage = this.sync();
        e.sourceUuid = SELF;
      },
      () => {
        const x: Json = {};
        for (const key of ['isDelivery', 'isRead', 'isViewed'])
          this.maybe(x, key, () => this.r.chance(0.5), 0.6);
        this.maybe(x, 'timestamps', () => this.r.list(0, 3, () => this.time()), 0.85);
        this.maybe(x, 'when', () => this.time(), 0.5);
        e.receiptMessage = x;
      },
      () => {
        const x: Json = {};
        this.maybe(
          x,
          'action',
          () => this.r.pick(['STARTED', 'STOPPED', 'started', 'ſtarted', '']),
          0.93,
        );
        this.maybe(x, 'timestamp', () =>
          this.r.chance(0.7) ? T0 - this.r.int(0, 30_000) : this.time(),
        );
        this.maybe(x, 'groupId', () => this.r.pick([GROUP, GROUP, '']), 0.3);
        e.typingMessage = x;
      },
      () => {
        if (this.r.chance(0.5)) e[this.r.pick(['callMessage', 'storyMessage'])] = {};
      },
    ];
    this.r.pick(kinds)();
    if (this.r.chance(0.06)) this.r.pick(kinds)();
    return e;
  }

  /** Puts junk over some values, anywhere in the tree. */
  spoil(value: unknown, p: number): unknown {
    if (this.r.chance(p)) return this.r.pick(JUNK);
    if (Array.isArray(value)) return value.map((v) => this.spoil(v, p));
    if (isObj(value))
      return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, this.spoil(v, p)]));
    return value;
  }

  payload(): unknown {
    const root: Json = {};
    this.maybe(root, 'account', () => SELF_NUMBER, 0.5);
    this.maybe(root, 'envelope', () => this.envelope(), 0.985);
    this.maybe(
      root,
      'exception',
      () => {
        const x: Json = {};
        this.maybe(
          x,
          'type',
          () => this.r.pick(['UntrustedIdentityException', 'ProtocolInvalidMessageException']),
          0.8,
        );
        this.maybe(x, 'message', () => 'boom');
        return x;
      },
      0.05,
    );
    if (isObj(root.exception) && isObj(root.envelope) && this.r.chance(0.7)) {
      for (const key of [
        'dataMessage',
        'editMessage',
        'syncMessage',
        'receiptMessage',
        'typingMessage',
      ])
        delete root.envelope[key];
    }
    return this.r.chance(0.22) ? this.spoil(root, this.r.pick([0.01, 0.03, 0.08])) : root;
  }
}

// ─── What the Rust types cannot hold ─────────────────────────────────────

const whole = (v: unknown, max: number): boolean =>
  typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= max;
const U32 = 4_294_967_295;
const finite = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const saturate = (v: number, min: number, max: number) =>
  Math.min(max, Math.max(min, Math.trunc(v))) + 0;

/**
 * The one difference allowed between the two: sizes and counts no real client sends (negative,
 * fractional, beyond the integer type) are absent or clamped in Rust. TypeScript is asked about the
 * payload with them treated the same way.
 */
function narrow(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(narrow);
  if (!isObj(value)) return value;
  const out: Json = {};
  for (const [key, v] of Object.entries(value)) out[key] = narrow(v);
  if (finite(out.size) && !whole(out.size, Number.MAX_SAFE_INTEGER)) delete out.size;
  for (const key of ['width', 'height'])
    if (finite(out[key]) && !whole(out[key], U32)) delete out[key];
  if (isObj(out.sticker) && finite(out.sticker.stickerId) && !whole(out.sticker.stickerId, U32))
    delete out.sticker;
  if (isObj(out.pollVote)) {
    const vote = out.pollVote;
    if (finite(vote.voteCount)) vote.voteCount = saturate(vote.voteCount, 0, U32);
    if (
      Array.isArray(vote.optionIndexes) &&
      vote.optionIndexes.some((i) => finite(i) && !whole(i, U32))
    )
      delete out.pollVote.targetSentTimestamp;
  }
  if (finite(out.messageExpirationTime))
    out.messageExpirationTime = saturate(out.messageExpirationTime, 0, U32);
  if (finite(out.lastUpdateTimestamp))
    out.lastUpdateTimestamp = saturate(out.lastUpdateTimestamp, -(2 ** 53 - 1), 2 ** 53 - 1);
  return out;
}

// ─── Envelopes ───────────────────────────────────────────────────────────

interface ReceiveInput {
  payload: unknown;
  now: number;
  /** A peer known under another id. */
  peers: Record<string, string>;
  names: Record<string, string>;
}

function events(input: ReceiveInput): unknown {
  const found = normaliseReceive(narrow(input.payload), {
    selfId: SELF,
    selfAliases: new Set([SELF, SELF_NUMBER]),
    resolvePeer: (id) => (Object.hasOwn(input.peers, id) ? (input.peers[id] as string) : id),
    now: input.now,
    nameOf: (id) => (Object.hasOwn(input.names, id) ? input.names[id] : undefined),
    debug: () => undefined,
  });
  return found.map((event: AdapterEvent) => {
    if (event.kind !== 'message') return event;
    const serverAt = serverReceivedAt(event.payload);
    return serverAt === undefined ? event : { ...event, serverAt };
  });
}

function receiveInputs(): ReceiveInput[] {
  const fixed = Object.values(fixtures).flatMap((payload) => [
    { payload, now: T0 + 1000, peers: {}, names: { [ALICE]: 'Alice', [BOB]: 'Bob' } },
    { payload, now: T0 + 60_000, peers: { [ALICE]: ALICE_NUMBER }, names: {} },
  ]);
  const gen = new Gen(new Random(0x51c1));
  const r = gen.r;
  const generated = Array.from({ length: 3200 }, (): ReceiveInput => ({
    payload: gen.payload(),
    now: T0 + r.pick([0, 1000, 1000, 14_999, 20_000]),
    peers: r.pick([
      {},
      {},
      { [ALICE]: ALICE_NUMBER },
      { [BOB_NUMBER]: BOB, [ALICE_NUMBER]: ALICE },
    ]),
    names: r.pick([
      {},
      { [ALICE]: 'Alice', [BOB]: 'Bob' },
      { [ALICE]: '\u200b', [BOB]: '\u202eBob ' },
    ]),
  }));
  return [...fixed, ...generated];
}

// ─── Directory ───────────────────────────────────────────────────────────

function contactWire(g: Gen): unknown {
  const c: Json = {};
  g.address(c, 'uuid', 'number', undefined, 0.75);
  for (const key of [
    'username',
    'name',
    'givenName',
    'familyName',
    'nickName',
    'nickGivenName',
    'nickFamilyName',
  ])
    g.maybe(c, key, () => g.r.pick(NAMES), 0.25);
  for (const key of ['isBlocked', 'isHidden', 'unregistered', 'profileSharing'])
    g.maybe(c, key, () => g.r.chance(0.5), 0.3);
  g.maybe(c, 'messageExpirationTime', () => g.num(), 0.3);
  g.maybe(c, 'profile', () => {
    const p: Json = {};
    for (const key of ['givenName', 'familyName', 'about', 'aboutEmoji'])
      g.maybe(p, key, () => g.r.pick(NAMES), 0.4);
    g.maybe(p, 'hasAvatar', () => g.r.chance(0.7));
    g.maybe(p, 'lastUpdateTimestamp', () => g.r.pick([0, T0, g.num()]));
    return p;
  });
  return g.r.chance(0.2) ? g.spoil(c, 0.05) : c;
}

function groupWire(g: Gen): unknown {
  const address = () => {
    const a: Json = {};
    g.address(a, 'uuid', 'number', undefined, 0.6);
    return a;
  };
  const out: Json = {};
  g.maybe(out, 'id', () => GROUP, 0.97);
  g.maybe(out, 'name', () => g.r.pick(NAMES), 0.8);
  g.maybe(out, 'description', () => g.r.pick(NAMES), 0.4);
  for (const key of ['isMember', 'isBlocked', 'isTerminated'])
    g.maybe(out, key, () => g.r.chance(0.5), 0.4);
  g.maybe(out, 'messageExpirationTime', () => g.num(), 0.5);
  g.maybe(
    out,
    'members',
    () =>
      g.r.list(0, 4, () => {
        const m = address();
        g.maybe(m, 'isAdmin', () => g.r.chance(0.5));
        g.maybe(m, 'labelEmoji', () => g.r.pick(['⭐', '', '\u200b']), 0.25);
        g.maybe(m, 'label', () => g.r.pick(NAMES), 0.25);
        return m;
      }),
    0.9,
  );
  for (const key of ['pendingMembers', 'requestingMembers', 'banned', 'admins'])
    g.maybe(out, key, () => g.r.list(0, 3, address), 0.4);
  for (const key of ['permissionAddMember', 'permissionEditDetails', 'permissionSendMessage'])
    g.maybe(out, key, () => g.r.pick(['EVERY_MEMBER', 'ONLY_ADMINS', '', 'x']), 0.3);
  g.maybe(out, 'groupInviteLink', () => g.r.pick(['https://signal.group/#made-up', '']), 0.3);
  return g.r.chance(0.2) ? g.spoil(out, 0.05) : out;
}

type DirectoryInput =
  | { contacts: unknown; selfId: string }
  | { groups: unknown; peers: Record<string, string>; at: number }
  | { direct: string; contact: unknown; timer: number; at: number };

function directory(input: DirectoryInput): unknown {
  if ('contacts' in input) {
    const found = decode(wireContacts, narrow(input.contacts));
    if (!found.ok) return null;
    return found.value.map((c) => toContact(c, input.selfId));
  }
  if ('groups' in input) {
    const found = decode(wireGroups, narrow(input.groups));
    if (!found.ok) return null;
    return found.value.map((g) => toGroupConversation(g, (id) => input.peers[id] ?? id, input.at));
  }
  const contact = decode(wireContact, input.contact);
  return toDirectConversation(
    input.direct,
    SELF,
    contact.ok ? (toContact(contact.value, SELF) ?? undefined) : undefined,
    input.timer,
    input.at,
  );
}

function directoryInputs(): DirectoryInput[] {
  const g = new Gen(new Random(0xd17));
  const r = g.r;
  return [
    ...Array.from({ length: 300 }, () => ({
      contacts: r.chance(0.02) ? r.pick(JUNK) : r.list(1, 3, () => contactWire(g)),
      selfId: r.pick([SELF, SELF, ALICE]),
    })),
    ...Array.from({ length: 300 }, () => ({
      groups: r.chance(0.02) ? r.pick(JUNK) : r.list(1, 2, () => groupWire(g)),
      peers: r.pick([{}, { [ALICE_NUMBER]: ALICE, [BOB]: BOB_NUMBER }]),
      at: r.int(0, 9),
    })),
    ...Array.from({ length: 40 }, () => ({
      direct: r.pick([SELF, ALICE, BOB_NUMBER]),
      contact: r.chance(0.6) ? contactWire(g) : null,
      timer: r.pick([0, 30]),
      at: r.int(0, 9),
    })),
  ];
}

// ─── Params ──────────────────────────────────────────────────────────────

type ParamsInput = { call: string; args: Json };

const asError = (e: unknown) =>
  e instanceof SignalCliError
    ? { error: e.kind, message: e.message }
    : { error: 'other', message: (e as Error).message };

function params({ call, args }: ParamsInput): unknown {
  const a = args as never as Record<string, never>;
  const run = (): unknown => {
    switch (call) {
      case 'target':
        return targetParams(
          a.id as unknown as ConversationId,
          new Set([SELF, SELF_NUMBER]),
          (id) =>
            Object.hasOwn(args.addresses as Json, id)
              ? (((args.addresses as Json)[id] as string | null) ?? undefined)
              : id,
        );
      case 'dataUri':
        return toDataUri(a.type, a.name, a.base64);
      case 'profile':
        return profileParams(args as never);
      case 'groupChange':
        return groupChangeParams(a.groupId, args.change as never);
      case 'newGroup':
        return newGroupParams(args as never);
      case 'message':
        return messageParams(args as never);
      case 'pollCreate':
        return pollCreateParams(args as never);
      case 'pollVote':
        return pollVoteParams(args as never);
      case 'sticker':
        return stickerParam(a.packId, a.stickerId);
      case 'quoteAttachments':
        return quoteAttachmentParams(a.attachments);
      case 'pinDuration':
        return pinDurationParam((args.seconds as number | null) ?? undefined);
      case 'readReplies':
        return summariseReadReplies(a.replies);
      case 'recipientFailures': {
        const found = decode(wireSendResult, args.result);
        return found.ok ? recipientFailures(found.value) : null;
      }
      case 'sendError': {
        const error = new SignalCliError('user', 'Failed to send', { code: -1, data: args.data });
        const out = enrichSendError(error) as SignalCliError;
        return {
          kind: out.kind,
          failures: out.recipientFailures ?? [],
          retryAfter: out.retryAfterSec ?? null,
          outcome: out.outcome,
        };
      }
    }
    throw new Error(call);
  };
  try {
    return { ok: run() };
  } catch (e) {
    return asError(e);
  }
}

function paramsInputs(): ParamsInput[] {
  const g = new Gen(new Random(0x9a7a));
  const r = g.r;
  const out: ParamsInput[] = [];
  const many = (n: number, call: string, make: () => Json) => {
    for (let i = 0; i < n; i++) out.push({ call, args: make() });
  };
  const PADDED = [
    '',
    ' ',
    'Ana',
    '  Bo ',
    '\ufeffx\n',
    '\u0085n\u0085',
    'é',
    '👨‍👩‍👧',
    'x'.repeat(26),
    'x'.repeat(27),
    'é'.repeat(65),
    '👨‍👩‍👧'.repeat(8),
    'x'.repeat(140),
    'x'.repeat(141),
    'x'.repeat(32),
    'x'.repeat(33),
    'x'.repeat(480),
    'x'.repeat(481),
    'é'.repeat(100),
    'é'.repeat(101),
  ];
  const B64 = ['', 'AAAA', 'aGk=', 'abc+/w=='];
  const CT = [
    'image/png',
    'image/jpeg',
    'image/gif',
    'image/webp',
    'audio/webm;codecs=opus',
    'text/html',
    '',
    ' image/png ',
    'a/b/c',
    'x y/z',
    'application/vnd.a+json',
    'image/svg+xml',
    'IMAGE/PNG',
  ];
  const FN = ['a.png', '', 'x y;z,w.pdf', "it's (1)!*.txt", 'é👍.jpg', '~-_.', '#?&=+%/'];
  const ids = () => r.list(0, 2, () => r.pick([ALICE, BOB, ALICE_NUMBER]));

  many(60, 'target', () => ({
    id: r.pick([
      `dm:${ALICE}`,
      `dm:${SELF}`,
      `dm:${SELF_NUMBER}`,
      `dm:${BOB_NUMBER}`,
      `group:${GROUP}`,
      'dm:',
      'group:',
      'odd',
      '',
    ]),
    addresses: r.pick([{}, { [BOB_NUMBER]: null }, { [BOB_NUMBER]: BOB }]),
  }));
  many(80, 'dataUri', () => ({ type: r.pick(CT), name: r.pick(FN), base64: r.pick(B64) }));
  many(120, 'profile', () => {
    const p: Json = {
      givenName: r.chance(0.6) ? r.pick(['Ana', '  Bo ']) : r.pick(PADDED),
      familyName: r.chance(0.6) ? '' : r.pick(PADDED),
      about: r.chance(0.6) ? 'about' : r.pick(PADDED),
      aboutEmoji: r.pick(['', '👍', '🇫🇮', 'ab', '👨‍👩‍👧‍👦', 'x']),
    };
    g.maybe(p, 'avatar', () =>
      r.chance(0.3) ? null : { contentType: r.pick(CT), base64: r.pick(B64) },
    );
    return p;
  });
  const photo = () =>
    `data:${r.pick(['image/png', 'image/jpeg', 'image/webp', 'image/gif', 'image/bmp', 'text/plain'])};base64,${r.pick(['AAAA', '', 'aGk='])}`;
  many(160, 'groupChange', () => {
    const c: Json = {};
    g.maybe(c, 'title', () => r.pick(PADDED), 0.3);
    g.maybe(c, 'description', () => r.pick(PADDED), 0.2);
    g.maybe(c, 'avatar', photo, 0.15);
    for (const key of ['addMemberIds', 'removeMemberIds', 'addAdminIds', 'removeAdminIds'])
      g.maybe(c, key, ids, 0.2);
    g.maybe(c, 'link', () => r.pick(['off', 'on', 'approval']), 0.2);
    g.maybe(c, 'resetLink', () => r.chance(0.6), 0.2);
    g.maybe(
      c,
      'permissions',
      () => {
        const p: Json = {};
        for (const key of ['addMember', 'editDetails', 'sendMessages'])
          g.maybe(p, key, () => r.pick(['every-member', 'only-admins']));
        return p;
      },
      0.3,
    );
    return { groupId: GROUP, change: c };
  });
  many(60, 'newGroup', () => {
    const p: Json = { title: r.pick(PADDED), memberIds: ids() };
    g.maybe(p, 'avatar', photo, 0.3);
    return p;
  });
  const ranges = () =>
    r.list(0, 3, () => {
      const at = { start: r.int(0, 9), length: r.int(0, 3) };
      return r.chance(0.5)
        ? { ...at, mentionId: r.pick([ALICE, BOB_NUMBER]) }
        : { ...at, style: r.pick(['bold', 'italic', 'strikethrough', 'monospace', 'spoiler']) };
    });
  const quoted = () =>
    r.list(0, 2, () => {
      const a: Json = { contentType: r.pick(CT) };
      g.maybe(a, 'fileName', () => r.pick(['', 'a:b:c.png', 'n.pdf']));
      return a;
    });
  many(150, 'message', () => {
    const p: Json = { body: r.pick(TEXTS), ranges: ranges() };
    g.maybe(p, 'attachments', () => r.list(0, 2, () => r.pick(['data:x', '/tmp/a'])), 0.3);
    g.maybe(p, 'voiceNote', () => r.chance(0.7), 0.2);
    g.maybe(p, 'editTimestamp', () => T0, 0.2);
    g.maybe(p, 'sticker', () => 'ab:1', 0.15);
    g.maybe(
      p,
      'customEmoji',
      () => r.list(0, 2, () => ({ name: 'party', dataUrl: 'data:image/png;base64,AAAA' })),
      0.2,
    );
    g.maybe(
      p,
      'preview',
      () => {
        const v: Json = { url: 'https://example.com', title: r.pick(['', 'T']) };
        g.maybe(v, 'description', () => r.pick(['', 'D']));
        g.maybe(v, 'image', () => 'data:image/png;base64,AAAA');
        return v;
      },
      0.3,
    );
    g.maybe(
      p,
      'quote',
      () => {
        const q: Json = { authorId: ALICE, sentAt: T0, text: r.pick(TEXTS) };
        g.maybe(q, 'ranges', ranges);
        g.maybe(q, 'attachments', quoted);
        return q;
      },
      0.3,
    );
    return p;
  });
  many(100, 'pollCreate', () => ({
    question: r.pick([
      'Where?',
      ' q ',
      '',
      '  ',
      'x'.repeat(100),
      'x'.repeat(101),
      '👨‍👩‍👧'.repeat(100),
    ]),
    options: r.list(0, r.chance(0.2) ? 12 : 4, () =>
      r.pick([
        'a',
        'b',
        ' c ',
        '',
        '  ',
        'x'.repeat(100),
        'x'.repeat(101),
        '👍'.repeat(50),
        '👍'.repeat(51),
      ]),
    ),
    allowMultiple: r.chance(0.5),
  }));
  many(80, 'pollVote', () => ({
    pollAuthorId: ALICE,
    pollSentAt: r.pick([T0, T0, 1, 0]),
    optionIndexes: r.list(0, 3, () => r.pick([0, 1, 2, 9, 10])),
    voteCount: r.pick([1, 2, 0, 2_147_483_647, 2_147_483_648]),
  }));
  many(20, 'sticker', () => ({
    packId: r.pick(['ab12', 'AB', '', 'xy', 'a:b', '0f']),
    stickerId: r.pick([0, 3, 4_294_967_295]),
  }));
  many(40, 'quoteAttachments', () => ({ attachments: quoted() }));
  many(12, 'pinDuration', () => ({
    seconds: r.pick([null, 0, 1, 86_400, 2_147_483_647, 2_147_483_648, 4_294_967_295]),
  }));

  const FAILURES = [
    'SUCCESS',
    'NETWORK_FAILURE',
    'UNREGISTERED_FAILURE',
    'IDENTITY_FAILURE',
    'RATE_LIMIT_FAILURE',
    'INVALID_PRE_KEY_FAILURE',
    'constructor',
    '',
  ];
  const item = (): unknown => {
    const i: Json = {};
    g.maybe(i, 'type', () => r.pick(FAILURES), 0.92);
    g.maybe(
      i,
      'recipientAddress',
      () => {
        const a: Json = {};
        g.address(a, 'uuid', 'number', undefined, 0.5);
        return a;
      },
      0.8,
    );
    g.maybe(i, 'retryAfterSeconds', () => r.pick([0, 30, 86_400]), 0.2);
    return i;
  };
  const results = () => r.list(0, 3, item);
  many(80, 'readReplies', () => ({
    replies: r.list(0, 3, () => {
      if (r.chance(0.1)) return r.pick(JUNK);
      const x: Json = {};
      g.maybe(x, 'results', results, 0.6);
      g.maybe(
        x,
        'sync',
        () =>
          r.pick([
            'success',
            'success',
            'network',
            'skipped-no-aci',
            'error',
            'new-value',
            'none',
            5,
          ]),
        0.7,
      );
      return x;
    }),
  }));
  const reply = () => {
    const x: Json = {};
    g.maybe(x, 'timestamp', () => T0, 0.9);
    g.maybe(x, 'results', results, 0.9);
    return x;
  };
  many(60, 'recipientFailures', () => ({ result: reply() }));
  many(60, 'sendError', () => ({
    data: r.chance(0.1) ? r.pick(JUNK) : { response: r.chance(0.1) ? null : reply() },
  }));
  return out;
}

// ─── History ─────────────────────────────────────────────────────────────

const b64 = (bytes: number[]) => Buffer.from(bytes).toString('base64');
const uuidBytes = (uuid: string) => [...Buffer.from(uuid.replaceAll('-', ''), 'hex')];
const ACI_ALICE = b64(uuidBytes(ALICE));
const ACI_BOB = b64(uuidBytes(BOB));
const BYTES = [
  ACI_ALICE,
  ACI_BOB,
  b64([0, ...uuidBytes(BOB)]),
  b64([1, ...uuidBytes(BOB)]),
  '',
  '!!',
  'AAAA',
  ACI_ALICE.replace(/=+$/u, ''),
  ` ${ACI_BOB}\n`,
];

class History {
  constructor(readonly g: Gen) {}

  dec(extra: string[] = []): unknown {
    const r = this.g.r;
    if (r.chance(0.006)) return r.pick([null, 5, '01', '-1', 'x', '18446744073709551616']);
    return r.pick([...extra, String(T0 + r.int(-100, 100)), String(T0 + r.int(-100, 100))]);
  }

  clock(): unknown {
    return this.dec(this.g.r.chance(0.15) ? ['0', '9000000000000000', '18446744073709551615'] : []);
  }

  frames(): Json[] {
    const g = this.g;
    const r = g.r;
    const recipient = (id: string, body: Json, extra: Json = {}): Json => ({
      recipient: { id, ...body },
      ...extra,
    });
    const contact = (aci: string): Json => {
      const c: Json = {};
      g.maybe(c, 'aci', () => (r.chance(0.8) ? aci : r.pick(BYTES)), 0.8);
      g.maybe(c, 'e164', () => r.pick(['15550001111', '15550002222', '0']), 0.5);
      g.maybe(c, 'pni', () => r.pick(BYTES), 0.2);
      for (const key of [
        'profileGivenName',
        'profileFamilyName',
        'systemNickname',
        'systemGivenName',
        'systemFamilyName',
        'username',
      ])
        g.maybe(c, key, () => r.pick(NAMES), 0.25);
      g.maybe(c, 'nickname', () => ({ given: r.pick(NAMES), family: r.pick(NAMES) }), 0.2);
      for (const key of ['blocked', 'profileSharing']) g.maybe(c, key, () => r.chance(0.6), 0.3);
      g.maybe(c, 'visibility', () => r.pick(['HIDDEN', 'HIDDEN_MESSAGE_REQUEST', 'VISIBLE']), 0.2);
      g.maybe(c, 'notRegistered', () => ({}), 0.15);
      return c;
    };
    const group = (): Json => {
      const snapshot: Json = {};
      g.maybe(snapshot, 'title', () => ({ title: r.pick(NAMES) }), 0.8);
      g.maybe(snapshot, 'description', () => ({ descriptionText: r.pick(NAMES) }), 0.4);
      g.maybe(
        snapshot,
        'members',
        () =>
          r.list(0, 3, () => ({
            userId: r.pick(BYTES),
            role: r.pick(['ADMINISTRATOR', 'DEFAULT']),
          })),
        0.8,
      );
      const x: Json = { snapshot };
      g.maybe(x, 'blocked', () => r.chance(0.6), 0.3);
      return { group: x };
    };
    const chat = (id: string, to: string): Json => {
      const c: Json = { id, recipientId: to };
      g.maybe(c, 'expirationTimerMs', () => r.pick(['0', '30000', '604800000', '1500']), 0.4);
      g.maybe(c, 'archived', () => r.chance(0.6), 0.3);
      return { chat: c };
    };
    return [
      recipient('1', { self: {} }),
      recipient('2', { contact: contact(ACI_ALICE) }),
      recipient('3', { contact: contact(ACI_BOB) }),
      recipient('4', group(), { signalGroupId: GROUP }),
      ...(r.chance(0.2)
        ? [recipient('5', r.pick([{ releaseNotes: {} }, { distributionList: {} }]))]
        : []),
      chat('11', '2'),
      chat('12', '3'),
      chat('13', '4'),
      chat('14', r.pick(['1', '5', '2', '9'])),
    ];
  }

  pointer(): Json {
    const g = this.g;
    const r = g.r;
    const p: Json = {};
    g.maybe(p, 'contentType', () => r.pick(TYPES), 0.8);
    g.maybe(p, 'fileName', () => r.pick(['a.bin', '', '\u202ex.exe']), 0.4);
    g.maybe(p, 'blurHash', () => r.pick(['LKO2', '']), 0.3);
    g.maybe(p, 'width', () => r.pick([0, 10, -1, 1.5, '3']), 0.4);
    g.maybe(p, 'height', () => r.pick([0, 20, 4_294_967_296]), 0.4);
    g.maybe(
      p,
      'locatorInfo',
      () => {
        const l: Json = {};
        g.maybe(l, 'size', () => r.pick([0, 99, -1, '5']));
        g.maybe(l, 'encryptedDigest', () => r.pick(['ZGln', '']));
        g.maybe(l, 'key', () => 'c2VjcmV0', 0.3);
        return l;
      },
      0.6,
    );
    return p;
  }

  bodyText(): Json {
    const g = this.g;
    const r = g.r;
    const t: Json = {};
    g.maybe(t, 'body', () => g.text(), 0.9);
    g.maybe(
      t,
      'bodyRanges',
      () =>
        r.list(0, 4, () => {
          const x: Json = {};
          g.maybe(x, 'start', () => r.pick([0, 1, 3, 30, -1, 1.5]), 0.7);
          g.maybe(x, 'length', () => r.pick([0, 1, 2, 4, 50]), 0.9);
          if (r.chance(0.4)) x.mentionAci = r.pick(BYTES);
          g.maybe(
            x,
            'style',
            () => r.pick(['BOLD', 'ITALIC', 'SPOILER', 'MONOSPACE', 'STRIKETHROUGH', 'NONE']),
            0.7,
          );
          return x;
        }),
      0.4,
    );
    return t;
  }

  reactions(): unknown {
    const g = this.g;
    return g.r.list(0, 3, () => {
      const x: Json = {};
      x.authorId = g.r.pick(['1', '2', '3', '4', '9']);
      g.maybe(x, 'emoji', () => g.r.pick(EMOJI), 0.95);
      g.maybe(x, 'sentTimestamp', () => this.clock(), 0.8);
      return x;
    });
  }

  update(): Json {
    const g = this.g;
    const r = g.r;
    const timer = () =>
      r.pick([{}, { expiresInMs: '30000' }, { expiresInMs: '604800000' }, { expiresInMs: '1500' }]);
    return r.pick<() => Json>([
      () => ({
        simpleUpdate: {
          type: r.pick([
            'JOINED_SIGNAL',
            'IDENTITY_UPDATE',
            'IDENTITY_VERIFIED',
            'IDENTITY_DEFAULT',
            'CHANGE_NUMBER',
            'RELEASE_CHANNEL_DONATION_REQUEST',
            'END_SESSION',
            'CHAT_SESSION_REFRESH',
            'BAD_DECRYPT',
            'PAYMENTS_ACTIVATED',
            'PAYMENT_ACTIVATION_REQUEST',
            'UNSUPPORTED_PROTOCOL_MESSAGE',
            'REPORTED_SPAM',
            'BLOCKED',
            'UNBLOCKED',
            'MESSAGE_REQUEST_ACCEPTED',
            'NEW',
            'UNKNOWN',
          ]),
        },
      }),
      () => ({ expirationTimerChange: timer() }),
      () => ({
        profileChange: r.pick([
          {},
          { previousName: 'A', newName: 'B' },
          { previousName: 'A' },
          { previousName: '\u202eA', newName: '\u202e' },
        ]),
      }),
      () => ({
        individualCall: {
          type: r.pick(['VIDEO_CALL', 'AUDIO_CALL']),
          state: r.pick(['MISSED', 'MISSED_NOTIFICATION_PROFILE', 'NOT_ACCEPTED', 'ACCEPTED']),
          direction: r.pick(['OUTGOING', 'INCOMING']),
        },
      }),
      () => ({ groupCall: r.pick([{}, { state: 'MISSED' }, { state: 'JOINED' }]) }),
      () => ({
        groupChange: {
          updates: r.list(0, 3, () =>
            r.pick<Json>([
              { groupNameUpdate: { newGroupName: r.pick(['N', '', '\u202e']) } },
              { groupNameUpdate: {} },
              { groupExpirationTimerUpdate: timer() },
              { groupCreationUpdate: {} },
              { groupAvatarUpdate: { wasRemoved: true } },
              { groupAvatarUpdate: {} },
              { groupDescriptionUpdate: { newDescription: r.pick(['D', '']) } },
              { groupMemberAddedUpdate: {} },
            ]),
          ),
        },
      }),
      () =>
        r.pick<Json>([
          { threadMerge: {} },
          { sessionSwitchover: {} },
          { learnedProfileChange: {} },
          { pollTerminate: {} },
          { pinMessage: {} },
          { somethingNew: {} },
        ]),
    ])();
  }

  poll(): Json {
    const g = this.g;
    const r = g.r;
    const p: Json = {};
    g.maybe(p, 'question', () => r.pick(['Where?', '', '\u202eQ']), 0.95);
    g.maybe(
      p,
      'options',
      () =>
        r.list(r.pick([0, 2, 2, 2]), r.pick([2, 3, 11]), () => {
          const o: Json = {};
          g.maybe(
            o,
            'option',
            () => r.pick(['a', 'b', 'c', 'd', '', 'x'.repeat(101)].slice(0, r.chance(0.8) ? 4 : 6)),
            0.97,
          );
          g.maybe(
            o,
            'votes',
            () =>
              r.list(0, 3, () => {
                const v: Json = { voterId: r.pick(['1', '2', '3', '9']) };
                g.maybe(v, 'voteCount', () => r.pick([1, 2, 7, -1, '3']));
                return v;
              }),
            0.5,
          );
          return o;
        }),
      0.95,
    );
    g.maybe(p, 'allowMultiple', () => r.chance(0.6));
    g.maybe(p, 'hasEnded', () => r.chance(0.6), 0.3);
    g.maybe(p, 'reactions', () => this.reactions(), 0.3);
    return p;
  }

  /** The content of a ChatItem that is not a standard, deleted or view-once message. */
  extra(item: Json): void {
    const g = this.g;
    const r = g.r;
    const words = () => r.pick(NAMES.concat(['Org', '1 Example Road']));
    const fields = (keys: string[]) => {
      const x: Json = {};
      for (const key of keys) g.maybe(x, key, words, 0.3);
      return x;
    };
    const kinds: (() => void)[] = [
      () => {
        const contact: Json = {};
        g.maybe(
          contact,
          'name',
          () => fields(['nickname', 'prefix', 'givenName', 'middleName', 'familyName', 'suffix']),
          0.7,
        );
        g.maybe(contact, 'organization', words, 0.3);
        g.maybe(contact, 'number', () => [{ value: '+15550003333' }, { value: '' }, 5], 0.3);
        g.maybe(contact, 'email', () => [{ value: 'a@example.com' }], 0.3);
        g.maybe(
          contact,
          'address',
          () => [
            fields(['street', 'pobox', 'neighborhood', 'city', 'region', 'postcode', 'country']),
          ],
          0.3,
        );
        item.contactMessage = { contact, reactions: this.reactions() };
      },
      () => {
        const sticker: Json = {};
        g.maybe(sticker, 'packId', () => r.pick(['obI=', 'AAEC/w==', '', '!!', ' obI ']), 0.85);
        g.maybe(sticker, 'stickerId', () => r.pick([0, 2, -1, 1.5, '1']), 0.6);
        g.maybe(sticker, 'emoji', () => r.pick(['🐱', '', '\u202e']), 0.6);
        g.maybe(sticker, 'data', () => this.pointer(), 0.5);
        g.maybe(sticker, 'packKey', () => 'c2VjcmV0', 0.3);
        item.stickerMessage = { sticker, reactions: this.reactions() };
      },
      () => (item.poll = this.poll()),
      () => (item.poll = this.poll()),
      () => {
        const reply: Json = { reactions: this.reactions() };
        if (r.chance(0.5)) {
          const textReply: Json = { text: this.bodyText() };
          g.maybe(textReply, 'longText', () => this.pointer(), 0.3);
          reply.textReply = textReply;
        } else g.maybe(reply, 'emoji', () => r.pick(['🐱', '']), 0.8);
        item.directStoryReplyMessage = reply;
      },
      () => (item.paymentNotification = {}),
      () => (item.giftBadge = {}),
      () => (item.updateMessage = this.update()),
      () => (item.updateMessage = this.update()),
      () => (item.updateMessage = this.update()),
      () => (item.somethingNew = {}),
    ];
    r.pick(kinds)();
  }

  item(): Json {
    const g = this.g;
    const r = g.r;
    const item: Json = {};
    g.maybe(item, 'chatId', () => r.pick(['11', '12', '13', '14', '19']), 0.98);
    g.maybe(item, 'authorId', () => r.pick(['1', '2', '3', '4', '9', '2', '3']), 0.98);
    g.maybe(item, 'dateSent', () => this.clock(), 0.97);
    const direction = () => {
      const x: Json = {};
      g.maybe(x, 'dateReceived', () => this.clock(), 0.8);
      g.maybe(x, 'read', () => r.chance(0.6));
      g.maybe(x, 'sendStatus', () =>
        r.list(0, 2, () => ({
          [r.pick(['read', 'viewed', 'delivered', 'sent', 'failed', 'pending'])]: {},
        })),
      );
      return x;
    };
    if (r.chance(0.96))
      item[r.pick(['incoming', 'incoming', 'outgoing', 'directionless'])] = direction();
    g.maybe(
      item,
      'expiresInMs',
      () => r.pick(['0', '30000', '9000000000000', '18000000000000000']),
      0.2,
    );
    g.maybe(item, 'expireStartDate', () => r.pick(['0', String(T0), '1']), 0.2);
    g.maybe(
      item,
      'revisions',
      () =>
        r.list(0, 2, () => {
          const x: Json = {};
          g.maybe(x, 'dateSent', () => this.clock(), 0.8);
          g.maybe(x, 'incoming', () => ({ dateReceived: this.clock() }), 0.5);
          return x;
        }),
      0.15,
    );
    const which = r.int(0, 9);
    if (which === 0)
      item[r.pick(['remoteDeletedMessage', 'adminDeletedMessage'])] = r.chance(0.5)
        ? {}
        : { adminId: r.pick(['2', '4', '9']) };
    else if (which === 1) item.viewOnceMessage = { reactions: this.reactions() };
    else if (which <= 5) {
      const s: Json = {};
      g.maybe(s, 'text', () => this.bodyText(), 0.85);
      g.maybe(
        s,
        'quote',
        () => {
          const q: Json = {};
          g.maybe(q, 'targetSentTimestamp', () => this.clock(), 0.9);
          q.authorId = r.pick(['1', '2', '4', '9']);
          g.maybe(q, 'text', () => this.bodyText(), 0.7);
          g.maybe(q, 'type', () => r.pick(['NORMAL', 'VIEW_ONCE']), 0.5);
          g.maybe(
            q,
            'attachments',
            () =>
              r.list(0, 2, () => ({
                contentType: r.pick(TYPES),
                fileName: r.pick(['', '\u202ea', 'b.png']),
              })),
            0.3,
          );
          return q;
        },
        0.25,
      );
      g.maybe(
        s,
        'attachments',
        () =>
          r.list(0, 3, () => {
            const x: Json = {};
            g.maybe(x, 'pointer', () => this.pointer(), 0.9);
            g.maybe(x, 'flag', () => r.pick(['VOICE_MESSAGE', 1, 'GIF', 2]), 0.4);
            g.maybe(x, 'clientUuid', () => r.pick(['dXVpZA==', '']), 0.2);
            return x;
          }),
        0.35,
      );
      g.maybe(s, 'reactions', () => this.reactions(), 0.3);
      g.maybe(
        s,
        'linkPreview',
        () =>
          r.list(0, 2, () => {
            const x: Json = {};
            g.maybe(x, 'url', () => r.pick(['https://example.com', '']), 0.85);
            g.maybe(x, 'title', () => r.pick(['T', '\u202e']), 0.5);
            g.maybe(x, 'description', () => 'D', 0.3);
            g.maybe(x, 'image', () => this.pointer(), 0.4);
            return x;
          }),
        0.2,
      );
      g.maybe(s, 'longText', () => this.pointer(), 0.1);
      item.standardMessage = s;
    } else this.extra(item);
    return r.chance(0.08) ? (g.spoil(item, 0.02) as Json) : item;
  }
}

interface HistoryInput {
  frames: Json[];
  peers: Record<string, string>;
  items: Json[];
  now: number;
}

const attempt = <T>(run: () => T): T | { error: true } => {
  try {
    return run();
  } catch {
    return { error: true };
  }
};

/** Contact flags the Rust type leaves out when they are false. */
const tidy = (c: object) => Object.fromEntries(Object.entries(c).filter(([, v]) => v !== false));

function history(input: HistoryInput): unknown {
  const directory = new BackupDirectory(SELF, (id) => input.peers[id] ?? id);
  const added = input.frames.map((frame) => attempt(() => (directory.add(frame), null)));
  return {
    added,
    contacts: directory.contacts().map(tidy),
    conversations: attempt(() => directory.conversations()),
    chatIds: attempt(() =>
      [`dm:${ALICE}`, `dm:${BOB}`, `dm:${SELF}`, `group:${GROUP}`, `dm:${ALICE_NUMBER}`].map(
        (id) => directory.chatId(id) ?? null,
      ),
    ),
    messages: input.items.map((item) =>
      attempt(() =>
        backupMessage({ archiveId: 'arc1', cursor: '7', item, directory, now: input.now }),
      ),
    ),
  };
}

function historyInputs(): HistoryInput[] {
  const h = new History(new Gen(new Random(0x4157)));
  const r = h.g.r;
  return Array.from({ length: 260 }, () => ({
    frames: h.frames().map((f) => (r.chance(0.01) ? (h.g.spoil(f, 0.03) as Json) : f)),
    peers: r.pick([{}, {}, { [ALICE]: ALICE_NUMBER }]),
    items: Array.from({ length: 6 }, () => h.item()),
    now: r.pick([T0, T0 + 1_000_000]),
  }));
}

// ─── Smaller parts ───────────────────────────────────────────────────────

type MiscInput =
  | { version: string | null }
  | { bytes: string; type: string; ratio: number }
  | { code: number; message: string }
  | { kind: string; status: number | null; requestSent: boolean; outcome: string | null }
  | { peers: unknown[][]; stored: string | null }
  | { identity: string[]; pairs: (string | null)[][] }
  | { turns: unknown[][] }
  | { chunks: string[]; lastId: string }
  | { archive: unknown }
  | { packs: unknown }
  | { identities: unknown };

function peers(input: { peers: unknown[][]; stored: string | null }): unknown {
  const storage = createMemoryStorage();
  const key = 'snowdrop.signal-cli.peers.acct';
  if (input.stored !== null) storage.setItem(key, input.stored);
  let store = new DirectPeers(storage, 'acct');
  const answers = input.peers.map(([op, a, b]) => {
    const id = a as string;
    switch (op) {
      case 'pair':
        store.learnPair(
          (a ?? undefined) as string | undefined,
          (b ?? undefined) as string | undefined,
        );
        return null;
      case 'touch':
        return store.touch(id, b as number);
      case 'resolve':
        return store.resolve(id);
      case 'address':
        return store.addressFor(id) ?? null;
      case 'has':
        return store.has(id);
      default:
        store = new DirectPeers(storage, 'acct');
        return null;
    }
  });
  const saved = storage.getItem(key);
  return {
    answers,
    entries: store.entries(),
    saved: saved === null ? null : (JSON.parse(saved) as unknown),
  };
}

function misc(input: MiscInput): unknown {
  if ('version' in input) {
    const v = input.version ?? undefined;
    return {
      features: [...featuresForVersion(v)],
      historyStickerPack: supportsHistoryStickerPack(v),
    };
  }
  if ('bytes' in input) {
    const decoded = attempt(() => [...base64ToBytes(input.bytes)]);
    return {
      avatar: sniffAvatarType(input.bytes),
      decoded,
      sticker: Array.isArray(decoded) ? sniffStickerMediaType(new Uint8Array(decoded)) : null,
      safe: safeMediaType(input.type),
      edge: thumbnailEdge(input.ratio),
      concurrency: AVATAR_CONCURRENCY,
    };
  }
  if ('code' in input) return kindForRpcCode(input.code, input.message);
  if ('kind' in input) {
    const e = new SignalCliError(input.kind as never, 'm', {
      ...(input.status === null ? {} : { status: input.status }),
      requestSent: input.requestSent,
      ...(input.outcome === null ? {} : { outcome: input.outcome as never }),
    });
    return { transient: e.transient, outcome: e.outcome };
  }
  if ('peers' in input) return peers(input);
  if ('identity' in input) {
    const [self, ...others] = input.identity;
    const who = new SelfIdentity(self as string, others);
    for (const [uuid, number] of input.pairs) who.learnPair(uuid ?? undefined, number ?? undefined);
    return { aliases: [...who.aliases], number: who.number ?? null };
  }
  if ('turns' in input) {
    const tracker = new GroupChangeTracker();
    return input.turns.map(([op, id, actor]) => {
      if (op === 'arrived') {
        tracker.arrived(id as ConversationId, undefined, actor as string);
        return null;
      }
      const turn = tracker.take(id as ConversationId);
      return { last: turn.last, actor: turn.actorId };
    });
  }
  if ('chunks' in input) {
    const out: unknown[] = [];
    const parser = new SseParser(
      {
        onEvent: (e) => out.push({ event: e }),
        onRetry: (ms) => out.push({ retry: ms }),
        onComment: (c) => out.push({ comment: c }),
      },
      input.lastId,
    );
    for (const chunk of input.chunks) parser.feed(chunk);
    return { out, lastId: parser.currentLastEventId };
  }
  if ('archive' in input) {
    const v = input.archive;
    return {
      decimal: attempt(() => decimal(v)),
      sentTime: attempt(() => sentTime(v) ?? null),
      uint32: uint32(v) ?? null,
      uint32Or0: uint32(v, 0) ?? null,
      hex: hexBytes(v) ?? null,
      uuid: backupUuid(v) ?? null,
    };
  }
  if ('packs' in input) return attempt(() => decodeValue(wireStickerPacks, input.packs));
  return attempt(() => decodeValue(wireIdentities, input.identities));

  function decodeValue<T>(d: Parameters<typeof decode<T>>[0], v: unknown): unknown {
    const found = decode(d, v);
    return found.ok ? found.value : { error: true };
  }
}

function miscInputs(): MiscInput[] {
  const g = new Gen(new Random(0x315c));
  const r = g.r;
  const out: MiscInput[] = [];
  const many = (n: number, make: () => MiscInput) => {
    for (let i = 0; i < n; i++) out.push(make());
  };

  for (const n of [
    0, 1, 10, 11, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 26, 27, 28, 29, 30, 31,
  ])
    out.push({ version: `0.14.6+snowdrop-history.${n}` });
  for (const version of [
    null,
    '',
    '0.14.6',
    'snowdrop-history.',
    'snowdrop-history.x snowdrop-history.40',
    'snowdrop-history.0030',
    'snowdrop-history.99999999999999999999999',
    'snowdrop-custom-emoji.30',
    'SNOWDROP-HISTORY.30',
    'snowdrop-history.٣٠',
    'snowdrop-history.14-dirty',
  ])
    out.push({ version });

  const heads = [
    [0xff, 0xd8, 0xff],
    [0x89, 0x50, 0x4e, 0x47, 13, 10],
    [...Buffer.from('GIF89a')],
    [...Buffer.from('RIFF0000WEBPVP8 ')],
    [...Buffer.from('<svg xmlns=')],
    [0xff, 0xd8],
    [],
  ];
  many(80, () => {
    let bytes = b64([...r.pick(heads), ...r.list(0, 30, () => r.int(0, 255))]);
    if (r.chance(0.15))
      bytes = r.pick([
        `!${bytes}`,
        bytes.replace(/=+$/u, ''),
        ` ${bytes}`,
        `${bytes}=`,
        'A',
        '====',
        'AB=C',
        `${bytes.slice(0, 4)}\n${bytes.slice(4)}`,
        'QQ',
        'QR==',
      ]);
    return {
      bytes,
      type: r.pick([...TYPES, 'IMAGE/JPEG ; a=b', 'audio/amr', 'video/3gpp', 'image/heic']),
      ratio: r.pick([0, 1, 1.25, 1.5, 2, 3, 4, 10, -1, 1.2801]),
    };
  });

  many(40, () => ({
    code: r.pick([-1, -2, -3, -4, -5, -6, -32600, -32601, -32602, -32603, 0, 7]),
    message: r.pick(['', 'User +15550100 is not registered.', 'NOT REGISTERED', 'no such group']),
  }));
  const KINDS = [
    'unreachable',
    'timeout',
    'http',
    'not-installed',
    'config',
    'invalid-response',
    'protocol',
    'no-account',
    'account-unavailable',
    'account-required',
    'account-refused',
    'wrong-account',
    'user',
    'unregistered',
    'io',
    'untrusted-identity',
    'rate-limited',
    'captcha-rejected',
    'invalid-params',
    'method-not-found',
    'internal',
    'send-failed',
    'aborted',
    'too-large',
    'vault-corrupt',
    'vault-blob-corrupt',
    'no-ram-dir',
  ];
  for (const kind of KINDS)
    for (const [status, requestSent, outcome] of [
      [null, false, null],
      [503, true, null],
      [404, false, 'not-sent'],
    ] as const)
      out.push({ kind, status, requestSent, outcome });

  const ids = [ALICE, BOB, ALICE_NUMBER, BOB_NUMBER, SELF, '+15550009999'];
  const person = () => r.pick([...ids, null, '']);
  many(160, () => {
    const stored = r.chance(0.25)
      ? r.pick([
          JSON.stringify({ [ALICE]: 5, [BOB_NUMBER]: 'x' }),
          JSON.stringify({
            peers: { [ALICE_NUMBER]: 3, [ALICE]: 2 },
            aliases: { [ALICE]: ALICE_NUMBER, [ALICE_NUMBER]: ALICE_NUMBER, [BOB]: 5 },
            moved: [BOB_NUMBER, 4],
          }),
          'not json',
          '[1]',
          '{"peers":[],"x":1}',
        ])
      : null;
    return {
      stored,
      peers: r.list(2, 14, () =>
        r.pick<() => unknown[]>([
          () => ['pair', person(), person()],
          () => ['pair', r.pick([ALICE, BOB, SELF]), r.pick([ALICE_NUMBER, BOB_NUMBER])],
          () => ['pair', r.pick([ALICE, BOB]), r.pick([ALICE_NUMBER, BOB_NUMBER])],
          () => ['touch', r.pick(ids), r.int(0, 9)],
          () => ['touch', r.pick(ids), r.int(0, 9)],
          () => ['resolve', r.pick(ids)],
          () => ['address', r.pick(ids)],
          () => ['has', r.pick(ids)],
          () => ['reload'],
        ])(),
      ),
    };
  });

  many(60, () => ({
    identity: [
      r.pick([SELF, SELF_NUMBER]),
      ...r.list(0, 2, () => r.pick([SELF, SELF_NUMBER, '', SELF.toUpperCase(), 'name'])),
    ],
    pairs: r.list(0, 3, () => [person(), person()]),
  }));

  many(60, () => ({
    turns: r.list(1, 10, () =>
      r.chance(0.55)
        ? ['arrived', r.pick(['group:a', 'group:b']), r.pick([ALICE, BOB])]
        : ['take', r.pick(['group:a', 'group:b'])],
    ),
  }));

  const LINES = [
    'data: {"a":1}',
    'data:x',
    'data: two  spaces',
    'data',
    'event: receive',
    'event:',
    'id: 7',
    'id:',
    'id: a\0b',
    'retry: 250',
    'retry: 2s',
    'retry: ٣',
    ':',
    ': keep-alive',
    'unknown: 1',
    ' data: x',
    '',
    '',
    '',
    '',
    '\ufeffdata: bom',
    'data: é👍',
  ];
  many(200, () => {
    let stream = r
      .list(1, 14, () => `${r.pick(LINES)}${r.pick(['\n', '\n', '\r\n', '\r'])}`)
      .join('');
    if (r.chance(0.15)) stream = `\ufeff${stream}`;
    if (r.chance(0.2)) stream = stream.slice(0, r.int(0, stream.length));
    // Chunks fall between characters: the transport hands over decoded text.
    const chars = Array.from(stream);
    const chunks: string[] = [];
    for (let at = 0; at < chars.length;) {
      const n = r.int(0, 9);
      // No empty chunks: after one, the TypeScript reads the `\n` of a split `\r\n` as a line of
      // its own, which a stream read from a socket never shows it.
      if (n > 0) chunks.push(chars.slice(at, at + n).join(''));
      at += n;
    }
    return { chunks, lastId: r.pick(['', '3']) };
  });

  for (const archive of [
    undefined,
    null,
    '',
    '0',
    '1',
    '01',
    '-1',
    '1.5',
    '15550001111',
    '8640000000000000',
    '8640000000000001',
    '9007199254740993',
    '18446744073709551615',
    '18446744073709551616',
    '123456789012345678901',
    0,
    5,
    -1,
    1.5,
    4_294_967_295,
    4_294_967_296,
    true,
    {},
    ...BYTES,
    'obI=',
    'AAEC/w==',
    'QR==',
    'A===',
    'abc',
  ])
    out.push({ archive });

  const pack = () => {
    const sticker = () => {
      const s: Json = {};
      g.maybe(s, 'id', () => r.int(0, 9), 0.9);
      g.maybe(s, 'emoji', () => '🐱');
      return s;
    };
    const p: Json = { url: 'https://signal.art/#pack_key=secret' };
    g.maybe(p, 'packId', () => 'ab12', 0.9);
    g.maybe(p, 'installed', () => r.chance(0.5));
    g.maybe(p, 'title', () => 'T');
    g.maybe(p, 'author', () => 'A');
    g.maybe(p, 'cover', sticker);
    g.maybe(p, 'stickers', () => r.list(0, 3, sticker));
    return r.chance(0.3) ? g.spoil(p, 0.1) : p;
  };
  many(40, () => ({ packs: r.chance(0.05) ? r.pick(JUNK) : r.list(0, 3, pack) }));
  many(40, () => ({
    identities: r.list(0, 2, () => {
      const x: Json = {};
      g.address(x, 'uuid', 'number', undefined, 0.6);
      g.maybe(x, 'safetyNumber', () => '12345 67890');
      g.maybe(x, 'scannableSafetyNumber', () => 'AAAA');
      g.maybe(x, 'trustLevel', () =>
        r.pick(['UNTRUSTED', 'TRUSTED_UNVERIFIED', 'TRUSTED_VERIFIED', 'NEW']),
      );
      g.maybe(x, 'fingerprint', () => 'ab cd', 0.3);
      return r.chance(0.2) ? g.spoil(x, 0.1) : x;
    }),
  }));
  return out;
}

describe('signal-cli adapter golden files', () => {
  it('envelopes', () => {
    golden(CRATE, 'envelopes', receiveInputs(), events);
  });
  it('directory', () => {
    golden(CRATE, 'directory', directoryInputs(), directory);
  });
  it('params', () => {
    golden(CRATE, 'params', paramsInputs(), params);
  });
  it('history', () => {
    golden(CRATE, 'history', historyInputs(), history);
  });
  it('misc', () => {
    golden(CRATE, 'misc', miscInputs(), misc);
  });
});
