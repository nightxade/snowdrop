// @vitest-environment happy-dom
/**
 * The rows of an open chat while its messages change: the real list of rows and the real rows, on
 * real stores. Pictures, files and polls are recorded elsewhere.
 */
import { act, cleanup, render } from '@testing-library/react';
import { cloneElement, type ReactElement } from 'react';
import { afterEach, test, vi } from 'vitest';
import { DAY, HOUR, MINUTE, messageId, pendingMessageId, type Message } from '@/core/domain';
import type { ConversationId, MessageId } from '@/core/domain';
import { makeConversation, makeMessage } from '@/core/domain/testing';
import { createStores, type Stores } from '@/core/stores';
import { ChatController, ChatControllerProvider } from '@/ui/features/chat/ChatController';
import { DayDivider } from '@/ui/features/chat/list/DayDivider';
import { NewDivider } from '@/ui/features/chat/list/NewDivider';
import { RowState } from '@/ui/features/chat/list/rowState';
import { SystemRow } from '@/ui/features/chat/list/SystemRow';
import { useListItems } from '@/ui/features/chat/list/useListItems';
import { MessageItem } from '@/ui/features/chat/message/MessageItem';
import { RowStateProvider } from '@/ui/features/chat/message/RowStateProvider';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { golden, Random } from './golden';

vi.mock('@/ui/primitives', async (load) => ({
  ...(await load<object>()),
  // Says at once what it would say on hover.
  Tooltip: ({ label, children }: { label: string; children: ReactElement }) =>
    cloneElement(children, { 'data-tip': label } as object),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
afterEach(cleanup);

const CHAT = 'group:g1' as ConversationId;
/** Shortly after midnight, so that a page of messages is of two days. */
const NOW = Date.UTC(2026, 8, 30, 0, 20);
const PEOPLE = ['me', 'ana', 'bo', 'gone'];

type Op =
  | { op: 'open' | 'older'; messages: Message[]; more: boolean }
  | { op: 'live'; message: Message }
  | { op: 'change'; id: MessageId; patch: Partial<Message> }
  | { op: 'sent'; nonce: string; message: Message }
  | { op: 'remove'; id: MessageId }
  | { op: 'marker'; seq: number | null }
  | { op: 'clock' | 'receipts' | 'blocked'; on: boolean }
  | { op: 'name'; id: string; name: string };

function List() {
  const { items } = useListItems(CHAT);
  return items.map((item) => (
    <div key={item.key} data-row={item.key}>
      {item.type === 'day-divider' && <DayDivider at={item.at} />}
      {item.type === 'new-divider' && <NewDivider />}
      {item.type === 'system' && <SystemRow conversationId={CHAT} id={item.id} />}
      {item.type === 'message' && (
        <MessageItem conversationId={CHAT} id={item.id} continuation={item.continuation} />
      )}
    </div>
  ));
}

const tip = (el: Element | null | undefined) => el?.getAttribute('data-tip') ?? null;
const text = (el: Element | null | undefined) => el?.textContent ?? null;

function message(row: Element) {
  const one = (name: string) => row.querySelector(`[class*="_${name}_"]`);
  const by = row.querySelector<HTMLElement>('[data-snowdrop="message-author"]');
  const time = row.querySelector('[data-snowdrop="message-time"]');
  const quote = row.querySelector('[data-snowdrop="message-quote"]');
  const flags = ['continuation', 'mention', 'pending', 'failed'];
  return {
    label: text(row.querySelector(`[id="${row.getAttribute('aria-labelledby')}"]`)),
    flags: flags.filter((name) => row.hasAttribute(`data-${name}`)).join(' '),
    author: by && [by.textContent, by.style.getPropertyValue('--name-color')],
    time: [text(time), tip(time)],
    marks: [...row.querySelectorAll('[role="img"][aria-label]')].map((mark) => [
      mark.getAttribute('aria-label'),
      tip(mark),
    ]),
    body: text(one('body')),
    deleted: text(one('deleted')),
    edited: tip(one('edited')),
    notes: text(one('notes')),
    warnings: [...(one('notes')?.querySelectorAll('[data-tip]') ?? [])].map(tip),
    quote: quote && [
      quote.querySelector('button')?.getAttribute('aria-label'),
      text(quote.querySelector('[class*="_text_"]')),
      quote.querySelector('[class*="_text_"]')?.hasAttribute('data-italic'),
      quote.querySelector<HTMLElement>('[class*="_name_"]')?.style.getPropertyValue('--name-color'),
    ],
    reactions: [...row.querySelectorAll('[data-reaction]')].map((pill) => [
      pill.getAttribute('aria-label'),
      pill.hasAttribute('data-mine'),
    ]),
  };
}

function rows() {
  return [...document.querySelectorAll('[data-row]')].map((row) => {
    const key = row.getAttribute('data-row');
    const [first] = row.children;
    if (first?.getAttribute('data-snowdrop') !== 'system-message')
      return [key, first?.getAttribute('role') === 'article' ? message(first) : text(first)];
    const icon = first.querySelector('svg')?.getAttribute('class')?.split(' ')[1];
    return [
      key,
      {
        text: first.querySelector('[class*="_systemText_"]')?.firstChild?.textContent,
        icon,
        button: text(first.querySelector('button')),
        time: text(first.querySelector('time')),
      },
    ];
  });
}

function runOf(random: Random) {
  let at = NOW - random.int(1, 3) * HOUR;
  let seq = 100;
  const made: Message[] = [];
  const some = (p: number, patch: () => Partial<Message>) => (random.chance(p) ? patch() : {});
  const quote = (): Partial<Message> => ({
    quote: {
      authorId: random.pick(PEOPLE),
      sentAt: random.chance(0.6) && made.length > 0 ? random.pick(made).sentAt : 5,
      text: random.pick(['', 'What  time\nis it?', 'x'.repeat(90), 'secret ok']),
      ...(random.chance(0.3) ? { ranges: [{ start: 0, length: 6, style: 'spoiler' }] } : {}),
      ...(random.chance(0.3)
        ? {
            attachments: [
              random.pick([
                { contentType: 'image/png' },
                { contentType: 'image/gif' },
                { contentType: 'video/mp4' },
                { contentType: 'audio/aac' },
                { contentType: 'application/pdf', fileName: 'plan.pdf' },
                { contentType: 'application/pdf' },
              ]),
            ],
          }
        : {}),
      ...(random.chance(0.15) ? { sticker: random.chance(0.5) ? { emoji: '🐢' } : {} } : {}),
    },
  });
  const change = (own: boolean): Partial<Message> => ({
    ...some(0.15, () => ({ editedAt: at + MINUTE, edits: 1 })),
    ...some(0.12, () => ({ deleted: true, body: '', ranges: [] })),
    ...some(0.05, () => ({ deleted: true, deletedBy: random.pick(PEOPLE), body: '' })),
    ...some(0.1, () => ({ pinned: true })),
    ...some(0.35, () => ({
      reactions: random.list(0, 9, () => ({
        emoji: random.pick(['👍', '🎉', '❤️']),
        authorId: random.pick([...PEOPLE, 'cy', 'dee']),
        at: random.int(1, 5),
      })),
    })),
    ...some(0.1, () => ({
      expiresAt: NOW + random.pick([1, MINUTE, 90 * MINUTE, 5 * MINUTE + 1, 2.5 * DAY]),
    })),
    ...some(0.1, () => ({
      expiresAfterReadMs: random.pick([30_000, HOUR, 5 * MINUTE, DAY, 28 * DAY]),
    })),
    ...(own
      ? { status: random.pick(['sent', 'delivered', 'read', 'failed', 'failed'] as const) }
      : {}),
    ...(own ? some(0.1, () => ({ failedRecipients: random.list(1, 2, () => 'ana') })) : {}),
  });
  const make = (step: number): Message => {
    at += step;
    const authorId = random.pick(['me', 'ana', 'ana', 'bo', 'gone']);
    const own = authorId === 'me';
    const system = random.chance(0.12);
    const nonce = own && random.chance(0.5) ? `n${seq}` : undefined;
    const body = random.pick(['Hello', 'See you at 8', '', '\ufffc are you in?', 'No.']);
    const m = makeMessage({
      conversationId: CHAT,
      authorId,
      sentAt: at,
      seq: seq++,
      body,
      ranges: body.startsWith('\ufffc')
        ? [{ start: 0, length: 1, mentionId: random.pick(PEOPLE) }]
        : [],
      ...(nonce !== undefined ? { nonce } : {}),
      ...(system ? {} : some(0.2, quote)),
      ...(system ? {} : change(own)),
      ...(system
        ? {
            kind: 'system',
            systemText: random.pick([
              'Ana set disappearing messages to 1 day',
              'Bo joined the group',
              'Bo was removed',
              'Ana changed the group picture',
              'Missed call',
              'Your safety number with Ana has changed',
            ]),
            ...(random.chance(0.3)
              ? { systemAction: { kind: 'safety-number', contactId: 'ana' } }
              : random.chance(0.3) && made.length > 0
                ? { systemAction: { kind: 'go-to-message', messageId: random.pick(made).id } }
                : {}),
          }
        : {}),
      ...some(0.3, () => ({ sendUnconfirmed: true })),
      ...some(0.6, () => ({ blockedByIdentity: ['ana'] })),
    });
    made.push(m);
    return m;
  };
  const gap = () => random.pick([-MINUTE, 0, MINUTE, 3 * MINUTE, 7 * MINUTE, 8 * MINUTE, HOUR]);
  const all = random.list(8, 16, () => make(gap()));
  const cut = random.int(0, 6);
  const makers: (() => Op)[] = [
    () => ({ op: 'live', message: make(MINUTE) }),
    () => ({ op: 'live', message: make(MINUTE) }),
    () => {
      const m = random.pick(all);
      return {
        op: 'change',
        id: m.id,
        patch: m.kind === 'system' ? {} : change(m.authorId === 'me'),
      };
    },
    () => ({ op: 'change', id: random.pick(all).id, patch: { deleted: true } }),
    () => ({ op: 'remove', id: random.pick(all).id }),
    () => ({ op: 'marker', seq: random.chance(0.8) ? random.int(98, seq) : null }),
    () => ({ op: 'clock', on: random.chance(0.5) }),
    () => ({ op: 'receipts', on: random.chance(0.6) }),
    () => ({ op: 'blocked', on: random.chance(0.5) }),
    () => ({ op: 'name', id: random.pick(['ana', 'bo']), name: random.pick(['Ana', 'Bo Li']) }),
  ];
  const steps: Op[] = [
    { op: 'open', messages: all.slice(cut), more: cut > 0 || random.chance(0.3) },
    ...random.list(1, 4, () => random.pick(makers)()),
    ...(cut > 0
      ? [{ op: 'older', messages: all.slice(0, cut), more: random.chance(0.5) } as const]
      : []),
    ...random.list(2, 5, () => random.pick(makers)()),
  ];
  // A message on its way, and then its sent version, with an id of its own.
  const nonce = 'sending';
  const sent = make(MINUTE);
  const mine = { ...sent, authorId: 'me', kind: 'normal' as const, nonce };
  delete mine.systemText;
  delete mine.systemAction;
  const waiting: Message = { ...mine, id: pendingMessageId(nonce), status: 'pending' };
  delete waiting.seq;
  steps.push(
    { op: 'live', message: waiting },
    {
      op: 'sent',
      nonce,
      message: { ...mine, id: messageId('me', mine.sentAt), status: 'sent' },
    },
  );
  return steps;
}

function apply(stores: Stores, step: Op): void {
  const messages = stores.messages.getState();
  const settings = stores.settings.getState();
  switch (step.op) {
    case 'open':
      messages.replaceWindow(CHAT, step.messages, {
        hasMoreBefore: step.more,
        hasMoreAfter: false,
      });
      break;
    case 'older':
      messages.prependPage(CHAT, step.messages, step.more);
      break;
    case 'live':
      messages.appendLive(step.message);
      break;
    case 'change':
      messages.update(CHAT, step.id, (m) => ({ ...m, ...step.patch }));
      break;
    case 'sent':
      messages.reconcile(CHAT, step.nonce, step.message);
      break;
    case 'remove':
      messages.remove(CHAT, step.id);
      break;
    case 'marker':
      stores.ui.getState().setUnreadMarker(CHAT, step.seq ?? undefined);
      break;
    case 'clock':
      settings.update('appearance', { clock24h: step.on });
      break;
    case 'receipts':
      settings.update('behaviour', { showReadReceipts: step.on });
      break;
    case 'blocked':
      stores.conversations.getState().upsertMany([group(step.on)]);
      break;
    case 'name':
      stores.contacts.getState().upsertMany([person(step.id, step.name)]);
  }
}

const group = (blocked: boolean) =>
  makeConversation({ id: CHAT, title: 'Trip', memberIds: ['me', 'ana', 'bo'], blocked });
const person = (id: string, name: string) => ({
  id,
  name,
  color: `var(--snowdrop-avatar-${id.length + 1})`,
});

test('timeline', () => {
  vi.useFakeTimers({ now: NOW, toFake: ['Date', 'setInterval', 'clearInterval'] });
  const random = new Random(97);
  const runs = Array.from({ length: 35 }, () => runOf(random));
  golden('view', 'timeline', runs, (steps) => {
    const stores = createStores();
    stores.session.getState().setSelf(person('me', 'Juniper'));
    stores.contacts
      .getState()
      .upsertMany([person('me', 'Juniper'), person('ana', 'Ana'), person('bo', 'Bo')]);
    stores.conversations.getState().upsertMany([group(false)]);
    const nothing: never[] = [];
    const list = () => nothing;
    const none = { getSnapshot: list, list, subscribe: () => () => undefined };
    const app = {
      stores,
      registries: { messageAccessories: none, messageDecorations: none },
      repository: { get: () => new Promise(() => undefined) },
      identity: { available: true },
      send: { capabilities: { pin: true, adminDelete: true, polls: true } },
      backend: {
        kind: 'mock',
        capabilities: { features: new Set(['safetyNumbers']), subscribe: () => () => undefined },
      },
    } as unknown as AppServices;
    const view = render(
      <SnowdropContextProvider value={app}>
        <ChatControllerProvider value={new ChatController()}>
          <RowStateProvider value={new RowState()}>
            <List />
          </RowStateProvider>
        </ChatControllerProvider>
      </SnowdropContextProvider>,
    );
    const seen = steps.map((step) => {
      act(() => {
        apply(stores, step);
      });
      return rows();
    });
    view.unmount();
    return seen;
  });
  vi.useRealTimers();
}, 60_000);
