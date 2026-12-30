/** Stories on the whole app: what it shows and stores after every step. */
import { test } from 'vitest';
import type { Message } from '@/core/domain';
import { type Act, Player } from './play';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
/** Where a mention goes in a draft. */
const HERE = '\uFFFC';

function story(name: string, latency: number, tell: (p: Player) => Promise<void>): void {
  test(name.replaceAll('_', ' '), async () => {
    const player = new Player(latency);
    await player.begin();
    await tell(player);
    player.write(name);
    // Not waited for: what is still on its way has no clock any more.
    void player.app.dispose();
  });
}

story('reading', 0, async (p) => {
  const chat = p.chat('orchard-eng');
  await p.step({ do: 'select', chat }, { do: 'open', chat });
  await p.step({ do: 'read', chat });
  await p.step({ do: 'older', chat });
  await p.step({ do: 'older', chat }, { do: 'older', chat });
  const [oldest] = p.loaded(chat);
  await p.step({ do: 'present', chat });
  await p.step({ do: 'jump', chat, id: oldest!.id });
  await p.step(p.incoming('orchard-eng', 'wren', 'while you were reading old things'));
  await p.step({ do: 'newer', chat });
  await p.step({ do: 'send', chat, text: 'back to now' });
  await p.step({ do: 'present', chat });
  await p.step({ do: 'read', chat });
});

story('every_command', 0, async (p) => {
  const chat = p.chat('orchard-eng');
  const ids = p.app.commands.all().filter((c) => c.owner === 'core');
  for (const { id } of ids) await p.step({ do: 'command', id });
  await p.step({ do: 'select', chat }, { do: 'open', chat });
  await p.step({ do: 'command', id: 'core.markRead' });
  for (let i = 0; i < 4; i++) await p.step({ do: 'command', id: 'core.nextSpace' });
});

story('sending', 80, async (p) => {
  const chat = p.chat('orchard-eng');
  const mine = (m: Message) => m.authorId === p.person('me');
  await p.step({ do: 'select', chat }, { do: 'open', chat }, { do: 'wait', ms: 500 });
  await p.step({ do: 'typing', chat, on: true }, { do: 'wait', ms: 3000 });
  await p.step({ do: 'send', chat, text: '**bold** plan, _maybe_ :partyblob:' });
  await p.step({ do: 'wait', ms: 80 });
  await p.step({ do: 'send', chat, text: `${HERE} can you look?`, mentions: [p.person('dev')] });
  const asked = p.last('orchard-eng', mine);
  await p.step({ do: 'send', chat, text: 'and one more' }, { do: 'react', ...asked, emoji: '👀' });
  await p.step(p.incoming('orchard-eng', 'dev', 'on it'), { do: 'wait', ms: 80 });
  await p.step({ do: 'wait', ms: 200 });
  const theirs = p.last('orchard-eng', (m) => m.body === 'on it');
  await p.step(
    { do: 'send', chat, text: 'thanks!', reply: theirs.id },
    { do: 'react', ...theirs, emoji: '❤️' },
    { do: 'wait', ms: 200 },
  );
  await p.step({ do: 'react', ...theirs, emoji: '❤️' }, { do: 'wait', ms: 200 });
  const thanks = p.last('orchard-eng', mine);
  await p.step({ do: 'edit', ...thanks, text: 'thank you!' });
  await p.step({ do: 'wait', ms: 80 });
  await p.step({ do: 'edit', ...thanks, text: 'thank you!' }, { do: 'wait', ms: 80 });
  await p.step({ do: 'unsend', ...thanks });
  await p.step({ do: 'wait', ms: 80 });
  await p.step({ do: 'deleteForMe', ...thanks }, { do: 'wait', ms: 80 });
  await p.step({ do: 'send', chat, text: '   ' });
  await p.step({ do: 'send', chat, text: 'x'.repeat(70_000) });
});

story('failing_to_send', 80, async (p) => {
  const chat = p.chat('dm-mum');
  const mine = (m: Message) => m.authorId === p.person('me');
  await p.step({ do: 'open', chat }, { do: 'wait', ms: 500 });
  await p.step(
    { do: 'fail', kind: 'unreachable' },
    { do: 'send', chat, text: 'first' },
    { do: 'wait', ms: 80 },
  );
  await p.step({ do: 'edit', ...p.last('dm-mum', mine), text: 'first, corrected' });
  await p.step({ do: 'retry', chat, nonce: 'nonce-1' }, { do: 'wait', ms: 80 });
  await p.step(
    { do: 'fail', kind: 'rate-limited' },
    { do: 'send', chat, text: 'second' },
    { do: 'send', chat, text: 'third' },
    { do: 'wait', ms: 400 },
  );
  await p.step({ do: 'fail', kind: 'timeout' }, { do: 'retry', chat, nonce: 'nonce-2' });
  await p.step({ do: 'wait', ms: 80 });
  await p.step({ do: 'discard', chat, nonce: 'nonce-2' }, { do: 'wait', ms: 80 });
  const sent = p.last('dm-mum', mine);
  await p.step(
    { do: 'fail', kind: 'unreachable' },
    { do: 'react', ...sent, emoji: '🎉' },
    { do: 'wait', ms: 80 },
  );
  await p.step(
    { do: 'fail', kind: 'unreachable' },
    { do: 'edit', ...sent, text: 'never arrives' },
    { do: 'wait', ms: 80 },
  );
  await p.step({ do: 'fail', kind: 'unreachable' }, { do: 'unsend', ...sent });
  await p.step({ do: 'wait', ms: 80 });
});

story('events_out_of_order', 100, async (p) => {
  const chat = p.chat('dm-lucia');
  const lucia = p.person('lucia');
  const me = p.person('me');
  await p.step({ do: 'open', chat }, { do: 'wait', ms: 500 });
  const sentAt = p.now();
  await p.step({ do: 'send', chat, text: 'hello' }, { do: 'wait', ms: 50 });
  // Both before our own send is acknowledged.
  await p.step({
    do: 'event',
    name: 'receipt',
    payload: { authorId: lucia, sentAts: [sentAt], type: 'read' },
  });
  await p.step({
    do: 'event',
    name: 'reaction',
    payload: {
      conversationId: chat,
      targetAuthorId: me,
      targetSentAt: sentAt,
      reaction: { emoji: '👋', authorId: lucia, at: sentAt + 10 },
      remove: false,
    },
  });
  await p.step({ do: 'wait', ms: 100 });
  const at = p.now() + 1000;
  const about = { conversationId: chat, targetSentAt: at };
  await p.step(
    {
      do: 'event',
      name: 'reaction',
      payload: {
        ...about,
        targetAuthorId: lucia,
        reaction: { emoji: '😮', authorId: me, at: at + 5 },
        remove: false,
      },
    },
    {
      do: 'event',
      name: 'messageEdited',
      payload: { ...about, authorId: lucia, body: 'edited', ranges: [], editedAt: at + 9 },
    },
  );
  await p.step(
    { do: 'wait', ms: 1000 },
    p.incoming('dm-lucia', 'lucia', 'original', { sentAt: at }),
  );
  // Delivered again, as after a reconnect.
  await p.step(p.incoming('dm-lucia', 'lucia', 'original', { sentAt: at }));
  await p.step({
    do: 'event',
    name: 'messageDeleted',
    payload: { ...about, authorId: lucia, targetSentAt: at + 700 },
  });
  await p.step(
    { do: 'wait', ms: 700 },
    p.incoming('dm-lucia', 'lucia', 'gone already', { sentAt: at + 700 }),
  );
  await p.step({
    do: 'event',
    name: 'readSync',
    payload: { messages: [{ authorId: lucia, sentAt: at + 2000 }], readAt: at + 2500 },
  });
  await p.step(
    { do: 'wait', ms: 2000 },
    p.incoming('dm-lucia', 'lucia', 'read on the phone', { sentAt: at + 2000 }),
  );
  await p.step({
    do: 'event',
    name: 'typing',
    payload: { conversationId: chat, authorId: lucia, typing: true },
  });
  await p.step({ do: 'wait', ms: 14_999 });
  await p.step({ do: 'wait', ms: 1 });
  // Somebody not known, in a chat not known.
  await p.step(
    p.incoming('dm-lucia', 'lucia', 'hi, new here', {
      conversationId: 'dm:00000000-0000-4000-8000-000000000001' as never,
      authorId: '00000000-0000-4000-8000-000000000001',
      id: `00000000-0000-4000-8000-000000000001:${String(p.now())}` as never,
    }),
  );
});

story('a_bad_connection', 100, async (p) => {
  const chat = p.chat('family');
  await p.step({ do: 'select', chat }, { do: 'open', chat }, { do: 'wait', ms: 500 });
  await p.step({ do: 'event', name: 'status', payload: 'offline' });
  await p.step({ do: 'event', name: 'status', payload: 'connecting' });
  await p.step(p.incoming('family', 'mum', 'are you there?'));
  await p.step({ do: 'event', name: 'status', payload: 'online' });
  await p.step({ do: 'wait', ms: 2000 });
  await p.step({ do: 'send', chat, text: 'yes!' }, { do: 'wait', ms: 200 });
  await p.step({ do: 'stop' }, { do: 'wait', ms: 500 });
  await p.step({ do: 'send', chat, text: 'into the void' }, { do: 'wait', ms: 200 });
  await p.step({ do: 'fail', kind: 'unreachable' }, { do: 'start' }, { do: 'wait', ms: 300 });
  await p.step({ do: 'start' }, { do: 'wait', ms: 5000 });
  await p.step({ do: 'refuse' }, { do: 'wait', ms: 1000 });
});

story('groups', 60, async (p) => {
  const chat = p.chat('orchard-eng');
  const [wren, dev, ines] = [p.person('wren'), p.person('dev'), p.person('ines')];
  const change = (c: object) => ({ do: 'group', chat, change: c }) as const;
  await p.step({ do: 'open', chat }, { do: 'wait', ms: 500 });
  await p.step(change({ title: ' Orchard ', description: 'All of it' }), { do: 'wait', ms: 60 });
  await p.step(
    change({ addMemberIds: [wren], removeMemberIds: [dev] }),
    change({ addAdminIds: [wren] }),
    { do: 'wait', ms: 200 },
  );
  await p.step(change({ title: '' }), change({ title: 'x'.repeat(300) }));
  await p.step(change({ link: 'approval', permissions: { sendMessages: 'only-admins' } }), {
    do: 'wait',
    ms: 60,
  });
  await p.step({ do: 'fail', kind: 'unreachable' }, change({ title: 'No' }), {
    do: 'wait',
    ms: 60,
  });
  await p.step(
    { do: 'makeGroup', title: 'Two of us', members: [wren] },
    { do: 'makeGroup', title: ' ', members: [wren] },
    { do: 'wait', ms: 60 },
  );
  await p.step({ do: 'timer', chat, seconds: 3600 }, { do: 'wait', ms: 60 });
  await p.step(change({ removeAdminIds: [ines, wren] }), { do: 'wait', ms: 60 });
  await p.step({ do: 'leave', chat, admins: [] }, { do: 'wait', ms: 60 });
  await p.step({ do: 'leave', chat, admins: [ines] }, { do: 'wait', ms: 60 });
  await p.step({ do: 'send', chat, text: 'still here?' }, change({ title: 'Mine' }));
  // One we are no admin of.
  await p.step({ do: 'group', chat: p.chat('family'), change: { addAdminIds: [p.person('dad')] } });
});

story('message_requests', 60, async (p) => {
  const [person, group] = [p.chat('request-dm'), p.chat('request-group')];
  await p.step({ do: 'open', chat: person }, { do: 'read', chat: person });
  await p.step({ do: 'send', chat: person, text: 'who is this?' });
  await p.step({ do: 'accept', chat: person }, { do: 'wait', ms: 60 });
  await p.step({ do: 'read', chat: person }, { do: 'wait', ms: 60 });
  await p.step({ do: 'send', chat: person, text: 'hello' }, { do: 'wait', ms: 60 });
  await p.step({ do: 'fail', kind: 'unreachable' }, { do: 'remove', chat: group });
  await p.step({ do: 'wait', ms: 60 });
  await p.step({ do: 'remove', chat: group }, { do: 'wait', ms: 200 });
  const tavi = p.chat('dm-tavi');
  await p.step({ do: 'open', chat: tavi }, { do: 'block', chat: tavi }, { do: 'wait', ms: 60 });
  await p.step({ do: 'send', chat: tavi, text: 'no' }, p.incoming('dm-tavi', 'tavi', 'hey'));
  await p.step({ do: 'unblock', chat: tavi }, { do: 'wait', ms: 60 });
  await p.step(p.incoming('dm-tavi', 'tavi', 'hey again'));
  const answered = (chat: string, answer: string) =>
    ({
      do: 'event',
      name: 'messageRequestResponse',
      payload: { conversationId: chat, answer, at: p.now() },
    }) as const;
  await p.step(answered(tavi, 'block'), { do: 'wait', ms: 60 });
  await p.step({ do: 'wait', ms: 1000 }, answered(tavi, 'accept'), { do: 'wait', ms: 60 });
  await p.step({ do: 'select', chat: person });
  await p.step(answered(person, 'delete'), { do: 'wait', ms: 200 });
  await p.step(p.incoming('request-dm', 'perrin', 'me again'), { do: 'wait', ms: 60 });
  // Deleted on the phone while a message to it is on its way.
  await p.step({ do: 'send', chat: tavi, text: 'too late' }, { do: 'wait', ms: 30 });
  await p.step(answered(tavi, 'delete'), { do: 'wait', ms: 10 });
  await p.step({ do: 'wait', ms: 500 });
});

story('safety_numbers', 60, async (p) => {
  const chat = p.chat('dm-annika');
  const who = p.person('annika');
  await p.step({ do: 'select', chat }, { do: 'open', chat }, { do: 'wait', ms: 500 });
  await p.step({ do: 'safety', who }, { do: 'wait', ms: 60 });
  await p.step({ do: 'verify', who }, { do: 'wait', ms: 60 });
  await p.step({ do: 'newKey', who }, { do: 'send', chat, text: 'hi' }, { do: 'wait', ms: 60 });
  await p.step({ do: 'verify', who }, { do: 'wait', ms: 200 });
  await p.step({ do: 'approve', who }, { do: 'wait', ms: 200 });
  await p.step({ do: 'retry', chat, nonce: 'nonce-1' }, { do: 'wait', ms: 60 });
  const marked = (verified: boolean) =>
    ({
      do: 'event',
      name: 'identityVerified',
      payload: { contactId: who, verified, at: p.now() },
    }) as const;
  await p.step(marked(true), { do: 'wait', ms: 60 });
  await p.step({ do: 'wait', ms: 1000 }, marked(false), { do: 'wait', ms: 60 });
  await p.step({ do: 'unverify', who }, { do: 'wait', ms: 60 });
});

story('polls_and_pins', 60, async (p) => {
  const chat = p.chat('crux');
  await p.step({ do: 'open', chat }, { do: 'wait', ms: 500 });
  const ask: Act = {
    do: 'poll',
    chat,
    question: ' When? ',
    options: ['Tue', ' Thu', ''],
    multiple: false,
  };
  await p.step(ask, { do: 'wait', ms: 60 });
  const poll = p.last('crux', (m) => m.poll !== undefined);
  const { sentAt, authorId } = p.loaded(chat).find((m) => m.id === poll.id)!;
  await p.step({ do: 'vote', ...poll, options: [0] }, { do: 'vote', ...poll, options: [1] });
  await p.step({ do: 'wait', ms: 200 });
  await p.step({ do: 'vote', ...poll, options: [0, 1] }, { do: 'wait', ms: 60 });
  const about = { conversationId: chat, targetSentAt: sentAt };
  const theirs = { ...about, targetAuthorId: authorId, voterId: p.person('kofi') };
  await p.step(
    {
      do: 'event',
      name: 'pollVote',
      payload: { ...theirs, optionIndexes: [0], voteCount: 2, at: p.now() },
    },
    {
      do: 'event',
      name: 'pollVote',
      payload: { ...theirs, optionIndexes: [1], voteCount: 1, at: p.now() },
    },
  );
  await p.step({ do: 'fail', kind: 'unreachable' }, { do: 'vote', ...poll, options: [] });
  await p.step({ do: 'wait', ms: 60 });
  await p.step({ do: 'pin', ...poll, on: true }, { do: 'wait', ms: 60 });
  await p.step({
    do: 'event',
    name: 'messagePinned',
    payload: {
      ...about,
      targetAuthorId: authorId,
      pinned: false,
      by: p.person('lucia'),
      at: p.now(),
    },
  });
  await p.step({ do: 'endPoll', ...poll }, { do: 'wait', ms: 60 });
  await p.step({ do: 'endPoll', ...poll }, { do: 'vote', ...poll, options: [0] });
});

story('disappearing_messages', 60, async (p) => {
  const chat = p.chat('dm-bram');
  await p.step({ do: 'select', chat }, { do: 'open', chat }, { do: 'wait', ms: 500 });
  await p.step({ do: 'timer', chat, seconds: 30 }, { do: 'wait', ms: 60 });
  await p.step({ do: 'send', chat, text: 'soon gone' }, { do: 'wait', ms: 60 });
  await p.step(p.incoming('dm-bram', 'bram', 'mine too', { expiresAfterReadMs: 40_000 }));
  await p.step({ do: 'wait', ms: 5000 });
  await p.step({ do: 'read', chat }, { do: 'wait', ms: 60 });
  await p.step({ do: 'wait', ms: 25_000 });
  await p.step({ do: 'wait', ms: 10_000 });
  await p.step({ do: 'timer', chat, seconds: 0 }, { do: 'wait', ms: 60 });
});

story('deleted_on_the_phone', 60, async (p) => {
  const chat = p.chat('books');
  await p.step({ do: 'select', chat }, { do: 'open', chat }, { do: 'wait', ms: 500 });
  const messages = p.loaded(chat).filter((m) => m.kind === 'normal');
  const [ref, newest] = [messages.at(-1)!, messages.at(-2)!].map((m) => ({
    authorId: m.authorId,
    sentAt: m.sentAt,
  }));
  const gone = (more: object) =>
    ({
      do: 'event',
      name: 'deleteForMe',
      payload: { messages: [], conversations: [], ...more },
    }) as const;
  await p.step(gone({ messages: [{ conversationId: chat, ...ref }] }));
  await p.step(p.incoming('books', 'samir', 'came after the clearing'));
  const cleared = { conversationId: chat, mostRecentNonExpiring: [], isFullDelete: false };
  await p.step(
    gone({ conversations: [{ ...cleared, mostRecent: [{ authorId: 'x', sentAt: 1 }] }] }),
  );
  await p.step(gone({ conversations: [{ ...cleared, mostRecent: [newest] }] }));
  const [last] = p.loaded(chat).slice(-1);
  const recent = [{ authorId: last!.authorId, sentAt: last!.sentAt }];
  await p.step(gone({ conversations: [{ ...cleared, mostRecent: recent, isFullDelete: true }] }));
  await p.step(p.incoming('books', 'annika', 'a fresh start'));
});

story('arranging', 0, async (p) => {
  const [mum, books] = [p.chat('dm-mum'), p.chat('books')];
  await p.step({ do: 'pinChat', chat: mum, on: true }, { do: 'mute', chat: books, on: true });
  await p.step({ do: 'draft', chat: mum, text: 'dear m' }, { do: 'wait', ms: 399 });
  await p.step({ do: 'draft', chat: mum, text: 'dear mum' }, { do: 'wait', ms: 1 });
  await p.step({ do: 'wait', ms: 1000 });
  await p.step({ do: 'archive', chat: mum, on: true }, { do: 'archive', chat: books, on: true });
  await p.step(p.incoming('dm-mum', 'mum', 'hello?'), p.incoming('books', 'annika', 'chapter 4'));
  await p.step({ do: 'wait', ms: 1000 });
  await p.step({ do: 'note', who: p.person('mum'), text: 'birthday in May' });
  await p.step({ do: 'markUnread', chat: p.chat('dm-lucia'), on: true }, { do: 'wait', ms: 1000 });
  await p.step({ do: 'read', chat: p.chat('dm-lucia') }, { do: 'wait', ms: 1000 });
  await p.step({ do: 'draft', chat: mum, text: ' ' }, { do: 'send', chat: mum, text: 'dear mum' });
  await p.step({ do: 'wait', ms: 1000 });
  await p.step({
    do: 'profile',
    profile: { givenName: ' Robin ', familyName: '', about: 'Hi', aboutEmoji: '🌱' },
  });
  const { conversations } = p.app.stores;
  const group = conversations.getState().byId[books]!;
  await p.step({
    do: 'event',
    name: 'conversationUpdated',
    payload: { ...group, title: 'Book Nook II', lastActivityAt: 1 },
  });
  const contact = p.app.stores.contacts.getState().byId[p.person('mum')]!;
  await p.step({
    do: 'event',
    name: 'contactUpdated',
    payload: { ...contact, about: 'Gardening' },
  });
});

story('a_lively_hour', 120, async (p) => {
  const [open, other] = [p.chat('crux'), p.chat('orchard-watercooler')];
  await p.step({ do: 'select', chat: open }, { do: 'open', chat: open }, { do: 'wait', ms: 500 });
  await p.step({ do: 'lively', on: true }, { do: 'wait', ms: MINUTE });
  await p.step({ do: 'wait', ms: 5 * MINUTE });
  await p.step(
    { do: 'send', chat: open, text: 'who is in on Thursday?' },
    { do: 'wait', ms: 20_000 },
  );
  await p.step(
    { do: 'select', chat: other },
    { do: 'open', chat: other },
    { do: 'read', chat: other },
  );
  await p.step({ do: 'wait', ms: 10 * MINUTE });
  await p.step({ do: 'older', chat: open }, { do: 'read', chat: open }, { do: 'wait', ms: 1000 });
  await p.step({ do: 'wait', ms: HOUR });
  await p.step({ do: 'lively', on: false }, { do: 'wait', ms: 5 * MINUTE });
});
