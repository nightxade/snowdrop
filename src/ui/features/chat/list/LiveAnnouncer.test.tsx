import { act, cleanup, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Message } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { Emitter } from '@/core/lib';
import { createStores } from '@/core/stores';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { LiveAnnouncer } from './LiveAnnouncer';

const conv = conversationIdFor('g');

/** What the announcer says now: whichever of its live regions holds text. */
const said = () => document.querySelector('[data-announcer=""]')?.textContent;
const regions = () => [...document.querySelectorAll<HTMLElement>('[role="status"]')];

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function setup() {
  const stores = createStores();
  stores.session.getState().setSelf({ id: 'me', name: 'Me', color: 'x', isSelf: true });
  stores.contacts.getState().upsert({ id: 'ana', name: 'Ana Lima', color: 'x' });
  const sync = new Emitter<{ message: Message }>();
  render(
    <SnowdropContextProvider value={{ stores, sync } as unknown as AppServices}>
      <LiveAnnouncer conversationId={conv} />
    </SnowdropContextProvider>,
  );
  return (partial: Partial<Message>) => {
    act(() => {
      sync.emit('message', makeMessage({ conversationId: conv, authorId: 'ana', ...partial }));
      vi.advanceTimersByTime(2000);
    });
  };
}

describe('<LiveAnnouncer />', () => {
  it("announces a message's text", () => {
    const receive = setup();
    receive({ body: 'dinner at 8' });
    expect(said()).toBe('Ana Lima: dinner at 8');
  });

  it('never reads a spoiler aloud', () => {
    const receive = setup();
    receive({ body: 'the end: he dies', ranges: [{ start: 9, length: 7, style: 'spoiler' }] });
    expect(said()).toBe('Ana Lima: the end: ▒▒▒▒');
  });

  it('names what an attachment-only message sent', () => {
    const receive = setup();
    receive({ body: '', attachments: [{ id: '1', contentType: 'image/png' }] });
    expect(said()).toBe('Ana Lima: Photo');
  });

  it('announces a new poll by its question', () => {
    const receive = setup();
    receive({
      body: '',
      poll: { question: 'Where to eat?', options: ['a', 'b'], allowMultiple: false, votes: [] },
    });
    expect(said()).toBe('Ana Lima: Poll: Where to eat?');
  });

  it('says only that something was sent when there is nothing to read', () => {
    const receive = setup();
    receive({ body: '' });
    expect(said()).toBe('Ana Lima: sent a message');
  });

  it('says an identical message again: each announcement lands in an empty region', () => {
    const receive = setup();
    receive({ body: 'ok' });
    const [a, b] = regions();
    expect([a?.textContent, b?.textContent].sort()).toEqual(['', 'Ana Lima: ok']);
    const first = regions().find((r) => r.textContent !== '');
    receive({ body: 'ok' });
    const second = regions().find((r) => r.textContent !== '');
    // The same words, but in the other region (which was empty, so it changed), and the first is cleared.
    expect(second?.textContent).toBe('Ana Lima: ok');
    expect(second).not.toBe(first);
    expect(first?.textContent).toBe('');
    receive({ body: 'ok' });
    expect(regions().find((r) => r.textContent !== '')).toBe(first);
  });
});
