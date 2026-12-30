/**
 * Fills the storage of the web app with made-up things, by its own code, in the WebKit that
 * `make.py` opens. What it answers is what the native app has to find there.
 */
import type { SendInput } from '@/core/backend/types';
import type { ContactId, ConversationId, Message } from '@/core/domain';
import { hydrateKeyValue, IdbMessageRepository } from '@/core/persistence';
import { webCryptoCipher } from '@/core/persistence/crypto/webCryptoCipher';
import { CHATS, message } from '../fixtures';
import { Random } from '../random';

declare const webkit: {
  messageHandlers: { written: { postMessage(text: string): void } };
};

/** Records of the app: its settings, and what it keeps for an account. */
const ACCOUNT = '+15550100';
const RECORDS = {
  'snowdrop.settings': JSON.stringify({
    v: 5,
    data: {
      connection: {
        backend: 'signal-cli',
        account: ACCOUNT,
        desktop: { mode: 'spawn', account: ACCOUNT, binaryPath: '' },
      },
    },
  }),
  [`snowdrop.local:signal-cli:${ACCOUNT}`]: JSON.stringify({
    v: 1,
    data: { drafts: { 'dm:ana': 'half a thought… 你好' } },
  }),
  [`snowdrop.signal-cli.cursor.sse.${ACCOUNT}`]: '42',
  [`snowdrop.historyImport:signal-cli:${ACCOUNT}`]: '{"v":1,"data":{"status":"done"}}',
};

/** Who writes to the account of `scripts/fake-signal-cli`. */
const FRIEND = '22222222-2222-4222-8222-222222222222' as ContactId;
const THEIR_CHAT = `dm:${FRIEND}` as ConversationId;

const ME = ACCOUNT as ContactId;

/** What every message in their chat has. */
const theirs = (sentAt: number) => ({
  conversationId: THEIR_CHAT,
  sentAt,
  receivedAt: sentAt,
  ranges: [],
  attachments: [],
  reactions: [],
  kind: 'normal' as const,
});

/** The key of the page, from the one that `keys.json` beside this storage has. */
async function pageKey(): Promise<Uint8Array> {
  const own = Uint8Array.from({ length: 32 }, (_, at) => at + 1);
  const from = await crypto.subtle.importKey('raw', own, 'HKDF', false, ['deriveBits']);
  const info = new TextEncoder().encode('snowdrop/webcache/v1');
  const how = { name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(32), info };
  return new Uint8Array(await crypto.subtle.deriveBits(how, from, 256));
}

/** What waits to be sent: each kind of message, and one that lost its file. */
function waiting(chat: ConversationId): SendInput[] {
  const file = (name: string, kind: string, bytes: number[]) => ({
    fileName: name,
    contentType: kind,
    data: new Blob([Uint8Array.from(bytes)], { type: kind }),
  });
  const plain = { conversationId: chat, body: '', ranges: [] };
  return [
    {
      ...plain,
      body: 'look :wave: https://example.com',
      ranges: [{ start: 0, length: 4, style: 'bold' }],
      quote: { authorId: 'ana' as ContactId, sentAt: 5, text: 'what?' },
      customEmoji: [{ name: 'wave', dataUrl: 'data:image/png;base64,AQID' }],
      preview: { url: 'https://example.com', title: 'An example' },
      attachments: [
        file('one.txt', 'text/plain', [1, 2, 3]),
        file('two.txt', 'text/plain', [4, 5]),
      ],
    },
    { ...plain, attachments: [{ ...file('a.ogg', 'audio/ogg', [6]), voiceNote: true }] },
    { ...plain, sticker: { packId: 'abcd', stickerId: 3, emoji: '🙂' } },
    { ...plain, poll: { question: 'When?', options: ['Now', 'Later'], allowMultiple: true } },
    { ...plain, body: 'with a file', attachments: [file('gone.txt', 'text/plain', [7])] },
  ];
}
/** As the app does it: a message stays where it is. */
const replace = (before: Message, next: Message) => ({ ...next, seq: before.seq }) as Message;

/** Takes the file of the last one away, as a full disk might have. */
async function losesItsFile() {
  const opened = indexedDB.open('snowdrop-signal-cli');
  await new Promise((done) => (opened.onsuccess = done));
  const all = opened.result.transaction('outboxAttachments', 'readwrite');
  all.objectStore('outboxAttachments').delete('n6:0');
  await new Promise((done) => (all.oncomplete = done));
  opened.result.close();
}

async function fill() {
  const cipher = await webCryptoCipher(await pageKey());
  const records = await hydrateKeyValue(cipher);
  for (const [key, value] of Object.entries(RECORDS)) records.setItem(key, value);
  await records.flush();

  const history = await IdbMessageRepository.open('snowdrop-signal-cli', cipher);
  const random = new Random(20261228);
  const chats = CHATS.filter((id) => /^(dm|group):./.test(id)) as ConversationId[];
  for (let i = 0; i < 80; i++) {
    const { seq: _, ...made } = message(random);
    const sentAt = made.sentAt + i * 1000;
    const id = `${made.authorId}:${sentAt}` as Message['id'];
    await history.upsert({ ...made, id, sentAt, conversationId: random.pick(chats) }, replace);
  }
  for (const [at, body] of ['See you at the lake?', 'I bring the boat'].entries()) {
    const sentAt = Date.UTC(2026, 11, 1, 12, at);
    const authorId = at === 0 ? FRIEND : ME;
    const id = `${authorId}:${sentAt}` as Message['id'];
    await history.upsert({ ...theirs(sentAt), id, authorId, body, status: 'read' }, replace);
  }
  // Older than all of these, as the phone's history comes.
  const { seq: _, ...older } = message(random);
  await history.upsertMany(
    [{ ...older, id: 'ana:5' as Message['id'], conversationId: chats[0] } as Message],
    'older',
    replace,
  );
  await history.setReadCursor(chats[0] as ConversationId, 7);
  await history.setReadCursor(chats[1] as ConversationId, -1);

  // A photo of the user's own, with its original and with a custom emoji.
  const photo = {
    ...older,
    id: 'me:9' as Message['id'],
    conversationId: chats[0],
    deleted: false,
    attachments: [{ id: 'sent-1', contentType: 'image/png', original: true }],
    sentEmoji: [{ name: 'wave', image: 'emoji-key' }],
  } as Message;
  const input = { conversationId: chats[0], clientNonce: 'n1', body: 'hi' };
  const bytes = Uint8Array.from({ length: 5000 }, (_, at) => at % 251);
  await history.stageOutgoing({ ...photo, id: 'pending:n1' as Message['id'] }, {
    nonce: 'n1',
    createdAt: 1,
    input,
  } as never);
  await history.commitOutgoing('n1', photo, replace, [
    { id: 'sent-1', data: new Blob([bytes], { type: 'image/png' }) },
  ] as never);
  await history.putEmojiImage('emoji-key', 'data:image/png;base64,AQID');
  for (const [at, input] of waiting(THEIR_CHAT).entries()) {
    const nonce = `n${at + 2}`;
    const seq = await history.allocateSeq();
    const id = `pending:${nonce}` as Message['id'];
    const sentAt = Date.UTC(2026, 11, 1, 13, at);
    const pending = { ...theirs(sentAt), id, nonce, authorId: ME, body: input.body, seq };
    await history.stageOutgoing(
      {
        ...pending,
        ranges: input.ranges,
        status: 'pending',
        ...(input.quote && { quote: input.quote }),
        ...(input.sticker && { sticker: input.sticker }),
      },
      { nonce, createdAt: sentAt, input },
    );
  }
  await history.flush();

  const messages: Message[] = [];
  for (const chat of [...chats, THEIR_CHAT])
    messages.push(...(await history.listAfter(chat, -Infinity)));
  const found = {
    records: RECORDS,
    messages,
    cursors: Object.fromEntries(await history.getReadCursors()),
    original: { id: 'sent-1', length: bytes.length },
    emoji: { key: 'emoji-key', image: 'data:image/png;base64,AQID' },
    waiting: await Promise.all(
      (await history.listOutbox()).map(async ({ nonce, createdAt, input }) => ({
        nonce,
        createdAt,
        input: {
          ...input,
          attachments: await Promise.all(
            (input.attachments ?? []).map(async (file) => ({
              ...file,
              data: Array.from(new Uint8Array(await file.data.arrayBuffer())),
            })),
          ),
        },
      })),
    ),
  };
  history.close();
  await losesItsFile();
  return found;
}

fill().then(
  (found) => {
    webkit.messageHandlers.written.postMessage(JSON.stringify(found));
  },
  (error: unknown) => {
    webkit.messageHandlers.written.postMessage(`failed: ${String(error)}`);
  },
);
