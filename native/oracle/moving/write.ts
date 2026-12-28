/**
 * Fills the storage of the web app with made-up things, by its own code, in the WebKit that
 * `make.py` opens. What it answers is what the native app has to find there.
 */
import type { ConversationId, Message } from '@/core/domain';
import { hydrateKeyValue, IdbMessageRepository } from '@/core/persistence';
import { webCryptoCipher } from '@/core/persistence/crypto/webCryptoCipher';
import { CHATS, message } from '../fixtures';
import { Random } from '../random';

declare const webkit: {
  messageHandlers: { written: { postMessage(text: string): void } };
};

/** The records the app has, and one with an account in its name. */
const RECORDS = {
  'snowdrop.settings': '{"version":1,"data":{"themeId":"dusk","name":"Zoë 你好"}}',
  'snowdrop.local': '{"drafts":{"dm:ana":"half a thought…"}}',
  'snowdrop.signal-cli.cursor.+15550100': '42',
};
/** As the app does it: a message stays where it is. */
const replace = (before: Message, next: Message) => ({ ...next, seq: before.seq }) as Message;

async function fill() {
  const cipher = await webCryptoCipher(Uint8Array.from({ length: 32 }, (_, at) => at + 1));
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
  // One that waits to be sent.
  const seq = await history.allocateSeq();
  await history.stageOutgoing(
    { ...photo, id: 'pending:n2' as Message['id'], attachments: [], seq },
    {
      nonce: 'n2',
      createdAt: 2,
      input: { ...input, clientNonce: 'n2' },
    } as never,
  );
  await history.flush();

  const messages: Message[] = [];
  for (const chat of chats) messages.push(...(await history.listAfter(chat, -Infinity)));
  const found = {
    records: RECORDS,
    messages,
    cursors: Object.fromEntries(await history.getReadCursors()),
    original: { id: 'sent-1', length: bytes.length },
    emoji: { key: 'emoji-key', image: 'data:image/png;base64,AQID' },
    waiting: (await history.listOutbox()).map((entry) => entry.nonce),
  };
  history.close();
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
