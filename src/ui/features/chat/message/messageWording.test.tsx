import { act, cleanup, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Snowdrop } from '@/app/createSnowdrop';
import type { BodyRange, Message } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { Emitter } from '@/core/lib';
import { createStores } from '@/core/stores';
import { notificationText } from '@/core/services/NotificationService';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { previewText } from '@/ui/features/conversation';
import { LiveAnnouncer } from '../list/LiveAnnouncer';
import { QuoteHeader } from './QuoteHeader';

/**
 * One text, one wording: the sidebar preview, a notification, the screen-reader announcement and a
 * reply's quote say the same thing for the same message. Each surface has its own code around the
 * text (author prefix, "New message" fallback, a quote's avatar), so the text is compared here
 * against one table.
 */
const MENTION = '￼';
const CASES: { name: string; body: string; ranges: BodyRange[]; expected: string }[] = [
  { name: 'plain text', body: 'dinner at 8', ranges: [], expected: 'dinner at 8' },
  {
    name: 'runs of whitespace and line breaks',
    body: '  dinner \n\n  at   8 ',
    ranges: [],
    expected: 'dinner at 8',
  },
  {
    name: 'a spoiler',
    body: 'the end: he dies',
    ranges: [{ start: 9, length: 7, style: 'spoiler' }],
    expected: 'the end: ▒▒▒▒',
  },
  {
    name: 'a mention',
    body: `hi ${MENTION}!`,
    ranges: [{ start: 3, length: 1, mentionId: 'ana' }],
    expected: 'hi @Ana Lima!',
  },
  {
    name: 'bold text',
    body: 'very good',
    ranges: [{ start: 0, length: 4, style: 'bold' }],
    expected: 'very good',
  },
];

const conv = conversationIdFor('g');
const NAMES: Record<string, string> = { ana: 'Ana Lima', me: 'Me' };
const nameFor = (id: string) => NAMES[id] ?? '?';

afterEach(cleanup);

describe('message wording across surfaces', () => {
  it('the sidebar preview (a direct chat shows the bare text)', () => {
    for (const c of CASES) {
      const message = makeMessage({
        conversationId: conv,
        authorId: 'ana',
        body: c.body,
        ranges: c.ranges,
      });
      expect(previewText(message, { selfId: 'me', isGroup: false, nameFor }), c.name).toBe(
        c.expected,
      );
    }
  });

  it('a notification', () => {
    for (const c of CASES) {
      const message = makeMessage({ conversationId: conv, authorId: 'ana', ...c });
      expect(notificationText(message, nameFor), c.name).toBe(c.expected);
    }
  });

  describe('the screen-reader announcement', () => {
    beforeEach(() => {
      vi.useFakeTimers();
    });
    afterEach(() => {
      vi.useRealTimers();
    });

    it('says the text after the author', () => {
      const stores = createStores();
      stores.session.getState().setSelf({ id: 'me', name: 'Me', color: 'x', isSelf: true });
      stores.contacts.getState().upsert({ id: 'ana', name: 'Ana Lima', color: 'x' });
      const sync = new Emitter<{ message: Message }>();
      render(
        <SnowdropContextProvider value={{ stores, sync } as unknown as AppServices}>
          <LiveAnnouncer conversationId={conv} />
        </SnowdropContextProvider>,
      );
      for (const c of CASES) {
        act(() => {
          sync.emit(
            'message',
            makeMessage({
              conversationId: conv,
              authorId: 'ana',
              sentAt: CASES.indexOf(c) + 1,
              body: c.body,
              ranges: c.ranges,
            }),
          );
          vi.advanceTimersByTime(2000);
        });
        expect(document.querySelector('[data-announcer=""]')?.textContent, c.name).toBe(
          `Ana Lima: ${c.expected}`,
        );
      }
    });
  });

  describe('a reply quote', () => {
    let app: Snowdrop | undefined;
    afterEach(async () => {
      await app?.dispose();
      app = undefined;
    });

    it('quotes the text the same way', async () => {
      app = await bootSnowdrop();
      for (const c of CASES) {
        cleanup();
        renderWithSnowdrop(
          app,
          <QuoteHeader
            quote={{ authorId: 'ana', sentAt: 1, text: c.body, ranges: c.ranges }}
            nameFor={nameFor}
            onJump={() => undefined}
          />,
        );
        const spans = [...document.querySelectorAll('[data-snowdrop="message-quote"] span')];
        expect(
          spans.map((span) => span.textContent),
          c.name,
        ).toContain(c.expected);
        expect(screen.getByRole('button').getAttribute('aria-label'), c.name).toContain(c.expected);
      }
    });
  });
});
