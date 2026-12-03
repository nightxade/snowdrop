import { describe, expect, it } from 'vitest';
import { directConversationId } from '@/core/domain';
import { makeConversation, makeMessage } from '@/core/domain/testing';
import { MemoryMessageRepository } from '@/core/persistence';
import { createStores } from '@/core/stores';
import { exportHistory, toExportedMessage } from './historyExport';

describe('history export (M8)', () => {
  it('leaves out disappearing messages and lists attachments without their contents', async () => {
    const stores = createStores();
    const conv = makeConversation();
    stores.conversations.getState().upsertMany([conv]);
    const repo = new MemoryMessageRepository();
    await repo.upsertMany(
      [
        makeMessage({
          conversationId: conv.id,
          sentAt: 1,
          body: 'kept',
          attachments: [
            {
              id: 'a',
              contentType: 'image/png',
              fileName: 'p.png',
              size: 9,
              url: 'data:image/png;base64,AAAA',
              width: 4,
            },
          ],
        }),
        makeMessage({ conversationId: conv.id, sentAt: 2, body: 'gone soon', expiresAt: 99 }),
        makeMessage({
          conversationId: conv.id,
          sentAt: 3,
          body: 'gone once read',
          expiresAfterReadMs: 3_600_000,
        }),
      ],
      { backfill: true, merge: (a) => a },
    );
    const data = await exportHistory(repo, stores, new Date(0));
    const messages = data.conversations[0]?.messages ?? [];
    expect(messages.map((m) => m.body)).toEqual(['kept']);
    expect(messages[0]?.attachments).toEqual([
      { contentType: 'image/png', fileName: 'p.png', size: 9 },
    ]);
    expect(JSON.stringify(data)).not.toContain('base64');
  });

  it('toExportedMessage drops expiring messages', () => {
    expect(toExportedMessage(makeMessage({ expiresAt: 1 }))).toBeNull();
  });

  it('exports a message with every field set without bytes, URLs or internal fields', () => {
    const att = {
      id: 'att-1',
      contentType: 'image/png',
      fileName: 'p.png',
      size: 9,
      url: 'data:image/png;base64,QUJD',
      digest: 'DIGESTVALUE',
      clientUuid: 'UUIDVALUE',
    };
    const message = makeMessage({
      conversationId: directConversationId('c1'),
      sentAt: 5,
      body: 'hello',
      attachments: [att],
      previews: [{ url: 'https://x.example/page', title: 'T', description: 'D', image: att }],
      customEmoji: [{ name: 'cat', attachment: att }],
      unshownAttachmentIds: ['UNSHOWN'],
      sentEmoji: [{ name: 'cat', image: 'EMOJIKEY' }],
      sticker: {
        packId: 'aa',
        stickerId: 1,
        emoji: 'x',
        url: 'blob:STICKERURL',
        backupAttachment: att,
      },
      quote: {
        authorId: 'q',
        sentAt: 1,
        text: 'quoted',
        attachments: [{ contentType: 'image/png', fileName: 'q.png' }],
        sticker: { emoji: 'e' },
      },
      edits: 1,
      editedAt: 6,
      historyCursor: 'CURSORVALUE',
      systemAction: { kind: 'safety-number', contactId: 'SAFETYID' },
      previewless: true,
      viewOnce: true,
      failedRecipients: ['FAILEDID'],
      failureReason: 'FAILREASON',
      sendUnconfirmed: true,
      blockedByIdentity: ['BLOCKEDID'],
      receipts: { r: { status: 'read', at: 7 } },
      nonce: 'NONCEVALUE',
      seq: 42,
    });
    const json = JSON.stringify(toExportedMessage(message));
    for (const forbidden of [
      'base64',
      'blob:',
      'http',
      'STICKERURL',
      'DIGESTVALUE',
      'UUIDVALUE',
      'att-1',
      'UNSHOWN',
      'EMOJIKEY',
      'CURSORVALUE',
      'historyCursor',
      'SAFETYID',
      'FAILEDID',
      'FAILREASON',
      'BLOCKEDID',
      'NONCEVALUE',
      'seq',
    ]) {
      expect(json).not.toContain(forbidden);
    }
    expect(json).toContain('hello');
    expect(json).toContain('quoted');
  });
});
