import { describe, expect, it, vi } from 'vitest';
import { ManualScheduler } from './clock';
import { DisposableStore } from './disposables';
import { Emitter } from './emitter';
import { ObservableList } from './observable';
import { isReactionEmoji, MAX_REACTION_UNITS } from './reactionEmoji';
import { graphemes, stripBidiControls, stripInvisible, truncateToLimits, utf8Length } from './text';

describe('Emitter', () => {
  it('delivers typed events and unsubscribes', () => {
    const e = new Emitter<{ a: number }>();
    const fn = vi.fn();
    const off = e.on('a', fn);
    e.emit('a', 1);
    off();
    e.emit('a', 2);
    expect(fn).toHaveBeenCalledExactlyOnceWith(1);
  });

  it('keeps subscribing the same function twice as two independent subscriptions', () => {
    const e = new Emitter<{ a: number }>();
    const fn = vi.fn();
    const first = e.on('a', fn);
    const second = e.on('a', fn);
    e.emit('a', 1);
    expect(fn).toHaveBeenCalledTimes(2);
    first();
    e.emit('a', 2);
    expect(fn).toHaveBeenCalledTimes(3);
    expect(e.listenerCount('a')).toBe(1);
    second();
    e.emit('a', 3);
    expect(fn).toHaveBeenCalledTimes(3);
  });

  it('isolates throwing listeners', () => {
    const onError = vi.fn();
    const e = new Emitter<{ a: number }>(onError);
    const good = vi.fn();
    e.on('a', () => {
      throw new Error('boom');
    });
    e.on('a', good);
    e.emit('a', 1);
    expect(good).toHaveBeenCalledOnce();
    expect(onError).toHaveBeenCalledOnce();
  });
});

describe('ManualScheduler', () => {
  it('runs tasks in time order, including ones scheduled while advancing', () => {
    const s = new ManualScheduler(1000);
    const log: string[] = [];
    s.setTimeout(() => {
      log.push(`b@${s.now()}`);
      s.setTimeout(() => log.push(`c@${s.now()}`), 5);
    }, 20);
    s.setTimeout(() => log.push(`a@${s.now()}`), 10);
    const cancel = s.setTimeout(() => log.push('never'), 15);
    cancel();
    s.advance(30);
    expect(log).toEqual(['a@1010', 'b@1020', 'c@1025']);
    expect(s.now()).toBe(1030);
  });

  it('guards against runaway loops', () => {
    const s = new ManualScheduler();
    const loop = (): void => {
      s.setTimeout(loop, 1);
    };
    loop();
    expect(() => {
      s.runAll(50);
    }).toThrow(/limit/u);
  });
});

describe('DisposableStore', () => {
  it('disposes in reverse order, once, isolating errors', () => {
    const onError = vi.fn();
    const store = new DisposableStore(onError);
    const log: number[] = [];
    store.add(() => log.push(1));
    store.add(() => {
      throw new Error('x');
    });
    const early = store.add(() => log.push(3));
    store.add(() => log.push(4));
    early();
    early();
    store.dispose();
    store.dispose();
    expect(log).toEqual([3, 4, 1]);
    expect(onError).toHaveBeenCalledOnce();
  });

  it('never runs a disposer twice via its handle after dispose()', () => {
    const store = new DisposableStore();
    const fn = vi.fn();
    const handle = store.add(fn);
    store.dispose();
    handle();
    expect(fn).toHaveBeenCalledOnce();
  });

  it('runs disposers added after disposal immediately', () => {
    const store = new DisposableStore();
    store.dispose();
    const fn = vi.fn();
    store.add(fn);
    expect(fn).toHaveBeenCalledOnce();
  });
});

describe('ObservableList', () => {
  it('keeps snapshot identity until changed', () => {
    const list = new ObservableList<string>();
    const fn = vi.fn();
    list.subscribe(fn);
    const empty = list.list();
    expect(list.list()).toBe(empty);
    const remove = list.add('a');
    expect(list.list()).toEqual(['a']);
    remove();
    remove();
    expect(list.list()).toEqual([]);
    expect(fn).toHaveBeenCalledTimes(2);
  });
});

describe('stripBidiControls', () => {
  it('removes bidi override, embedding and isolate controls', () => {
    expect(stripBidiControls('a‮b‪c‭d‬e')).toBe('abcde');
    expect(stripBidiControls('a⁦b⁧c⁨d⁩e')).toBe('abcde');
  });

  it('removes bidi marks and the Arabic letter mark', () => {
    expect(stripBidiControls('a‎b‏c؜d')).toBe('abcd');
  });

  it('leaves ordinary text, including real RTL scripts, untouched', () => {
    expect(stripBidiControls('hello world')).toBe('hello world');
    expect(stripBidiControls('שלום עולם')).toBe('שלום עולם');
  });

  it('can neutralise a spoofed filename extension', () => {
    // "exe.gpj" with an RLO before it displays as "jpg.exe" reversed.
    const spoofed = `invoice‮exe.gpj`;
    expect(stripBidiControls(spoofed)).toBe('invoiceexe.gpj');
  });
});

describe('stripInvisible', () => {
  it('removes bidi controls and the characters that draw as blank', () => {
    expect(stripInvisible('a\u202Eb\u200Bc\u2060d\uFEFFe\u3164f\u115Fg\u1160h\uFFA0i\u2064j')).toBe(
      'abcdefghij',
    );
  });

  it('keeps a joiner inside an emoji sequence and drops a stray one', () => {
    expect(stripInvisible('👨\u200D👩\u200D👧')).toBe('👨\u200D👩\u200D👧');
    expect(stripInvisible('🏳️\u200D🌈')).toBe('🏳️\u200D🌈');
    expect(stripInvisible('ab\u200Dcd')).toBe('abcd');
    expect(stripInvisible('\u200D')).toBe('');
    expect(stripInvisible('x\u200D')).toBe('x');
  });

  it('keeps a non-joiner between letters only', () => {
    expect(stripInvisible('می\u200Cخواهم')).toBe('می\u200Cخواهم');
    expect(stripInvisible(' \u200C ')).toBe('  ');
  });

  it('leaves ordinary text, including real RTL scripts, untouched', () => {
    expect(stripInvisible('Ana López 山田 שלום')).toBe('Ana López 山田 שלום');
  });
});

describe('isReactionEmoji', () => {
  it('accepts one emoji of any shape and nothing else', () => {
    for (const ok of ['👍', '❤️', '👍🏽', '🇫🇮', '👨‍👩‍👧‍👦', '1️⃣'] as const)
      expect(isReactionEmoji(ok)).toBe(true);
    for (const bad of ['', 'a', '7', '👍👍', '👍 ', 'ok 👍', '\u200B', 'x'.repeat(100)] as const)
      expect(isReactionEmoji(bad)).toBe(false);
  });

  it('refuses anything past the length bound even if it is one grapheme', () => {
    const long = '👍' + '\u200D👍'.repeat(MAX_REACTION_UNITS);
    expect(graphemes(long)).toHaveLength(1);
    expect(isReactionEmoji(long)).toBe(false);
  });
});

describe('graphemes, utf8Length and truncateToLimits', () => {
  it('counts what a person sees as one character as one', () => {
    expect(graphemes('a👍🏽e\u0301')).toHaveLength(3);
    expect(graphemes('')).toEqual([]);
  });

  it('counts UTF-8 bytes', () => {
    expect(utf8Length('abc')).toBe(3);
    expect(utf8Length('é')).toBe(2);
    expect(utf8Length('🙂')).toBe(4);
  });

  it('cuts to the tighter of the two limits, on a whole character', () => {
    expect(truncateToLimits('abcdef', 100, 3)).toBe('abc');
    expect(truncateToLimits('ééééé', 7, 100)).toBe('ééé');
    expect(truncateToLimits('a🙂🙂', 4, 100)).toBe('a');
    expect(truncateToLimits('👍🏽👍🏽', 100, 1)).toBe('👍🏽');
    expect(truncateToLimits('short', 100, 100)).toBe('short');
  });
});
