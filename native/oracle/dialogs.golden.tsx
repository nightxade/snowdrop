// @vitest-environment happy-dom
/**
 * The dialogs about spaces, folders and categories, and the one that asks before blocking: what
 * they say at each step and what they do. The real dialogs on real stores.
 */
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, test, vi } from 'vitest';
import { openChatFollowsSpace } from '@/app/openChatFollowsSpace';
import type { Conversation, ConversationId } from '@/core/domain';
import { createStores, HOME, type SpacesData } from '@/core/stores';
import { BlockDialog } from '@/ui/features/conversation';
import {
  CategoryDialog,
  CreateSpaceDialog,
  DeleteSpaceDialog,
  EditFolderDialog,
  EditSpaceDialog,
} from '@/ui/features/spaces';
import { SnowdropContextProvider, type AppServices } from '@/ui/hooks';
import { golden, Random } from './golden';
import { apply, CHATS, maker, NOW, PEOPLE, type Op } from './sidebar-play';

afterEach(cleanup);

type Dialog =
  | { create: ConversationId[] }
  | { edit: string }
  | { delete: string }
  | { folder: string }
  | { category: [space: string, category: string | null] }
  | { block: [chat: ConversationId, unblock: boolean] };

/** A place in a list counts round again beyond its end. */
type Step =
  | { name: string }
  | { emoji: number }
  | { hue: number }
  | { query: string }
  | { tick: number }
  | { remove: number }
  | { op: Op }
  | 'confirm'
  | 'cancel';

interface Run {
  spaces: SpacesData;
  setup: Op[];
  dialog: Dialog;
  /** Whether blocking goes through. */
  works: boolean;
  steps: Step[];
}

function element(dialog: Dialog, onClose: () => void) {
  if ('create' in dialog)
    return <CreateSpaceDialog conversationIds={dialog.create} onClose={onClose} />;
  if ('edit' in dialog) return <EditSpaceDialog spaceId={dialog.edit} onClose={onClose} />;
  if ('delete' in dialog) return <DeleteSpaceDialog spaceId={dialog.delete} onClose={onClose} />;
  if ('folder' in dialog) return <EditFolderDialog folderId={dialog.folder} onClose={onClose} />;
  if ('category' in dialog) {
    const [space, category] = dialog.category;
    return <CategoryDialog spaceId={space} categoryId={category ?? undefined} onClose={onClose} />;
  }
  const [chat, unblock] = dialog.block;
  return <BlockDialog conversationId={chat} unblock={unblock} onClose={onClose} />;
}

const root = () => document.querySelector<HTMLElement>('[data-modal-dialog]');
const all = <E extends HTMLElement>(selector: string) => [
  ...(root()?.querySelectorAll<E>(selector) ?? []),
];
const text = (e: Element | null | undefined) => e?.textContent ?? null;
const nameField = () => all<HTMLInputElement>('input[maxlength]')[0];
const radio = (e: HTMLElement) => e.getAttribute('aria-label');
const chosen = (choices: HTMLElement[]) =>
  choices.find((e) =>
    e instanceof HTMLInputElement ? e.checked : e.getAttribute('aria-checked') === 'true',
  );
const emoji = () => all('button[role=radio]');
const hues = () => all<HTMLInputElement>('input[type=radio]');
const rows = () => all<HTMLInputElement>('input[type=checkbox]');
const chips = () => all('button[aria-label^="Remove "]');
const footer = () => all<HTMLButtonElement>('footer button');

/** What is on screen, or null once there is nothing. */
function look(): unknown {
  const dialog = root();
  if (!dialog) return null;
  const described = dialog.getAttribute('aria-describedby');
  const list = (section: HTMLElement) => [
    section.getAttribute('aria-label'),
    text(section.querySelector(':scope > p')),
    [...section.querySelectorAll('li')].map((li) => {
      const box = li.querySelector('input');
      if (!box) return text(li);
      return [box.checked, ...[...li.querySelectorAll('label > span:last-child > span')].map(text)];
    }),
  ];
  const [current, hue] = [emoji(), hues()].map((choices) => {
    const one = chosen(choices);
    return one ? radio(one) : null;
  });
  return {
    role: dialog.getAttribute('role'),
    title: text(dialog.querySelector('h2')),
    description: described ? text(document.getElementById(described)) : null,
    name: nameField()?.value ?? null,
    emoji: current,
    hue,
    counted: text(dialog.querySelector('[aria-live]')),
    chips: chips().map(radio),
    lists: all('section').map(list),
    buttons: footer().map((b) => [text(b), b.disabled]),
    error: text(dialog.querySelector('[role=alert]')),
    focus: radioOrText(document.activeElement),
  };
}

function radioOrText(focus: Element | null): string | null {
  if (!focus || focus === document.body) return null;
  return focus.tagName === 'BUTTON' ? text(focus) : focus.tagName.toLowerCase();
}

function at<T>(items: T[], n: number): T | undefined {
  return items[n % items.length];
}

async function take(step: Step, stores: ReturnType<typeof createStores>) {
  await act(async () => {
    if (step === 'confirm') footer().at(-1)?.click();
    else if (step === 'cancel') footer()[0]?.click();
    else if ('name' in step) {
      const field = nameField();
      if (field) fireEvent.change(field, { target: { value: step.name } });
    } else if ('query' in step) {
      const field = root()?.querySelector('input[type=search]');
      if (field) fireEvent.change(field, { target: { value: step.query } });
    } else if ('emoji' in step) at(emoji(), step.emoji)?.click();
    else if ('hue' in step) at(hues(), step.hue)?.click();
    else if ('tick' in step) at(rows(), step.tick)?.click();
    else if ('remove' in step) at(chips(), step.remove)?.click();
    else apply(stores, step.op);
    await Promise.resolve();
    await Promise.resolve();
  });
}

test('dialogs', async () => {
  vi.useFakeTimers({ now: NOW, toFake: ['Date'] });
  const random = new Random(97);
  const make = maker(random);
  const conversation = (id: ConversationId): Conversation => ({
    ...make.conversation(id),
    ...(id.startsWith('group:') && random.chance(0.4) ? { adminIds: ['me'] } : {}),
  });
  const run = (n: number): Run => {
    let spaces = make.spaces();
    const fits = () =>
      n % 8 === 3
        ? spaces.rail.some((e) => e.type === 'folder')
        : Object.keys(spaces.spaces).length > 0;
    while (!fits()) spaces = make.spaces();
    const some = CHATS.filter(() => random.chance(0.8));
    const space = random.pick(Object.values(spaces.spaces));
    const folder = spaces.rail.find((e) => e.type === 'folder');
    const dialogs: (() => Dialog)[] = [
      () => ({ create: CHATS.filter(() => random.chance(0.2)) }),
      () => ({ edit: space.id }),
      () => ({ delete: space.id }),
      () => ({ folder: folder?.type === 'folder' && random.chance(0.9) ? folder.id : 'gone' }),
      () => ({
        category: [space.id, random.chance(0.5) ? random.pick(space.categories).id : null],
      }),
      () => ({ block: [random.pick(CHATS), random.chance(0.3)] }),
      () => ({ create: [] }),
      () => ({ edit: space.id }),
    ];
    const steps: (() => Step)[] = [
      () => ({ name: random.pick(['Garden', '  Two  words ', ' ', '']) }),
      () => ({ emoji: random.int(0, 11) }),
      () => ({ hue: random.int(0, 12) }),
      () => ({ query: random.pick(['a', 'e', 'we', 'zzz', ' ', '']) }),
      () => ({ tick: random.int(0, 15) }),
      () => ({ tick: random.int(0, 15) }),
      () => ({ tick: random.int(0, 15) }),
      () => ({ remove: random.int(0, 5) }),
      () => ({ op: make.step() }),
    ];
    return {
      spaces,
      setup: [
        { op: 'contacts', contacts: PEOPLE.filter(() => random.chance(0.8)).map(make.contact) },
        { op: 'chats', chats: some.map(conversation) },
        { op: 'place', space: random.pick([HOME, ...Object.keys(spaces.spaces)]) },
        ...random.list(0, 5, make.step),
      ],
      dialog: (at(dialogs, n) ?? random.pick(dialogs))(),
      works: random.chance(0.6),
      steps: [
        ...random.list(0, 8, () => random.pick(steps)()),
        ...(random.chance(0.6) ? [{ name: random.pick(['Garden', ' Late nights']) }] : []),
        ...(random.chance(0.8) ? (['confirm'] as const) : (['cancel'] as const)),
      ],
    };
  };
  const runs = Array.from({ length: 120 }, (_, n) => run(n));
  const outputs = new Map<Run, unknown>();
  for (const run of runs) outputs.set(run, await play(run));
  golden('view', 'dialogs', runs, (run) => outputs.get(run));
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
  const asked: unknown[] = [];
  const ask = (what: string) => (chat: ConversationId) => {
    asked.push([what, chat]);
    return Promise.resolve(run.works);
  };
  const app = {
    stores,
    requests: { canBlock: true, block: ask('block'), unblock: ask('unblock') },
    // No pictures.
    backend: { capabilities: { features: new Set(), subscribe: () => () => undefined } },
  } as unknown as AppServices;
  for (const op of run.setup) apply(stores, op);
  let closed = false;
  const tree = () => (
    <SnowdropContextProvider value={app}>
      {closed ? null : element(run.dialog, () => (closed = true))}
    </SnowdropContextProvider>
  );
  const view = render(tree());
  const seen: unknown[] = [];
  for (const step of [null, ...run.steps]) {
    if (step) await take(step, stores);
    view.rerender(tree());
    const ui = stores.ui.getState();
    const { spaces, rail } = stores.spaces.getState();
    seen.push({
      closed,
      look: look(),
      asked: asked.splice(0),
      spaces: Object.values(spaces),
      rail,
      place: ui.selectedSpace,
      open: ui.selectedConversationBySpace,
    });
  }
  view.unmount();
  cleanup();
  vi.restoreAllMocks();
  return seen;
}
