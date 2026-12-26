// @vitest-environment happy-dom
/**
 * The menus of chats, spaces, folders and categories, and what choosing from them does: the real
 * hooks on real stores. Only what leaves the stores is stood in for.
 */
import { cleanup, render } from '@testing-library/react';
import { isValidElement, type ReactNode } from 'react';
import { afterEach, test, vi } from 'vitest';
import { openChatFollowsSpace } from '@/app/openChatFollowsSpace';
import type { Conversation, ConversationId } from '@/core/domain';
import { createStores, HOME, type SpacesData, type Stores } from '@/core/stores';
import { useConversationMenu } from '@/ui/features/conversation';
import { useCategoryMenu } from '@/ui/features/sidebar/CategoryHeaderMenu';
import { useFolderMenu, useSpaceMenu } from '@/ui/features/spaces';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { tidyMenu, type MenuEntry } from '@/ui/primitives/menuModel';
import { golden, Random } from './golden';
import { apply, CHATS, maker, NOW, PEOPLE, type Op } from './sidebar-play';

afterEach(cleanup);

/** Whose menu, and which entry at each level, counted as shown. A number beyond wraps around. */
interface Pick {
  owner: number;
  path: number[];
}
interface Run {
  spaces: SpacesData;
  /** What the connection can do. */
  timers: boolean;
  blocking: boolean;
  setup: Op[];
  steps: ({ pick: Pick } | 'undo' | { op: Op })[];
}

const icon = (node: ReactNode): string | null => {
  if (!isValidElement(node)) return null;
  const type = node.type as { displayName?: string };
  return type.displayName ?? '?';
};

/** [label, icon, flags, entries]; a line between entries is null. */
function written(entry: MenuEntry): unknown {
  if (entry.kind === 'separator') return null;
  if (entry.kind === 'label') throw new Error('no menu here has a heading');
  const flags = [
    ...(entry.kind === 'item' && entry.danger ? ['danger'] : []),
    ...(entry.kind !== 'check' && entry.disabled ? ['disabled'] : []),
    ...(entry.kind === 'check' ? [entry.checked ? 'on' : 'off'] : []),
  ];
  return [
    entry.label,
    icon(entry.icon),
    flags.join(' '),
    entry.kind === 'submenu' ? entry.items.map(written) : null,
  ];
}

type Menus = [owner: string, entries: MenuEntry[]][];

function Probe({ stores, tell }: { stores: Stores; tell: (menus: Menus) => void }) {
  const menus: Menus = [];
  const { spaces, rail } = stores.spaces.getState();
  const add = (owner: string, entries: MenuEntry[]) => menus.push([owner, tidyMenu(entries)]);
  /* eslint-disable react-hooks/rules-of-hooks -- it is rendered anew each time */
  for (const id of Object.keys(stores.conversations.getState().byId))
    add(id, useConversationMenu(id as ConversationId)());
  for (const space of Object.values(spaces)) {
    add(space.id, useSpaceMenu(space.id)());
    for (const c of space.categories) add(c.id, useCategoryMenu(space.id, c.id)());
  }
  for (const e of rail) if (e.type === 'folder') add(e.id, useFolderMenu(e.id)());
  /* eslint-enable react-hooks/rules-of-hooks */
  tell(menus);
  return null;
}

function choose(menus: Menus, { owner, path }: Pick): string | null {
  let [name, entries] = menus[owner % menus.length] as Menus[number];
  for (const at of path) {
    const real = entries.filter((e) => e.kind !== 'separator');
    const entry = real[at % real.length];
    if (!entry || entry.kind === 'label') return null;
    name += ` > ${entry.label}`;
    if (entry.kind !== 'check' && entry.disabled) return null;
    if (entry.kind === 'submenu') {
      entries = entry.items;
      continue;
    }
    entry.onSelect();
    return name;
  }
  return null;
}

test('menus', async () => {
  vi.useFakeTimers({ now: NOW, toFake: ['Date'] });
  const random = new Random(83);
  const make = maker(random);
  const conversation = (id: ConversationId): Conversation => ({
    ...make.conversation(id),
    expireTimerSec: random.pick([0, 0, 30, 3600, 77]),
    ...(id.startsWith('group:')
      ? {
          ...(random.chance(0.2) ? { left: true } : {}),
          ...(random.chance(0.5) ? { adminIds: ['me'] } : {}),
          ...(random.chance(0.5)
            ? {
                permissions: {
                  addMember: 'every-member' as const,
                  editDetails: random.pick(['every-member', 'only-admins'] as const),
                  sendMessages: 'every-member' as const,
                },
              }
            : {}),
        }
      : {}),
  });
  const runs = Array.from({ length: 60 }, (): Run => {
    const spaces = make.spaces();
    const some = CHATS.filter(() => random.chance(0.7));
    return {
      spaces,
      timers: random.chance(0.8),
      blocking: random.chance(0.8),
      setup: [
        { op: 'contacts', contacts: PEOPLE.filter(() => random.chance(0.8)).map(make.contact) },
        { op: 'chats', chats: [...some, 'dm:me' as ConversationId].map(conversation) },
        ...some
          .filter(() => random.chance(0.3))
          .map((chat) => ({ op: 'unread', chat, count: 2, mentions: random.int(0, 1) })),
        { op: 'place', space: random.pick([HOME, ...Object.keys(spaces.spaces)]) },
        ...random.list(2, 8, make.step),
      ],
      steps: random.list(8, 14, () => {
        if (random.chance(0.15)) return 'undo';
        if (random.chance(0.15)) return { op: make.step() };
        const path = [random.int(0, 59), random.int(0, 59)];
        return { pick: { owner: random.int(0, 59), path } };
      }),
    };
  });
  const outputs = new Map<Run, unknown>();
  for (const run of runs) outputs.set(run, await play(run));
  golden('view', 'menus', runs, (run) => outputs.get(run));
  vi.useRealTimers();
}, 60_000);

async function play(run: Run) {
  const stores = createStores({ spaces: run.spaces });
  // As the app wires them.
  openChatFollowsSpace(stores);
  let made = 0;
  vi.spyOn(crypto, 'randomUUID').mockImplementation(
    () => `made-${(made += 1)}` as `${string}-${string}-${string}-${string}-${string}`,
  );
  const session = stores.session.getState();
  session.setSelf({ id: 'me', name: 'Sam Park', color: 'var(--snowdrop-avatar-3)' });
  session.setLink('online');
  session.markSynced();
  let asked: unknown[] = [];
  vi.stubGlobal('requestAnimationFrame', (run: () => void) => {
    run();
    return 0;
  });
  vi.stubGlobal('navigator', {
    clipboard: {
      writeText: (text: string) => {
        asked.push(['copy', text]);
        return Promise.resolve();
      },
    },
  });
  const app = {
    stores,
    registries: {
      menus: { conversation: { list: () => [] }, space: { list: () => [] } },
    },
    requests: { canBlock: run.blocking },
    send: {
      capabilities: { updateConversation: run.timers },
      updateConversation: (id: ConversationId, patch: { expireTimerSec: number }) => {
        asked.push(['timer', id, patch.expireTimerSec]);
        return Promise.resolve(true);
      },
    },
    sync: {
      // As it does for a chat with nothing stored; what it does otherwise is tested by itself.
      markConversationRead: (id: ConversationId) => {
        stores.local.getState().setMarkedUnread(id, false);
        stores.conversations.getState().setUnread(id, { count: 0, mentions: 0 });
        return Promise.resolve();
      },
    },
  } as unknown as AppServices;
  const menus = () => {
    let found: Menus = [];
    const probe = <Probe stores={stores} tell={(m) => (found = m)} />;
    render(<SnowdropContextProvider value={app}>{probe}</SnowdropContextProvider>).unmount();
    return found;
  };
  for (const op of run.setup) apply(stores, op);
  /** Only what changed is written down. */
  const before = new Map<string, string>();
  const isNew = (what: string, now: unknown): boolean => {
    const text = JSON.stringify(now);
    if (before.get(what) === text) return false;
    before.set(what, text);
    return true;
  };
  const seen: unknown[] = [];
  for (const step of [null, ...run.steps]) {
    asked = [];
    let did: string | null = null;
    if (step === 'undo') {
      const toast = stores.ui.getState().toasts.findLast((t) => t.action);
      toast?.action?.run();
      if (toast) stores.ui.getState().dismissToast(toast.id);
    } else if (step && 'pick' in step) did = choose(menus(), step.pick);
    else if (step && 'op' in step) apply(stores, step.op);
    await Promise.resolve();
    await Promise.resolve();
    const ui = stores.ui.getState();
    const { spaces, rail } = stores.spaces.getState();
    seen.push({
      did,
      asked,
      menus: menus()
        .map(([owner, entries]) => [owner, entries.map(written)] as const)
        .filter(([owner, entries]) => isNew(owner, entries)),
      chats: stores.local.getState().conversations,
      spaces: Object.values(spaces),
      rail,
      place: ui.selectedSpace,
      open: ui.selectedConversationBySpace,
      modal: ui.modal ?? null,
      toasts: ui.toasts.map((t) => [t.kind, t.message, t.action?.label ?? null]),
    });
    ui.closeModal();
  }
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  return seen;
}
