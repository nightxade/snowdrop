// @vitest-environment happy-dom
/**
 * The emoji there are, for the native app's own picker, and what the one here shows of them: for
 * a search and a skin tone, and as the keys go through them.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { act, cleanup, fireEvent, render } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { EmojiPickerPanel } from '@/ui/primitives/EmojiPickerPanel';
import { golden, Random } from './golden';

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
afterEach(cleanup);

const DATA = resolve('node_modules/emojibase-data/en');
const read = (file: string) => readFileSync(resolve(DATA, file), 'utf8');

interface Entry {
  emoji: string;
  label: string;
  group?: number;
  subgroup?: number;
  version: number;
  tags?: string[];
  skins?: { emoji: string; tone: number | number[] }[];
}

interface Messages {
  groups: { key: string; message: string; order: number }[];
  subgroups: { key: string; order: number }[];
}

const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

test('the emoji there are', () => {
  const messages = JSON.parse(read('messages.json')) as Messages;
  const entries = JSON.parse(read('data.json')) as Entry[];
  // As frimousse has it: only the first of the two kinds of flag needs flags to be drawn.
  const flags = messages.subgroups.find((s) =>
    ['country-flag', 'subdivision-flag'].includes(s.key),
  );
  const lines: string[] = [];
  for (const group of messages.groups) {
    if (group.key === 'component') continue;
    lines.push(`# ${capital(group.message)}`);
    for (const entry of entries.filter((e) => e.group === group.order)) {
      const skins = entry.skins?.filter((s) => typeof s.tone === 'number') ?? [];
      skins.sort((a, b) => (a.tone as number) - (b.tone as number));
      expect([0, 5]).toContain(skins.length);
      const parts = [
        entry.emoji,
        `${entry.version}${entry.subgroup === flags?.order ? 'f' : ''}`,
        capital(entry.label),
        (entry.tags ?? []).join('|'),
        skins.map((s) => s.emoji).join(' '),
      ];
      expect(parts.join('').includes('\t')).toBe(false);
      expect((entry.tags ?? []).join('').includes('|')).toBe(false);
      lines.push(parts.join('\t').trimEnd());
    }
  }
  writeFileSync(resolve('native/crates/view/src/emoji/list.tsv'), `${lines.join('\n')}\n`);
});

/** A key by its name, what is typed into the search in place of what was there, or the next tone. */
type Step = { key: string } | { search: string } | 'tone' | 'look';

const ARROWS = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'];
const SEARCHES = ['heart', 'HAND ', 'cat', 'flag', 'wave', 'x', ' ', 'zzz', 'face with', 'é', 'e'];

test('the picker', async () => {
  vi.stubGlobal('fetch', (url: string) =>
    Promise.resolve(
      new Response(read(url.endsWith('messages.json') ? 'messages.json' : 'data.json')),
    ),
  );
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe = () => undefined;
      unobserve = () => undefined;
      disconnect = () => undefined;
    },
  );
  // What is found is there at once.
  vi.stubGlobal('requestIdleCallback', (found: () => void) => {
    found();
    return 0;
  });
  // All of it is in view.
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(function (
    this: HTMLElement,
  ) {
    return this.hasAttribute('frimousse-viewport') ? 1_000_000 : 36;
  });
  const random = new Random(103);
  const step = (): Step => {
    if (random.chance(0.12)) return { search: random.pick([...SEARCHES, '']) };
    if (random.chance(0.06)) return 'tone';
    return { key: random.chance(0.06) ? 'Enter' : random.pick(ARROWS) };
  };
  const runs: Step[][] = [
    ['look'],
    ['tone', 'tone', 'look'],
    ...SEARCHES.map((search): Step[] => [{ search }, 'look']),
    [{ search: 'hand' }, 'tone', 'look'],
    ...Array.from({ length: 24 }, (): Step[] => [
      { search: random.pick(SEARCHES) },
      ...random.list(5, 40, step),
    ]),
  ];
  const picked: string[] = [];
  const answers = new Map<Step[], unknown>();
  for (const run of runs) {
    picked.length = 0;
    const { container, unmount } = render(
      <EmojiPickerPanel
        onSelect={(emoji) => {
          picked.push(emoji);
        }}
      />,
    );
    await vi.waitFor(() => {
      expect(container.querySelector('[role=row]')).not.toBeNull();
    });
    const search = container.querySelector('input') as HTMLInputElement;
    const tone = container.querySelector('[frimousse-skin-tone-selector]') as HTMLButtonElement;
    act(() => {
      search.focus();
    });
    const text = (e: Element | null) => e?.textContent ?? '';
    const active = () =>
      text(container.querySelector('[aria-hidden]:last-child > span:last-child'));
    const answer: unknown[] = [];
    for (const step of run) {
      await act(async () => {
        if (step === 'tone') tone.click();
        else if (typeof step === 'object' && 'search' in step)
          fireEvent.change(search, { target: { value: step.search } });
        else if (typeof step === 'object') fireEvent.keyDown(search, { key: step.key });
        await Promise.resolve();
      });
      if (step !== 'look') {
        answer.push(active());
        continue;
      }
      const status = text(container.querySelector('[frimousse-empty]'));
      const measuring = '[frimousse-row-sizer]';
      const rows = [...container.querySelectorAll('[frimousse-list] [role=row]')];
      const headers = [...container.querySelectorAll('[frimousse-category-header]')];
      answer.push({
        status,
        tone: [text(tone), tone.getAttribute('aria-label')],
        categories: headers.map(text).filter((label) => label !== 'Category'),
        rows: rows.filter((r) => !r.closest(measuring)).map((r) => [...r.children].map(text)),
      });
    }
    answers.set(run, { shown: answer, picked: [...picked] });
    unmount();
  }
  golden('view', 'emoji', runs, (run) => answers.get(run));
  vi.unstubAllGlobals();
}, 120_000);
