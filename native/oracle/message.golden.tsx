// @vitest-environment happy-dom
/**
 * What is offered for one message, and what the dialogs about it say: the real menu and the real
 * dialogs on real stores.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { isValidElement, type ReactNode } from 'react';
import { afterEach, test, vi } from 'vitest';
import type { Feature } from '@/core/backend';
import {
  DAY,
  HOUR,
  MINUTE,
  type Contact,
  type Conversation,
  type ConversationId,
  type Message,
  type PollContent,
} from '@/core/domain';
import { makeConversation, makeMessage } from '@/core/domain/testing';
import { createStores } from '@/core/stores';
import { ChatController, ChatControllerProvider } from '@/ui/features/chat/ChatController';
import { formatBytes } from '@/ui/features/chat/lib/attachments';
import { RowState, type RowDialog } from '@/ui/features/chat/list/rowState';
import {
  permissionsFor,
  type ActionContext,
  type MessagePermissions,
} from '@/ui/features/chat/message/actions';
import { HoverBar } from '@/ui/features/chat/message/HoverBar';
import { buildMessageMenu } from '@/ui/features/chat/message/messageMenu';
import { PollCard } from '@/ui/features/chat/message/PollCard';
import { RowStateProvider } from '@/ui/features/chat/message/RowStateProvider';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { TooltipProvider } from '@/ui/primitives';
import { tidyMenu, type MenuEntry } from '@/ui/primitives/menuModel';
import { golden, Random } from './golden';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
afterEach(cleanup);

const NOW = Date.UTC(2026, 8, 30, 12, 20);
const PEOPLE = ['ana', 'bo', 'cass'];

interface Run {
  chat: Conversation;
  contacts: Contact[];
  message: Message;
  used: string[];
  can: { pins: boolean; adminDelete: boolean; polls: boolean; stickers: boolean };
  clock24h: boolean;
  receipts: boolean;
}

const icon = (node: ReactNode): string | null =>
  isValidElement(node) ? ((node.type as { displayName?: string }).displayName ?? '?') : null;

/** [label, icon, flags, entries]; a line between entries is null. */
function written(entry: MenuEntry): unknown {
  if (entry.kind === 'separator') return null;
  if (entry.kind === 'label' || entry.kind === 'check') throw new Error('not in this menu');
  const flags = entry.kind === 'item' && entry.danger ? 'danger' : '';
  const entries = entry.kind === 'submenu' ? entry.items.map(written) : null;
  return [entry.label, icon(entry.icon), flags, entries];
}

const text = (e: Element | null | undefined) => e?.textContent ?? null;

/** What the open dialog says, or null if it does not open. */
function look(): unknown {
  const dialog = document.querySelector<HTMLElement>('[data-modal-dialog]');
  if (!dialog) return null;
  const all = (selector: string) => [...dialog.querySelectorAll(selector)];
  const described = dialog.getAttribute('aria-describedby');
  return {
    title: text(dialog.querySelector('h2')),
    description: described ? text(document.getElementById(described)) : null,
    about: all('blockquote > span').map(text),
    tip: text(dialog.querySelector('blockquote + p')),
    times: all('dl > div').map((fact) => [...fact.children].map(text)),
    groups: all('section').map((section) => [
      text(section.querySelector('h3')),
      [...section.querySelectorAll('li')].map((li) => {
        const lines = li.querySelector('[class*="_who_"]') ?? li;
        return [...lines.children].map(text);
      }),
    ]),
    buttons: all('footer button').map(text),
    focus: text(document.activeElement),
  };
}

function pollOf(random: Random): PollContent {
  const allowMultiple = random.chance(0.4);
  const options = ['Sea', 'Hills', 'A town\nwith a tower'].slice(0, random.int(2, 3));
  return {
    question: 'Where to?',
    options,
    allowMultiple,
    votes: ['me', ...PEOPLE, 'gone']
      .filter(() => random.chance(0.5))
      .map((voterId) => ({
        voterId,
        optionIndexes: options
          .map((_, index) => index)
          .filter(() => random.chance(0.5))
          .slice(0, allowMultiple ? 3 : 1),
        voteCount: 1,
        at: NOW,
      })),
    ...(random.chance(0.3) ? { ended: true } : {}),
  };
}

/** The card of a poll, and which options are sent for each that is pressed. */
function pollCard(poll: PollContent, p: MessagePermissions): unknown {
  const sent: number[][] = [];
  const view = render(
    <PollCard
      poll={poll}
      mode={p.canVotePoll ? 'vote' : p.pending || p.failed ? 'pending' : 'view'}
      selfId="me"
      onVote={(indexes) => {
        sent.push(indexes);
        return Promise.resolve();
      }}
      onViewVotes={() => undefined}
    />,
  );
  const root = view.container;
  const options = [...root.querySelectorAll('li')].map((li) => ({
    text: text(li.querySelector('[class*="_text_"]')),
    says: text(li.querySelector('[class*="_count_"]')),
    share: li.querySelector<HTMLElement>('[class*="_fill_"]')?.style.width,
    chosen: li.hasAttribute('data-chosen'),
  }));
  const boxes = [...root.querySelectorAll('input')];
  const closed = boxes.every((box) => box.getAttribute('aria-disabled') === 'true');
  for (const box of boxes) fireEvent.click(box);
  const said = {
    question: text(root.querySelector('[class*="_question_"]')),
    status: text(root.querySelector('[class*="_status_"]')),
    options,
    boxes: boxes.length === 0 ? 'none' : closed ? 'closed' : 'open',
    sent,
    votes: text(root.querySelector('[class*="_footer_"]')),
  };
  view.unmount();
  return said;
}

/** What "Poll details" says, or null if it does not open. */
function pollVotes(): unknown {
  const dialog = document.querySelector<HTMLElement>('[data-modal-dialog]');
  if (!dialog) return null;
  return {
    title: text(dialog.querySelector('h2')),
    question: text(dialog.querySelector('[class*="_detailsQuestion_"]')),
    options: [...dialog.querySelectorAll('section')].map((section) => [
      text(section.querySelector('[class*="_detailsText_"]')),
      text(section.querySelector('[class*="_detailsMeta_"]')),
      [...section.querySelectorAll('li')].map((li) => [...li.children].map(text)),
    ]),
    buttons: [...dialog.querySelectorAll('footer button')].map(text),
  };
}

function runOf(random: Random): Run {
  const direct = random.chance(0.35);
  const some = <T,>(p: number, value: () => T): T | Record<string, never> =>
    random.chance(p) ? value() : {};
  const chat = makeConversation({
    id: (direct ? 'dm:ana' : 'group:g1') as ConversationId,
    kind: direct ? 'direct' : 'group',
    title: 'Trip',
    memberIds: direct ? ['me', 'ana'] : ['me', ...PEOPLE],
    adminIds: random.chance(0.5) ? ['me'] : ['ana'],
    ...some(0.08, () => ({ blocked: true })),
    ...some(0.08, () => ({ left: true })),
    ...some(0.1, () => ({
      permissions: {
        addMember: 'every-member' as const,
        editDetails: 'every-member' as const,
        sendMessages: 'only-admins' as const,
      },
    })),
  });
  const own = random.chance(0.55);
  const authorId = own ? 'me' : direct ? 'ana' : random.pick([...PEOPLE, 'gone']);
  const sentAt = NOW - random.pick([MINUTE, MINUTE, 5 * HOUR, 23 * HOUR, 30 * HOUR, 9 * DAY]);
  const status = own ? random.pick(['sent', 'delivered', 'read', 'failed'] as const) : 'read';
  const body = random.pick(['Hello', 'Hi \ufffc, it is *here*', '', 'one\ntwo secret']);
  const receipts = Object.fromEntries(
    PEOPLE.filter(() => random.chance(0.6)).map((id) => [
      id,
      {
        status: random.pick(['delivered', 'read'] as const),
        at: sentAt + random.int(1, 90) * MINUTE,
      },
    ]),
  );
  const file = () => ({
    id: `f${random.int(1, 999)}`,
    contentType: random.pick(['image/png', 'application/pdf', '']),
    ...some(0.7, () => ({ fileName: random.pick(['plan.pdf', 'a very long name.png', '']) })),
    ...some(0.8, () => ({ size: random.pick([0, 900, 1536, 10_239, 5_000_000, 99_000_000]) })),
  });
  const emoji = (name: string) => ({
    name,
    attachment: { id: `e-${name}`, contentType: 'image/webp' },
  });
  const message = makeMessage({
    conversationId: chat.id,
    authorId,
    sentAt,
    receivedAt: sentAt + 3 * MINUTE,
    status,
    body,
    ranges: [
      ...(body.includes('\ufffc') ? [{ start: 3, length: 1, mentionId: 'bo' }] : []),
      ...(body.includes('secret') ? [{ start: 8, length: 6, style: 'spoiler' as const }] : []),
    ],
    ...some(own ? 0.8 : 0, () => ({ nonce: 'n1' })),
    ...some(own ? 0.3 : 0, () => ({ sendUnconfirmed: true })),
    ...some(own ? 0.8 : 0, () => ({ receipts })),
    ...some(own ? 0.2 : 0, () => ({ failedRecipients: ['bo'] })),
    ...some(0.1, () => ({ deleted: true, body: '', ranges: [] })),
    ...some(0.2, () => ({ pinned: true })),
    ...some(0.3, () => ({ attachments: random.list(1, 2, file) })),
    ...some(0.2, () => ({ expiresAt: NOW + random.pick([1, 90 * MINUTE, 3 * DAY]) })),
    ...some(0.1, () => ({ edits: 10 })),
    ...some(0.2, () => ({
      sticker: { packId: 'p', stickerId: 1, contentType: 'image/webp', emoji: '🐢' },
    })),
    ...some(0.3, () => ({
      customEmoji: ['wave', 'party'].slice(0, random.int(1, 2)).map(emoji),
    })),
    ...some(0.3, () => ({
      poll: {
        question: 'Where to?',
        options: ['Sea', 'Hills'],
        allowMultiple: false,
        votes: [],
        ...some(0.3, () => ({ ended: true })),
      },
    })),
  });
  if (message.poll) message.poll = pollOf(random);
  // What cannot be sent again without a nonce is not offered here at all.
  if (message.status === 'failed') message.nonce = 'n1';
  return {
    chat,
    contacts: ['me', ...PEOPLE]
      .filter((id) => id === 'me' || random.chance(0.9))
      .map((id) => ({
        id,
        name: { me: 'Juniper', ana: 'Ana Costa', bo: 'Bo', cass: 'Cass' }[id] ?? id,
        color: `var(--snowdrop-avatar-${id.length})`,
        ...(random.chance(0.85) ? { inContacts: true } : {}),
        ...some(0.05, () => ({ blocked: true })),
      })),
    message,
    used: random.list(0, 4, () => random.pick(['👍', '🎉', '🐢', '😂'])),
    can: {
      pins: random.chance(0.8),
      adminDelete: random.chance(0.8),
      polls: random.chance(0.8),
      stickers: random.chance(0.8),
    },
    clock24h: random.chance(0.6),
    receipts: random.chance(0.7),
  };
}

test('message', () => {
  vi.useFakeTimers({
    now: NOW,
    toFake: ['Date', 'setInterval', 'clearInterval', 'setTimeout', 'clearTimeout'],
  });
  const random = new Random(101);
  const runs = Array.from({ length: 160 }, () => runOf(random));
  golden('view', 'message', runs, (run) => {
    const stores = createStores();
    const me = run.contacts.find((c) => c.id === 'me') as Contact;
    stores.session.getState().setSelf(me);
    stores.contacts.getState().upsertMany(run.contacts);
    stores.conversations.getState().upsertMany([run.chat]);
    for (const emoji of run.used) stores.local.getState().noteReactionUsed(emoji);
    stores.settings.getState().update('appearance', { clock24h: run.clock24h });
    stores.settings.getState().update('behaviour', { showReadReceipts: run.receipts });
    const m = run.message;
    stores.messages
      .getState()
      .replaceWindow(run.chat.id, [m], { hasMoreBefore: false, hasMoreAfter: false });
    const features = new Set<Feature>(run.can.stickers ? ['stickers'] : []);
    const nothing = () => undefined;
    const none: never[] = [];
    const app = {
      stores,
      registries: {
        menus: { message: { list: () => [] } },
        hoverActions: { list: () => none, subscribe: () => nothing },
        isVisible: () => true,
      },
      send: {
        capabilities: {
          pin: run.can.pins,
          adminDelete: run.can.adminDelete,
          polls: run.can.polls,
        },
      },
      backend: { capabilities: { features, subscribe: () => () => undefined } },
    } as unknown as AppServices;
    const chat = new ChatController();
    const menu = buildMessageMenu(app, chat, m, {
      openPicker: nothing,
      requestDelete: nothing,
      openDetails: nothing,
      requestEndPoll: nothing,
      requestPin: nothing,
      openStickerPack: nothing,
      openCustomEmoji: nothing,
    });
    const rows = new RowState();
    const view = render(
      <SnowdropContextProvider value={app}>
        <ChatControllerProvider value={chat}>
          <RowStateProvider value={rows}>{null}</RowStateProvider>
        </ChatControllerProvider>
      </SnowdropContextProvider>,
    );
    const of = { messageId: m.id, conversationId: m.conversationId };
    const dialogs: RowDialog[] = [
      { ...of, kind: 'delete', how: 'me' },
      { ...of, kind: 'delete', how: 'everyone' },
      { ...of, kind: 'delete', how: 'admin' },
      { ...of, kind: 'pin', pin: true },
      { ...of, kind: 'pin', pin: false },
      { ...of, kind: 'end-poll' },
      { ...of, kind: 'details' },
    ];
    const said = dialogs.map((dialog) => {
      act(() => {
        rows.setDialog(dialog);
      });
      const said = look();
      act(() => {
        rows.setDialog(null);
      });
      return said;
    });
    act(() => {
      rows.setDialog({ ...of, kind: 'poll-votes' });
    });
    const votes = pollVotes();
    view.unmount();
    const labels = () =>
      [...document.querySelectorAll('[data-snowdrop="hover-bar"] button')].map((b) =>
        b.getAttribute('aria-label'),
      );
    const p = permissionsFor(app, m);
    const bar = render(
      <SnowdropContextProvider value={app}>
        <TooltipProvider>
          {' '}
          <HoverBar
            message={m}
            actions={{ app, chat, m, p } as unknown as ActionContext}
            pickerOpen={false}
            onPickerOpenChange={nothing}
            menuOpen={false}
            onMenuOpenChange={nothing}
            menu={() => []}
            onReact={nothing}
          />
        </TooltipProvider>
      </SnowdropContextProvider>,
    );
    const atHand = labels();
    fireEvent.keyDown(window, { key: 'Shift', ctrlKey: true, shiftKey: true });
    const quick = labels();
    fireEvent.keyUp(window, { key: 'Shift' });
    bar.unmount();
    const poll = m.poll && !m.deleted ? pollCard(m.poll, p) : null;
    return { menu: tidyMenu(menu).map(written), dialogs: said, votes, poll, bar: atHand, quick };
  });
  vi.useRealTimers();
  const sizes = [0, 1, 1023, 1024, 1100, 1126, 1127, 1280, 1331, 10_188, 10_189, 10_240, 10_752];
  const large = [1024 ** 2 - 1, 1024 ** 2, 1.25 * 1024 ** 2, 9.96 * 1024 ** 2, 1024 ** 3];
  const some = Array.from({ length: 200 }, () => random.int(0, 2_000_000_000));
  const bytes = [...sizes, ...large.map(Math.floor), ...some, 5000 * 1024 ** 3];
  golden('domain', 'format_bytes', bytes, formatBytes);
}, 60_000);
