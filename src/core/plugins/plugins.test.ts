import { describe, expect, it, vi } from 'vitest';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import { createStores, type Stores } from '@/core/stores';
import type { OutgoingDraft } from '@/core/services';
import {
  cleanUrl,
  keywordAlertsPlugin,
  keywordSpans,
  matchKeyword,
  slashBasicsPlugin,
  stripTrackingParams,
} from './builtin';
import { clearUrlsPlugin } from './builtin/clearUrls';
import { parseSlash, Registries } from './registries';
import { PluginRuntime } from './runtime';
import { coerceSetting, defineSettings, resolveSettings } from './settings';
import { defineExtension, type PluginDefinition, type PluginHost } from './types';

// Typing guards are still a plugin capability; Silent Typing itself became a
// Privacy setting (behaviour.sendTypingIndicators) in the P4 review.
const silentTypingPlugin = defineExtension({
  id: 'silent-typing',
  name: 'Silent Typing',
  description: 'Test plugin: suppresses typing indicators.',
  authors: ['test'],
  start(ctx) {
    ctx.send.addTypingGuard(() => false);
  },
});

const conv = conversationIdFor('c');
const draft = (text: string): OutgoingDraft => ({
  conversationId: conv,
  text,
  mentionIds: [],
  attachments: [],
});

function setup(
  plugins: readonly PluginDefinition[],
  stores: Stores = createStores(),
  options: { safeMode?: boolean } = {},
) {
  const onError = vi.fn();
  const toast = vi.fn();
  const messageListeners = new Set<
    (m: ReturnType<typeof makeMessage>, arrival: { live: boolean }) => void
  >();
  const host: PluginHost = {
    stores,
    toast,
    onError,
    backend: {
      kind: 'mock',
      status: () => 'online',
      sendText: vi.fn(() => Promise.resolve()),
      onMessage: (fn) => {
        messageListeners.add(fn);
        return () => messageListeners.delete(fn);
      },
    },
  };
  const registries = new Registries(onError);
  const runtime = new PluginRuntime(host, registries, plugins, options);
  const emitMessage = (m: ReturnType<typeof makeMessage>, live = true) => {
    for (const fn of messageListeners) fn(m, { live });
  };
  return { runtime, registries, stores, onError, toast, emitMessage, messageListeners };
}

describe('settings schema', () => {
  const schema = defineSettings({
    flag: { type: 'boolean', label: 'Flag', default: true },
    name: { type: 'string', label: 'Name', default: 'x', maxLength: 3 },
    count: { type: 'number', label: 'Count', default: 2, min: 0, max: 10 },
    mode: {
      type: 'select',
      label: 'Mode',
      default: 'a',
      options: [
        { value: 'a', label: 'A' },
        { value: 'b', label: 'B' },
      ],
    },
  });

  it('coerces untrusted stored values', () => {
    expect(resolveSettings(schema, { flag: 'yes', name: 'abcdef', count: 99, mode: 'z' })).toEqual({
      flag: true,
      name: 'abc',
      count: 10,
      mode: 'a',
    });
    expect(coerceSetting(schema.count, Number.NaN)).toBe(2);
    expect(coerceSetting(schema.mode, 'b')).toBe('b');
  });
});

describe('PluginRuntime lifecycle', () => {
  it('starts enabled plugins and disposes every registration on stop', async () => {
    const stop = vi.fn();
    const cleanup = vi.fn();
    const plugin = defineExtension({
      id: 'p',
      name: 'P',
      description: '',
      authors: [],
      enabledByDefault: true,
      start(ctx) {
        ctx.commands.register({ id: 'p.cmd', title: 'Cmd', run: () => undefined });
        ctx.slash.register({ name: 'Hello', description: '', execute: () => ({ type: 'done' }) });
        ctx.send.addTransform((d) => d);
        ctx.send.addTypingGuard(() => true);
        ctx.messages.addAccessory('a', () => null);
        ctx.messages.addDecoration('d', () => null);
        ctx.messages.addHoverAction({
          id: 'h',
          label: 'H',
          icon: () => null,
          onClick: () => undefined,
        });
        ctx.menus.add('message', { id: 'm', label: 'M', onSelect: () => undefined });
        ctx.headerBar.addButton({
          id: 'b',
          label: 'B',
          icon: () => null,
          onClick: () => undefined,
        });
        ctx.settingsPanels.add({ id: 's', title: 'S', component: () => null });
        ctx.styles.inject('.x { color: red }');
        ctx.onDispose(cleanup);
      },
      stop,
    });
    const { runtime, registries } = setup([plugin]);
    await runtime.startAll();
    expect(runtime.get('p')?.status).toBe('running');
    expect(registries.commands.get('p.cmd')?.owner).toBe('p');
    expect(registries.findSlash('hello')?.owner).toBe('p');
    expect(registries.combinedCss()).toContain('color: red');
    expect(registries.menus.message.list()).toHaveLength(1);

    await runtime.setEnabled('p', false);
    expect(stop).toHaveBeenCalledOnce();
    expect(cleanup).toHaveBeenCalledOnce();
    expect(runtime.get('p')?.status).toBe('stopped');
    const lists = [
      registries.commands.all(),
      registries.slash.list(),
      registries.sendTransforms.list(),
      registries.typingGuards.list(),
      registries.messageAccessories.list(),
      registries.messageDecorations.list(),
      registries.hoverActions.list(),
      registries.menus.message.list(),
      registries.headerButtons.list(),
      registries.settingsPanels.list(),
      registries.styles.list(),
    ];
    for (const list of lists) expect(list).toHaveLength(0);
  });

  it('isolates a plugin that throws during start and undoes its partial registrations', async () => {
    const good = defineExtension({
      id: 'good',
      name: 'Good',
      description: '',
      authors: [],
      enabledByDefault: true,
      start(ctx) {
        ctx.commands.register({ id: 'good.cmd', title: 'Good', run: () => undefined });
      },
    });
    const bad = defineExtension({
      id: 'bad',
      name: 'Bad',
      description: '',
      authors: [],
      enabledByDefault: true,
      start(ctx) {
        ctx.commands.register({ id: 'bad.cmd', title: 'Bad', run: () => undefined });
        throw new Error('kaboom');
      },
    });
    const asyncBad = defineExtension({
      id: 'async-bad',
      name: 'Async bad',
      description: '',
      authors: [],
      enabledByDefault: true,
      async start() {
        await Promise.resolve();
        throw new Error('later');
      },
    });
    const { runtime, registries, onError } = setup([bad, good, asyncBad]);
    await runtime.startAll();
    expect(runtime.get('good')?.status).toBe('running');
    expect(runtime.get('bad')?.status).toBe('failed');
    expect(runtime.get('bad')?.error).toBeInstanceOf(Error);
    expect(runtime.get('async-bad')?.status).toBe('failed');
    expect(registries.commands.get('bad.cmd')).toBeUndefined();
    expect(registries.commands.get('good.cmd')).toBeDefined();
    expect(onError).toHaveBeenCalledWith(expect.any(Error), 'bad', 'start');
  });

  it('still disposes when stop() throws', async () => {
    const plugin = defineExtension({
      id: 'p',
      name: 'P',
      description: '',
      authors: [],
      enabledByDefault: true,
      start(ctx) {
        ctx.styles.inject('a{}');
      },
      stop() {
        throw new Error('nope');
      },
    });
    const { runtime, registries, onError } = setup([plugin]);
    await runtime.startAll();
    await runtime.stop('p');
    expect(registries.styles.list()).toHaveLength(0);
    expect(onError).toHaveBeenCalledWith(expect.any(Error), 'p', 'stop');
  });

  it('persists enable state and follows external settings changes', async () => {
    const start = vi.fn();
    const plugin = defineExtension({ id: 'p', name: 'P', description: '', authors: [], start });
    const { runtime, stores } = setup([plugin]);
    await runtime.startAll();
    expect(runtime.isEnabled('p')).toBe(false);
    await runtime.setEnabled('p', true);
    expect(stores.settings.getState().plugins.p?.enabled).toBe(true);
    expect(start).toHaveBeenCalledOnce();

    stores.settings.getState().reset();
    await vi.waitFor(() => {
      expect(runtime.get('p')?.status).toBe('stopped');
    });
    await runtime.stopAll();
  });

  it('(H) does not restart a failed plugin when another plugin’s settings change', async () => {
    const start = vi.fn(() => {
      throw new Error('boom');
    });
    const bad = defineExtension({
      id: 'bad',
      name: 'Bad',
      description: '',
      authors: [],
      enabledByDefault: true,
      start,
    });
    const other = defineExtension({
      id: 'other',
      name: 'O',
      description: '',
      authors: [],
      enabledByDefault: true,
      start: () => undefined,
    });
    const { runtime, stores } = setup([bad, other]);
    await runtime.startAll();
    for (let i = 0; i < 3; i++) {
      stores.settings.getState().setPluginSetting('other', 'x', i);
      await Promise.resolve();
    }
    expect(start).toHaveBeenCalledOnce();
  });

  it('never disables required plugins', async () => {
    const plugin = defineExtension({
      id: 'core',
      name: 'Core',
      description: '',
      authors: [],
      required: true,
      start: vi.fn(),
    });
    const { runtime } = setup([plugin]);
    await runtime.startAll();
    await runtime.setEnabled('core', false);
    expect(runtime.get('core')?.status).toBe('running');
  });

  it('serialises rapid toggles', async () => {
    let running = 0;
    let maxRunning = 0;
    const plugin = defineExtension({
      id: 'p',
      name: 'P',
      description: '',
      authors: [],
      async start(ctx) {
        running++;
        maxRunning = Math.max(maxRunning, running);
        ctx.onDispose(() => running--);
        await Promise.resolve();
      },
    });
    const { runtime } = setup([plugin]);
    await Promise.all([
      runtime.start('p'),
      runtime.start('p'),
      runtime.stop('p'),
      runtime.start('p'),
    ]);
    expect(maxRunning).toBe(1);
    expect(runtime.get('p')?.status).toBe('running');
  });

  it('exposes typed settings to the plugin and notifies on change', async () => {
    const seen: number[] = [];
    const plugin = defineExtension({
      id: 'p',
      name: 'P',
      description: '',
      authors: [],
      enabledByDefault: true,
      settings: defineSettings({
        level: { type: 'number', label: 'Level', default: 1, min: 0, max: 5 },
      }),
      start(ctx) {
        seen.push(ctx.settings.get('level'));
        ctx.settings.subscribe((v) => seen.push(v.level));
        ctx.settings.set('level', 42);
      },
    });
    const { runtime, stores } = setup([plugin]);
    await runtime.startAll();
    expect(seen).toEqual([1, 5]);
    expect(stores.settings.getState().plugins.p?.settings.level).toBe(5);
  });

  it('notifies subscribers with a stable snapshot', async () => {
    const plugin = defineExtension({
      id: 'p',
      name: 'P',
      description: '',
      authors: [],
      enabledByDefault: true,
      start: () => undefined,
    });
    const { runtime } = setup([plugin]);
    const snapshot = runtime.list();
    expect(runtime.list()).toBe(snapshot);
    const fn = vi.fn();
    runtime.subscribe(fn);
    await runtime.startAll();
    expect(fn).toHaveBeenCalled();
    expect(runtime.list()).not.toBe(snapshot);
  });

  it('rejects duplicate plugin ids and duplicate slash names', async () => {
    const a = defineExtension({
      id: 'a',
      name: 'A',
      description: '',
      authors: [],
      start: () => undefined,
    });
    expect(() => setup([a, a])).toThrow(/Duplicate/u);
    const s1 = defineExtension({
      id: 's1',
      name: 'S1',
      description: '',
      authors: [],
      enabledByDefault: true,
      start: (ctx) =>
        void ctx.slash.register({ name: 'x', description: '', execute: () => ({ type: 'done' }) }),
    });
    const s2 = defineExtension({
      id: 's2',
      name: 'S2',
      description: '',
      authors: [],
      enabledByDefault: true,
      start: (ctx) =>
        void ctx.slash.register({ name: 'X', description: '', execute: () => ({ type: 'done' }) }),
    });
    const { runtime } = setup([s1, s2]);
    await runtime.startAll();
    expect([runtime.get('s1')?.status, runtime.get('s2')?.status].sort()).toEqual([
      'failed',
      'running',
    ]);
  });
});

describe('Registries pipeline', () => {
  it('skips transforms that return malformed drafts or redirect the conversation', async () => {
    const onError = vi.fn<(error: unknown, owner: string, where: string) => void>();
    const r = new Registries(onError);
    r.sendTransforms.add({ owner: 'null', transform: () => null as unknown as OutgoingDraft });
    r.sendTransforms.add({
      owner: 'redirect',
      transform: (d) => ({ ...d, conversationId: conversationIdFor('elsewhere') }),
    });
    r.sendTransforms.add({
      owner: 'badtext',
      transform: (d) => ({ ...d, text: 42 as unknown as string }),
    });
    r.sendTransforms.add({ owner: 'ok', transform: (d) => ({ ...d, text: `${d.text}!` }) });
    const out = await r.transform(draft('x'));
    expect(out).toEqual(draft('x!'));
    expect(onError.mock.calls.map((c) => c[1])).toEqual(['null', 'redirect', 'badtext']);
  });

  it('runs transforms in order and skips a throwing one', async () => {
    const onError = vi.fn();
    const r = new Registries(onError);
    r.sendTransforms.add({ owner: 'a', transform: (d) => ({ ...d, text: `${d.text}1` }) });
    r.sendTransforms.add({
      owner: 'b',
      transform: () => {
        throw new Error('x');
      },
    });
    r.sendTransforms.add({
      owner: 'c',
      transform: (d) => Promise.resolve({ ...d, text: `${d.text}3` }),
    });
    expect((await r.transform(draft('x'))).text).toBe('x13');
    expect(onError).toHaveBeenCalledWith(expect.any(Error), 'b', 'send transform');
  });

  it('skips a transform that never settles, reports it once, and lets the send go on', async () => {
    const onError = vi.fn<(error: unknown, owner: string, where: string) => void>();
    const r = new Registries(onError, undefined, { hookTimeoutMs: 20 });
    r.sendTransforms.add({
      owner: 'hung',
      transform: () => new Promise<OutgoingDraft>(() => undefined),
    });
    r.sendTransforms.add({ owner: 'ok', transform: (d) => ({ ...d, text: `${d.text}!` }) });
    const settled = await Promise.race([
      r.transform(draft('x')),
      new Promise<null>((resolve) =>
        setTimeout(() => {
          resolve(null);
        }, 500),
      ),
    ]);
    expect(settled).toEqual(draft('x!'));
    await r.transform(draft('y'));
    expect(onError).toHaveBeenCalledOnce();
    expect(onError).toHaveBeenCalledWith(expect.any(Error), 'hung', 'send transform');
  });

  it('combines typing guards, treating a throwing guard as permissive', () => {
    const r = new Registries(vi.fn());
    expect(r.allowsTyping(conv)).toBe(true);
    r.typingGuards.add({
      owner: 'a',
      guard: () => {
        throw new Error('x');
      },
    });
    expect(r.allowsTyping(conv)).toBe(true);
    r.typingGuards.add({ owner: 'b', guard: () => false });
    expect(r.allowsTyping(conv)).toBe(false);
  });

  it('parses slash invocations', () => {
    expect(parseSlash('/shrug hello there')).toEqual({ name: 'shrug', args: 'hello there' });
    expect(parseSlash('/ME')).toEqual({ name: 'me', args: '' });
    expect(parseSlash('not /a command')).toBeNull();
    expect(parseSlash('/')).toBeNull();
  });
});

describe('built-in plugins', () => {
  it('Clear URLs strips tracking params and keeps everything else', () => {
    expect(cleanUrl('https://example.com/a?utm_source=x&id=5&fbclid=abc')).toBe(
      'https://example.com/a?id=5',
    );
    expect(cleanUrl('https://example.com/?utm_medium=a')).toBe('https://example.com/');
    expect(cleanUrl('https://example.com/p?keep=1&ref=me', ['ref'])).toBe(
      'https://example.com/p?keep=1',
    );
    expect(cleanUrl('not a url')).toBe('not a url');
    expect(
      stripTrackingParams(
        'see (https://en.wikipedia.org/wiki/Foo_(bar)?utm_x=1). And https://x.io/?si=abc!',
      ),
    ).toBe('see (https://en.wikipedia.org/wiki/Foo_(bar)). And https://x.io/!');
    expect(stripTrackingParams('https://en.wikipedia.org/wiki/Foo_(bar)')).toBe(
      'https://en.wikipedia.org/wiki/Foo_(bar)',
    );
  });

  it('Clear URLs touches only the tracking parameters, and not URLs in code', () => {
    // No added slash, no re-encoding of what stays, the fragment kept.
    expect(cleanUrl('https://example.com?utm_source=x&q=a%20b+c&r=%7e#top')).toBe(
      'https://example.com?q=a%20b+c&r=%7e#top',
    );
    expect(cleanUrl('https://example.com?fbclid=1#top')).toBe('https://example.com#top');
    expect(cleanUrl('https://example.com/a?b=1&&c')).toBe('https://example.com/a?b=1&&c');
    expect(cleanUrl('https://example.com/a?')).toBe('https://example.com/a?');
    expect(stripTrackingParams('`https://a.b/c?utm_x=1` https://a.b/c?utm_x=1')).toBe(
      '`https://a.b/c?utm_x=1` https://a.b/c',
    );
    expect(
      stripTrackingParams(
        '``a ` https://a.b/?utm_x=1`` https://a.b/?utm_x=1 ```\nhttps://a.b/?si=1\n```',
      ),
    ).toBe('``a ` https://a.b/?utm_x=1`` https://a.b/ ```\nhttps://a.b/?si=1\n```');
    // A backtick with no partner is just text.
    expect(stripTrackingParams('` https://a.b/?utm_x=1')).toBe('` https://a.b/');
  });

  it('Clear URLs runs as a send transform honouring its settings', async () => {
    const { runtime, registries, stores } = setup([clearUrlsPlugin]);
    stores.settings.getState().setPluginSetting('clear-urls', 'extraParams', 'source_*');
    await runtime.startAll();
    const out = await registries.transform(draft('https://a.b/c?source_id=1&utm_campaign=z&q=ok'));
    expect(out.text).toBe('https://a.b/c?q=ok');
  });

  it("Clear URLs cleans the preview's link too, so it still matches the text", async () => {
    const { runtime, registries } = setup([clearUrlsPlugin]);
    await runtime.startAll();
    const url = 'https://a.b/c?utm_source=x&q=ok';
    const out = await registries.transform({ ...draft(url), preview: { url, title: 'C' } });
    expect(out.text).toBe('https://a.b/c?q=ok');
    expect(out.preview?.url).toBe('https://a.b/c?q=ok');
  });

  it('Silent Typing suppresses typing indicators', async () => {
    const { runtime, registries } = setup([silentTypingPlugin]);
    await runtime.setEnabled('silent-typing', true);
    expect(registries.allowsTyping(conv)).toBe(false);
    await runtime.setEnabled('silent-typing', false);
    expect(registries.allowsTyping(conv)).toBe(true);
  });

  it('Slash Basics produces markdown-safe output', async () => {
    const { runtime, registries, stores } = setup([slashBasicsPlugin]);
    await runtime.startAll();
    const run = async (name: string, args: string) =>
      registries.findSlash(name)!.execute(args, { conversationId: conv });
    expect(await run('shrug', 'oh well')).toEqual({
      type: 'send',
      text: 'oh well ¯\\\\\\_(ツ)\\_/¯',
      format: 'markdown',
    });
    // No profile yet: just the action.
    expect(await run('me', 'waves')).toEqual({ type: 'send', text: '_waves_', format: 'markdown' });
    stores.session.getState().setSelf({ id: 'me', name: 'Juniper_H', color: '' });
    expect(await run('me', 'waves')).toEqual({
      type: 'send',
      text: '_Juniper\\_H waves_',
      format: 'markdown',
    });
    expect(await run('spoiler', 'it was him')).toEqual({
      type: 'send',
      text: '||it was him||',
      format: 'markdown',
    });
    expect((await run('me', '')).type).toBe('error');
    expect((await run('tableflip', '')).type).toBe('send');
  });

  it('Slash Basics keeps the typed text literal with markdown off, and keeps its own styling', async () => {
    const { runtime, registries, stores } = setup([slashBasicsPlugin]);
    await runtime.startAll();
    stores.settings.getState().update('behaviour', { markdown: false });
    stores.session.getState().setSelf({ id: 'me', name: 'Juniper', color: '' });
    const run = async (name: string, args: string) =>
      registries.findSlash(name)!.execute(args, { conversationId: conv });
    expect(await run('shrug', '*a* _b_')).toEqual({
      type: 'send',
      text: '\\*a\\* \\_b\\_ ¯\\\\\\_(ツ)\\_/¯',
      format: 'markdown',
    });
    expect(await run('me', '*waves*')).toEqual({
      type: 'send',
      text: '_Juniper \\*waves\\*_',
      format: 'markdown',
    });
    expect(await run('spoiler', '**it**')).toEqual({
      type: 'send',
      text: '||\\*\\*it\\*\\*||',
      format: 'markdown',
    });
    // With markdown on the typed text is the user's own markdown, as before.
    stores.settings.getState().update('behaviour', { markdown: true });
    expect(await run('spoiler', '**it**')).toEqual({
      type: 'send',
      text: '||**it**||',
      format: 'markdown',
    });
  });

  it('Keyword Alerts matches whole words and toasts', async () => {
    expect(matchKeyword('Deploying now', ['deploy'])).toBeNull();
    expect(matchKeyword('time to deploy!', [' deploy '])).toBe('deploy');
    expect(matchKeyword('anything', ['', ' '])).toBeNull();
    // Scripts without spaces match as a substring; others keep whole words.
    expect(matchKeyword('明天部署新版本', ['部署'])).toBe('部署');
    expect(matchKeyword('ほんじつデプロイします', ['デプロイ'])).toBe('デプロイ');
    expect(matchKeyword('วันนี้กินข้าวกัน', ['ข้าว'])).toBe('ข้าว');
    expect(matchKeyword('ខ្ញុំញ៉ាំបាយ', ['បាយ'])).toBe('បាយ');
    expect(matchKeyword('deploy明天', ['deploy'])).toBeNull();
    expect(matchKeyword('redeploy', ['deploy'])).toBeNull();
    expect(matchKeyword('안녕하세요', ['안녕'])).toBeNull();
    expect(keywordSpans('ab 部署 部署x deploy', '部署')).toEqual([
      [3, 5],
      [6, 8],
    ]);
    expect(keywordSpans('Deploy deployed deploy.', 'deploy')).toEqual([
      [0, 6],
      [16, 22],
    ]);

    const stores = createStores();
    stores.session.getState().setSelf({ id: 'me', name: 'Me', color: '' });
    const { runtime, toast, emitMessage } = setup([keywordAlertsPlugin], stores);
    stores.settings.getState().setPluginSetting('keyword-alerts', 'keywords', 'lunch, climbing');
    await runtime.setEnabled('keyword-alerts', true);
    emitMessage(makeMessage({ conversationId: conv, authorId: 'a', body: 'Lunch at noon?' }));
    emitMessage(makeMessage({ conversationId: conv, authorId: 'me', body: 'lunch' }));
    expect(toast).toHaveBeenCalledOnce();
    expect(toast.mock.calls[0]?.[0]).toContain('lunch');
  });

  it('Keyword Alerts caps the keyword setting and compiles each keyword once', () => {
    const def = keywordAlertsPlugin.settings?.keywords;
    expect(def?.type === 'string' && def.maxLength).toBe(1000);
    const Real = globalThis.RegExp;
    let built = 0;
    globalThis.RegExp = new Proxy(Real, {
      construct(target, args: ConstructorParameters<typeof RegExp>) {
        built++;
        return Reflect.construct(target, args);
      },
    });
    try {
      for (let i = 0; i < 5; i++) matchKeyword(`message ${i}`, ['once-only-kw', 'other-kw']);
    } finally {
      globalThis.RegExp = Real;
    }
    expect(built).toBeLessThanOrEqual(2);
  });

  it('Keyword Alerts raise no toast for replayed messages or during the catch-up hold', async () => {
    const stores = createStores();
    stores.session.getState().setSelf({ id: 'me', name: 'Me', color: '' });
    const { runtime, toast, emitMessage } = setup([keywordAlertsPlugin], stores);
    stores.settings.getState().setPluginSetting('keyword-alerts', 'keywords', 'lunch');
    await runtime.setEnabled('keyword-alerts', true);
    emitMessage(makeMessage({ conversationId: conv, authorId: 'a', body: 'lunch?' }), false);
    stores.session.getState().setNotificationsHeld(true);
    emitMessage(makeMessage({ conversationId: conv, authorId: 'a', body: 'lunch now' }));
    expect(toast).not.toHaveBeenCalled();
    stores.session.getState().setNotificationsHeld(false);
    emitMessage(makeMessage({ conversationId: conv, authorId: 'a', body: 'lunch again' }));
    expect(toast).toHaveBeenCalledOnce();
  });
});

describe('PluginRuntime safe mode', () => {
  const started = vi.fn();
  const make = (id: string, extra: Partial<PluginDefinition> = {}) =>
    defineExtension({
      id,
      name: id,
      description: '',
      authors: [],
      ...extra,
      start(ctx) {
        started(id);
        ctx.commands.register({ id: `${id}.cmd`, title: id, run: () => undefined });
      },
    });
  const plugins = () => [
    make('on-by-default', { enabledByDefault: true }),
    make('chosen'),
    make('core', { required: true }),
  ];

  it('starts nothing, not even on-by-default or required plugins, and registers nothing', async () => {
    started.mockClear();
    const { runtime, registries } = setup(plugins(), createStores(), { safeMode: true });
    await runtime.startAll();
    expect(started).not.toHaveBeenCalled();
    expect(runtime.list().every((p) => p.status === 'stopped')).toBe(true);
    expect(await registries.commands.execute('on-by-default.cmd')).toBe(false);
    await runtime.stopAll();
  });

  it('records choices made in safe mode without starting anything or touching other choices', async () => {
    started.mockClear();
    const stores = createStores();
    stores.settings.getState().setPluginEnabled('on-by-default', false);
    const { runtime } = setup(plugins(), stores, { safeMode: true });
    await runtime.startAll();
    await runtime.setEnabled('chosen', true);
    expect(started).not.toHaveBeenCalled();
    expect(runtime.get('chosen')).toMatchObject({ enabled: true, status: 'stopped' });
    const stored = stores.settings.getState().plugins;
    expect(stored['chosen']?.enabled).toBe(true);
    expect(stored['on-by-default']?.enabled).toBe(false);
    await runtime.retry('chosen');
    expect(started).not.toHaveBeenCalled();
    await runtime.stopAll();
  });

  it('runs exactly the stored set on the next normal start', async () => {
    started.mockClear();
    const stores = createStores();
    const safe = setup(plugins(), stores, { safeMode: true });
    await safe.runtime.startAll();
    await safe.runtime.setEnabled('chosen', true);
    await safe.runtime.setEnabled('on-by-default', false);
    await safe.runtime.stopAll();
    expect(started).not.toHaveBeenCalled();

    const normal = setup(plugins(), stores);
    await normal.runtime.startAll();
    expect(started.mock.calls.map((c) => c[0] as string).sort()).toEqual(['chosen', 'core']);
    await normal.runtime.stopAll();
  });
});
