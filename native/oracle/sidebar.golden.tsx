// @vitest-environment happy-dom
/**
 * What the rail and the sidebar show, while the stores under them change: the real components and
 * hooks, on real stores and nothing else of the app.
 */
import { act, cleanup, render } from '@testing-library/react';
import { afterEach, test, vi } from 'vitest';
import type { Contact, Conversation, ConversationId, Message } from '@/core/domain';
import { makeConversation, makeMessage } from '@/core/domain/testing';
import { createStores, HOME, type SpacesData, type Stores } from '@/core/stores';
import { FolderEntry } from '@/ui/features/rail/FolderEntry';
import { SpaceTile } from '@/ui/features/rail/SpaceTile';
import { useHomeUnread } from '@/ui/features/rail/useUnread';
import { jumpToUnread, stepSidebar } from '@/ui/features/shell/useCoreCommands';
import { ConversationRow } from '@/ui/features/sidebar/ConversationRow';
import { visibleIds } from '@/ui/features/sidebar/model';
import { UserPanel } from '@/ui/features/sidebar/UserPanel';
import {
  currentNavigationOrder,
  useRenderedOrder,
  useSidebarModel,
} from '@/ui/features/sidebar/useSidebarModel';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { TooltipProvider } from '@/ui/primitives';
import { golden, Random } from './golden';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
afterEach(cleanup);

/** Mutes end around it; nothing here lets time pass. */
const NOW = 1000;
const PEOPLE = ['ana', 'bo', 'cass', 'dee'];
const DIRECT = PEOPLE.map((p) => `dm:${p}` as ConversationId);
const GROUPS = ['group:g1', 'group:g2', 'group:g3', 'group:g4'] as ConversationId[];
const CHATS = [...DIRECT, ...GROUPS];
const TITLES = ['Alpha', 'beta', 'Émile', 'Zed', 'Weekend  trip', '10', '9'];
const NAMES = ['Ana Costa', 'Bo', 'Cass  Du Bois', 'dee', '李 小龙'];

type Op = { op: string; [key: string]: unknown };
interface Run {
  spaces: SpacesData;
  split: boolean;
  ready: boolean;
  /** Each is one update, seen before the next. */
  steps: Op[];
}

function maker(random: Random) {
  const chat = () => random.pick(CHATS);
  const conversation = (id: ConversationId): Conversation =>
    makeConversation({
      id,
      kind: id.startsWith('dm:') ? 'direct' : 'group',
      title: random.pick(TITLES),
      lastActivityAt: random.int(1, 9),
      memberIds: id.startsWith('dm:')
        ? ['me', id.slice(3)]
        : ['me', ...random.list(0, 2, () => random.pick(PEOPLE))],
      ...(random.chance(0.1) ? { blocked: true } : {}),
    });
  const message = (id: ConversationId): Message =>
    makeMessage({
      conversationId: id,
      authorId: random.pick(['me', ...PEOPLE]),
      sentAt: random.int(1, 9),
      body: random.pick(['hi  there', 'see you\nthen', '']),
      ...(random.chance(0.1) ? { deleted: true } : {}),
      ...(random.chance(0.1) ? { kind: 'system' as const, systemText: 'Ana joined' } : {}),
    });
  const contact = (id: string): Contact => ({
    id,
    name: random.pick(NAMES),
    color: `var(--snowdrop-avatar-${random.int(1, 12)})`,
    ...(random.chance(0.6) ? { inContacts: true } : {}),
    ...(random.chance(0.1) ? { blocked: true } : {}),
  });
  const spaces = (): SpacesData => {
    const free = [...GROUPS, ...DIRECT].filter(() => random.chance(0.4));
    const ids = ['s1', 's2', 's3'].filter(() => random.chance(0.6));
    const taken = () => free.splice(0, random.int(0, 3));
    const rail: SpacesData['rail'] = [];
    const folder = ids.length > 1 && random.chance(0.5);
    if (folder)
      rail.push({
        type: 'folder',
        id: 'f1',
        name: 'Work',
        collapsed: random.chance(0.5),
        spaceIds: ids.slice(0, 2),
        ...(random.chance(0.5) ? { hue: 4 } : {}),
      });
    for (const id of folder ? ids.slice(2) : ids) rail.push({ type: 'space', id });
    return {
      spaces: Object.fromEntries(
        ids.map((id, at) => [
          id,
          {
            id,
            name: random.pick(['Trips', 'Book club', 'work']),
            hue: at + 1,
            muted: random.chance(0.3),
            ...(random.chance(0.3) ? { emoji: '🌿' } : {}),
            categories: [
              {
                id: `${id}-a`,
                name: 'Chats',
                collapsed: random.chance(0.4),
                conversationIds: taken(),
              },
              ...(random.chance(0.5)
                ? [{ id: `${id}-b`, name: 'More', collapsed: false, conversationIds: taken() }]
                : []),
            ],
          },
        ]),
      ),
      rail,
      homeCollapsed: {
        conversations: random.chance(0.4),
        direct: random.chance(0.3),
        groups: random.chance(0.3),
      },
      seeded: true,
    };
  };
  const makers: (() => Op)[] = [
    () => ({ op: 'chats', chats: random.list(1, 3, () => conversation(chat())) }),
    () => ({ op: 'chats', chats: random.list(1, 3, () => conversation(chat())) }),
    () => ({ op: 'remove', chat: chat() }),
    () => ({ op: 'bump', chat: chat(), at: random.int(5, 20) }),
    () => ({ op: 'bump', chat: chat(), at: random.int(5, 20) }),
    () => ({ op: 'unread', chat: chat(), count: random.int(0, 3), mentions: random.int(0, 1) }),
    () => ({ op: 'unread', chat: chat(), count: random.int(0, 3), mentions: 0 }),
    () => ({ op: 'unread', chat: chat(), count: 0, mentions: 0 }),
    () => ({ op: 'latest', message: message(chat()) }),
    () => ({ op: 'latest', message: message(chat()) }),
    () => ({ op: 'pinned', chat: chat(), on: random.chance(0.6) }),
    () => ({ op: 'archived', chat: chat(), on: random.chance(0.5) }),
    () => ({ op: 'unarchive', chat: chat() }),
    () => ({ op: 'marked', chat: chat(), on: random.chance(0.7) }),
    () => ({ op: 'mute', chat: chat(), on: random.chance(0.7) }),
    () => ({ op: 'timed', chat: chat(), until: random.pick([NOW - 1, NOW, NOW + 1]) }),
    () => ({ op: 'accept', chat: chat() }),
    () => ({ op: 'contacts', contacts: random.list(1, 2, () => contact(random.pick(PEOPLE))) }),
    () => ({
      op: 'typing',
      chat: chat(),
      who: random.pick(['me', ...PEOPLE]),
      on: random.chance(0.8),
    }),
    () => ({ op: 'select', chat: chat() }),
    () => ({ op: 'catchingUp', on: true }),
    () => ({ op: 'catchingUp', on: true }),
    () => ({ op: 'catchingUp', on: false }),
    () => ({ op: 'released', chat: chat() }),
    () => ({ op: 'link', link: random.pick(['online', 'connecting', 'offline', 'error']) }),
    () => ({ op: 'import', percent: random.int(0, 100), on: random.chance(0.6) }),
    () => ({ op: 'spaceMuted', space: random.pick(['s1', 's2']), on: random.chance(0.6) }),
  ];
  return { conversation, contact, spaces, step: () => random.pick(makers)() };
}

function apply(stores: Stores, o: Op): void {
  const chat = o.chat as ConversationId;
  const on = o.on as boolean;
  const conversations = stores.conversations.getState();
  const local = stores.local.getState();
  const session = stores.session.getState();
  switch (o.op) {
    case 'chats':
      conversations.upsertMany(o.chats as Conversation[]);
      break;
    case 'remove':
      conversations.removeMany([chat]);
      break;
    case 'bump':
      conversations.bumpActivity(chat, o.at as number);
      break;
    case 'unread':
      conversations.setUnread(chat, { count: o.count as number, mentions: o.mentions as number });
      break;
    case 'latest':
      conversations.noteLatest(o.message as Message);
      break;
    case 'pinned':
      local.setPinned(chat, on);
      break;
    case 'archived':
      local.setArchived(chat, on);
      break;
    case 'unarchive':
      local.unarchive(chat);
      break;
    case 'marked':
      local.setMarkedUnread(chat, on);
      break;
    case 'mute':
      local.setMuted(chat, on);
      break;
    case 'timed':
      local.setMuted(chat, { until: o.until as number });
      break;
    case 'accept':
      local.markAccepted(chat, 1);
      break;
    case 'contacts':
      stores.contacts.getState().upsertMany(o.contacts as Contact[]);
      break;
    case 'typing':
      stores.typing.getState().setTyping(chat, o.who as string, on, NOW);
      break;
    case 'select':
      stores.ui.getState().selectConversation(chat);
      break;
    case 'place':
      stores.ui.getState().selectSpace(o.space as string);
      break;
    case 'catchingUp':
      session.setCatchingUp(on);
      break;
    case 'released':
      session.releaseHeld([chat]);
      break;
    case 'synced':
      session.markSynced();
      break;
    case 'link':
      session.setLink(o.link as 'online');
      break;
    case 'import':
      session.setHistoryImport({
        status: on ? 'importing' : 'idle',
        percent: o.percent as number,
      });
      break;
    case 'spaceMuted':
      stores.spaces.getState().updateSpace(o.space as string, { muted: on });
      break;
  }
}

/** Every row, on screen or not: a row that is first made during a catch-up holds what it finds. */
function Probe({ stores, tell }: { stores: Stores; tell: (model: unknown) => void }) {
  const model = useSidebarModel();
  const home = useHomeUnread();
  const sections = model.sections.map((s) => ({
    id: s.id,
    title: s.title,
    collapsed: s.collapsed,
    ids: visibleIds(s, model.selected, model.attention),
  }));
  useRenderedOrder(
    model.space,
    sections.flatMap((s) => s.ids),
  );
  tell({ sections, archived: model.archived, busy: model.catchingUp, home });
  const { rail } = stores.spaces.getState();
  return (
    <>
      {Object.keys(stores.conversations.getState().byId).map((id) => (
        <ConversationRow
          key={id}
          id={id as ConversationId}
          variant="home"
          selected={id === model.selected}
          tabStop={false}
        />
      ))}
      {rail.map((e) =>
        e.type === 'folder' ? (
          <FolderEntry key={e.id} folder={e} />
        ) : (
          <SpaceTile key={e.id} spaceId={e.id} />
        ),
      )}
      <UserPanel />
    </>
  );
}

function rows() {
  return [...document.querySelectorAll('[data-snowdrop="conversation-row"]')].map((row) => {
    const face = row.querySelector<HTMLElement>('[data-avatar]');
    const flags = ['unread', 'muted', 'pinned', 'request', 'blocked'];
    return [
      row.getAttribute('data-row-id'),
      row.querySelector('[data-conversation-id]')?.getAttribute('aria-label'),
      [
        ...flags.filter((name) => row.hasAttribute(`data-${name}`)),
        ...(row.querySelector('[data-typing]') ? ['typing'] : []),
      ].join(' '),
      row.querySelector('[class*="previewText"]')?.textContent ?? '',
      face?.textContent,
      face?.style.getPropertyValue('--avatar-color'),
      face?.getAttribute('data-shape'),
    ];
  });
}

/** The tiles in order, folders' included, by what a screen reader says. */
const tiles = () =>
  [...document.querySelectorAll('[data-rail-id]')].map((tile) => [
    tile.getAttribute('data-rail-id'),
    tile.getAttribute('aria-label'),
    tile.getAttribute('aria-current') === 'page',
    tile.textContent,
  ]);

function panel() {
  const texts = [...document.querySelectorAll('[data-snowdrop="user-panel"] span[class]')].map(
    (s) => s.textContent,
  );
  return {
    texts: texts.slice(-2),
    progress: document.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow') ?? null,
  };
}

/** The stores, but choosing a chat is written down instead of done. */
function asking(stores: Stores, go: (stores: Stores) => boolean): [string, string] | null {
  const state = stores.ui.getState();
  let to: [string, string] | null = null;
  const ui = {
    getState: () => ({
      ...state,
      selectConversation: (id: ConversationId, space = state.selectedSpace) => {
        to = [space, id];
      },
    }),
  };
  go({ ...stores, ui } as unknown as Stores);
  return to;
}

test('sidebar', () => {
  vi.useFakeTimers({ now: NOW, toFake: ['Date', 'setInterval', 'clearInterval'] });
  const random = new Random(71);
  const make = maker(random);
  const runs = Array.from({ length: 80 }, (): Run => {
    const spaces = make.spaces();
    const some = CHATS.filter(() => random.chance(0.7));
    const ready = random.chance(0.8);
    const places = [HOME, HOME, ...Object.keys(spaces.spaces)];
    const steps: Op[] = [
      { op: 'contacts', contacts: PEOPLE.filter(() => random.chance(0.8)).map(make.contact) },
      ...(ready ? [] : [{ op: 'catchingUp', on: true }]),
      { op: 'chats', chats: some.map(make.conversation) },
      ...(ready ? [] : [{ op: 'synced' }]),
      ...CHATS.filter(() => random.chance(0.75)).map((chat) => ({ op: 'accept', chat })),
      ...(ready ? some : [])
        .filter(() => random.chance(0.4))
        .map((chat) => ({ op: 'unread', chat, count: 2, mentions: random.int(0, 1) })),
      { op: 'place', space: random.pick(places) },
      ...random.list(6, 24, make.step),
    ];
    return { spaces, split: random.chance(0.3), ready, steps };
  });
  golden('view', 'sidebar', runs, (run) => {
    const stores = createStores({ spaces: run.spaces });
    stores.settings.getState().update('appearance', { splitHomeByType: run.split });
    const session = stores.session.getState();
    session.setSelf({ id: 'me', name: 'Sam Park', color: 'var(--snowdrop-avatar-3)' });
    session.setBackendKind('signal-cli');
    session.setLink('online');
    if (run.ready) session.markSynced();
    const app = {
      stores,
      commands: { get: () => undefined, execute: () => undefined },
      backend: {
        kind: 'mock',
        capabilities: { features: new Set(), subscribe: () => () => undefined },
      },
    } as unknown as AppServices;
    let model: unknown = null;
    const tree = () => (
      <SnowdropContextProvider value={app}>
        <TooltipProvider>
          <Probe stores={stores} tell={(m) => (model = m)} />
        </TooltipProvider>
      </SnowdropContextProvider>
    );
    const view = render(tree());
    const seen = run.steps.map((o) => {
      act(() => {
        apply(stores, o);
      });
      // Some of what the probe lists is read, not watched.
      view.rerender(tree());
      return {
        ...(model as object),
        order: currentNavigationOrder(stores),
        rows: rows(),
        tiles: tiles(),
        panel: panel(),
        steps: ([1, -1] as const).map((d) => asking(stores, (s) => stepSidebar(s, d))),
        jumps: ([1, -1] as const).map((d) => asking(stores, (s) => jumpToUnread(s, d))),
      };
    });
    view.unmount();
    return seen;
  });
  vi.useRealTimers();
}, 60_000);
