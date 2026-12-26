// @vitest-environment happy-dom
/**
 * What the rail and the sidebar show, while the stores under them change: the real components and
 * hooks, on real stores and nothing else of the app.
 */
import { act, cleanup, render } from '@testing-library/react';
import { afterEach, test, vi } from 'vitest';
import type { ConversationId } from '@/core/domain';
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
import { apply, CHATS, maker, NOW, PEOPLE, type Op } from './sidebar-play';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
afterEach(cleanup);

interface Run {
  spaces: SpacesData;
  split: boolean;
  ready: boolean;
  /** Each is one update, seen before the next. */
  steps: Op[];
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
