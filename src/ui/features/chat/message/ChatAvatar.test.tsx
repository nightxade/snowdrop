/**
 * Profile pictures inside a chat (DECISIONS H18): one switch, `appearance.showAvatars`, governs
 * every picture of a person in the message list and its messages. Each surface is rendered with
 * the setting on (it must show a picture, or the "off" half would prove nothing) and off (no avatar
 * element at all; names stay). A source guard keeps the next surface from forgetting the switch.
 */
import { act, cleanup, fireEvent, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ReactElement } from 'react';
import type { Snowdrop } from '@/app/createSnowdrop';
import { initialsFor, type ConversationView, type Message } from '@/core/domain';
import { makeMessage } from '@/core/domain/testing';
import { bootSnowdrop, renderWithSnowdrop } from '@/test/renderWithSnowdrop';
import { ChatController, ChatControllerProvider } from '../ChatController';
import { PinnedPopover } from '../header/PinnedPopover';
import { MessageResult } from '../header/MessageResult';
import { ConversationIntro } from '../list/ConversationIntro';
import { RowState } from '../list/rowState';
import { RowStateProvider } from './RowStateProvider';
import { MessageDetails } from './MessageDetails';
import { MessageItem } from './MessageItem';
import { PollVotesDialog } from './PollCard';
import { QuoteHeader } from './QuoteHeader';

const snowdrops: Snowdrop[] = [];
afterEach(async () => {
  cleanup();
  vi.restoreAllMocks();
  for (const s of snowdrops.splice(0)) await s.dispose();
});

const AVATAR = '[data-avatar]';
const avatars = () => [...document.querySelectorAll<HTMLElement>(AVATAR)];

async function world() {
  const snowdrop = await bootSnowdrop();
  snowdrops.push(snowdrop);
  const conv = Object.values(snowdrop.stores.conversations.getState().byId).find(
    (c) => c.title === 'Orchard · Engineering',
  )!;
  const selfId = snowdrop.stores.session.getState().self!.id;
  const [alice, bob] = conv.memberIds.filter((id) => id !== selfId) as [string, string];
  const name = (id: string) => snowdrop.stores.contacts.getState().byId[id]!.name;
  // A reply, in the chat, from alice to bob's message.
  const reply = makeMessage({
    authorId: alice,
    conversationId: conv.id,
    sentAt: 1_700_000_000_000,
    body: 'a reply with a quote above it',
    quote: { authorId: bob, sentAt: 1_699_999_000_000, text: 'what was asked' },
  });
  await act(async () => {
    snowdrop.stores.ui.getState().selectConversation(conv.id);
    await snowdrop.history.open(conv.id);
  });
  act(() => {
    snowdrop.stores.messages.getState().appendLive(reply);
  });
  return { snowdrop, conv, selfId, alice, bob, name, reply };
}

type World = Awaited<ReturnType<typeof world>>;

function row(w: World, message: Message, continuation = false): ReactElement {
  return (
    <ChatControllerProvider value={new ChatController()}>
      <RowStateProvider value={new RowState()}>
        <div data-snowdrop="message-log">
          <MessageItem conversationId={w.conv.id} id={message.id} continuation={continuation} />
        </div>
      </RowStateProvider>
    </ChatControllerProvider>
  );
}

function setPictures(snowdrop: Snowdrop, on: boolean) {
  act(() => {
    snowdrop.stores.settings.getState().update('appearance', { showAvatars: on });
  });
}

/** Every surface where a person's picture can appear in the chat. `ready` waits for async content. */
const SURFACES: {
  name: string;
  element: (w: World) => ReactElement;
  ready?: (w: World) => void;
  open?: () => void;
}[] = [
  { name: 'the gutter of a header row', element: (w) => row(w, w.reply) },
  {
    name: 'the quote header of a reply',
    element: (w) => (
      <QuoteHeader
        quote={w.reply.quote!}
        nameFor={w.name}
        conversationId={w.conv.id}
        onJump={() => undefined}
      />
    ),
  },
  {
    name: 'poll voters',
    element: (w) => (
      <PollVotesDialog
        poll={{
          question: 'Where?',
          options: ['Pizza', 'Ramen'],
          allowMultiple: true,
          votes: [
            { voterId: w.alice, optionIndexes: [0], voteCount: 1, at: 1 },
            { voterId: w.bob, optionIndexes: [1], voteCount: 1, at: 1 },
          ],
        }}
        conversationId={w.conv.id}
        onEnd={undefined}
        onOpenChange={() => undefined}
      />
    ),
  },
  {
    name: 'message details (read by)',
    element: (w) => (
      <MessageDetails
        message={{
          ...w.reply,
          authorId: w.selfId,
          receipts: { [w.alice]: { status: 'read', at: 2 } },
        }}
        onOpenChange={() => undefined}
      />
    ),
  },
  {
    name: 'a message result (search, mentions inbox)',
    element: (w) => <MessageResult message={w.reply} onOpen={() => undefined} />,
  },
  {
    name: 'the pinned messages popover',
    element: (w) => (
      <ChatControllerProvider value={new ChatController()}>
        <PinnedPopover conversation={w.conv as unknown as ConversationView} />
      </ChatControllerProvider>
    ),
    ready: (w) => {
      vi.spyOn(w.snowdrop.repository, 'pinned').mockImplementation(() =>
        Promise.resolve([{ ...w.reply, pinned: true }]),
      );
    },
    open: () => {
      fireEvent.click(screen.getByRole('button', { name: 'Pinned messages' }));
    },
  },
  {
    name: 'the conversation intro',
    element: (w) => <ConversationIntro conversationId={w.conv.id} />,
  },
];

describe('profile pictures in a chat', () => {
  for (const surface of SURFACES) {
    it(`${surface.name}: a picture with the setting on, none at all with it off`, async () => {
      const w = await world();
      surface.ready?.(w);
      setPictures(w.snowdrop, true);
      renderWithSnowdrop(w.snowdrop, surface.element(w));
      surface.open?.();
      if (surface.open) await screen.findByText(w.reply.body);
      expect(
        avatars().length,
        'no picture with the setting on: the test sees nothing',
      ).toBeGreaterThan(0);

      setPictures(w.snowdrop, false);
      expect(avatars().length, 'a picture shows with the setting off').toBe(0);
    });
  }

  it('with the setting off a reply row keeps names and the quote text, and has no picture', async () => {
    const w = await world();
    setPictures(w.snowdrop, false);
    renderWithSnowdrop(w.snowdrop, row(w, w.reply));
    const article = screen.getByRole('article');
    expect(avatars()).toHaveLength(0);
    expect(article.querySelector('img')).toBeNull();
    expect(
      within(article).getByText(w.name(w.alice), { selector: '[data-snowdrop="message-author"]' }),
    ).toBeTruthy();
    expect(within(article).getByText(w.name(w.bob))).toBeTruthy();
    expect(within(article).getByText('what was asked')).toBeTruthy();
  });

  it('on by default: a header row has one picture beside its name, 32px, with readable initials', async () => {
    const w = await world();
    expect(w.snowdrop.stores.settings.getState().appearance.showAvatars).toBe(true);
    renderWithSnowdrop(w.snowdrop, row(w, w.reply));
    const article = screen.getByRole('article');
    const gutter = article.querySelector('[class*="gutter"]')!;
    const inGutter = [...gutter.querySelectorAll<HTMLElement>(AVATAR)];
    expect(inGutter).toHaveLength(1);
    expect(inGutter[0]!.style.getPropertyValue('--avatar-size')).toBe('32px');
    expect(inGutter[0]!.textContent).toBe(initialsFor(w.name(w.alice)));
    // The quote header has its own, small, picture: a colour dot without a photo.
    const quote = article.querySelector('[data-snowdrop="message-quote"]')!;
    const inQuote = quote.querySelectorAll<HTMLElement>(AVATAR);
    expect(inQuote).toHaveLength(1);
    expect(inQuote[0]!.style.getPropertyValue('--avatar-size')).toBe('16px');
    expect(inQuote[0]!.textContent).toBe('');
  });

  it('a continuation row has no picture, with the setting on', async () => {
    const w = await world();
    renderWithSnowdrop(w.snowdrop, row(w, w.reply, true));
    expect(screen.getByRole('article').querySelector('[class*="gutter"] ' + AVATAR)).toBeNull();
  });

  it('the picture opens the author popover, as the name does', async () => {
    const w = await world();
    renderWithSnowdrop(w.snowdrop, row(w, w.reply));
    const button = screen.getByRole('button', { name: `${w.name(w.alice)}'s profile` });
    fireEvent.click(button);
    expect(await screen.findByRole('dialog')).toBeTruthy();
  });

  it('the TUI shell never shows pictures, whatever the setting says', async () => {
    const w = await world();
    act(() => {
      w.snowdrop.stores.settings
        .getState()
        .update('appearance', { shell: 'tui', showAvatars: true });
    });
    renderWithSnowdrop(w.snowdrop, row(w, w.reply));
    expect(avatars()).toHaveLength(0);
  });
});

describe('every picture in the chat goes through ChatAvatar', () => {
  // Raw sources of the chat feature (tests and the gate itself aside).
  const sources = import.meta.glob<string>('../**/*.tsx', {
    query: '?raw',
    import: 'default',
    eager: true,
  });
  // Outside the message list; they are not governed by the setting (listed in DECISIONS H18).
  const OUTSIDE = [
    '../composer/AutocompletePopover.tsx',
    '../request/MessageRequestBar.tsx',
    '../ConversationDetails.tsx',
    '../ChatHeader.tsx',
  ];

  it('no file in the chat feature imports an avatar component directly, except ChatAvatar and the outside list', () => {
    const offenders = Object.entries(sources)
      .filter(([file]) => !file.includes('.test.') && !file.endsWith('/ChatAvatar.tsx'))
      .filter(([file]) => !OUTSIDE.includes(file))
      .filter(([, text]) =>
        /\b(?:PersonAvatar|ConversationAvatar(?:ById)?)\b|<Avatar\b/u.test(text),
      )
      .map(([file]) => file);
    expect(offenders).toEqual([]);
  });

  it('the outside list is still true: those files really do show an avatar', () => {
    for (const file of OUTSIDE) {
      expect(sources[file], file).toMatch(/Avatar/u);
    }
  });
});
