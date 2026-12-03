import { describe, expect, it, vi } from 'vitest';
import { CoreCommand, DEFAULT_KEYBINDS } from './defaults';
import {
  formatKeybind,
  isMacPlatform,
  keybindFromEvent,
  matchesKeybind,
  parseKeybind,
  serializeKeybind,
  type KeyEventLike,
} from './keybind';
import {
  CommandRegistry,
  KeybindDispatcher,
  findKeybindConflicts,
  resolveKeybinds,
} from './registry';

const ev = (key: string, mods: Partial<KeyEventLike> = {}): KeyEventLike => ({
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...mods,
});

describe('keybind parsing', () => {
  it('parses modifiers and aliases', () => {
    expect(parseKeybind('Mod+Shift+K')).toEqual({
      key: 'k',
      mod: true,
      ctrl: false,
      meta: false,
      alt: false,
      shift: true,
    });
    expect(parseKeybind('alt+up')?.key).toBe('arrowup');
    expect(parseKeybind('Ctrl++')).toMatchObject({ key: '+', ctrl: true });
    expect(parseKeybind('Esc')?.key).toBe('escape');
    expect(parseKeybind('Hyper+K')).toBeNull();
    expect(parseKeybind('Mod+')).toBeNull();
    expect(parseKeybind('')).toBeNull();
  });

  it('parses every default keybind', () => {
    for (const kb of Object.values(DEFAULT_KEYBINDS)) expect(parseKeybind(kb)).not.toBeNull();
  });

  it('binds each default to the keys docs/KEYBOARD.md lists, and lists nothing else', () => {
    // The "Default shortcuts" table in KEYBOARD.md, in its words: Mod is Ctrl (Cmd on a Mac).
    const documented: Record<string, string> = {
      [CoreCommand.QuickSwitcher]: 'Mod+K',
      [CoreCommand.NewMessage]: 'Mod+N',
      [CoreCommand.PrevConversation]: 'Alt+Up',
      [CoreCommand.NextConversation]: 'Alt+Down',
      [CoreCommand.PrevUnread]: 'Alt+Shift+Up',
      [CoreCommand.NextUnread]: 'Alt+Shift+Down',
      [CoreCommand.MarkRead]: 'Escape',
      [CoreCommand.ToggleMemberList]: 'Mod+Shift+M',
      [CoreCommand.OpenSettings]: 'Mod+,',
      // The reverse of Signal Desktop, on purpose (M8).
      [CoreCommand.SearchConversation]: 'Mod+F',
      [CoreCommand.SearchAll]: 'Mod+Shift+F',
      [CoreCommand.JumpToPresent]: 'Shift+PageDown',
      [CoreCommand.ShortcutHelp]: 'Mod+/',
      [CoreCommand.RecordVoiceNote]: 'Mod+Shift+Y',
      [CoreCommand.QuickReplyOlder]: 'Mod+Up',
      [CoreCommand.QuickReplyNewer]: 'Mod+Down',
      [CoreCommand.QuickEditOlder]: 'Mod+Shift+Up',
      [CoreCommand.QuickEditNewer]: 'Mod+Shift+Down',
    };
    expect(Object.keys(DEFAULT_KEYBINDS).sort()).toEqual(Object.keys(documented).sort());
    for (const [command, keys] of Object.entries(documented)) {
      expect(parseKeybind(DEFAULT_KEYBINDS[command as keyof typeof DEFAULT_KEYBINDS])).toEqual(
        parseKeybind(keys),
      );
    }
  });

  it('round-trips through serialisation', () => {
    for (const s of [
      'Mod+Shift+K',
      'Alt+Up',
      'Mod+,',
      'Shift+PageDown',
      'Escape',
      'Mod+/',
      'Ctrl+Space',
    ]) {
      const kb = parseKeybind(s)!;
      expect(parseKeybind(serializeKeybind(kb))).toEqual(kb);
    }
  });
});

describe('keybind matching', () => {
  const modK = parseKeybind('Mod+K')!;

  it('maps Mod to Cmd on macOS and Ctrl elsewhere', () => {
    expect(matchesKeybind(ev('k', { metaKey: true }), modK, true)).toBe(true);
    expect(matchesKeybind(ev('k', { ctrlKey: true }), modK, true)).toBe(false);
    expect(matchesKeybind(ev('k', { ctrlKey: true }), modK, false)).toBe(true);
    expect(matchesKeybind(ev('k', { metaKey: true }), modK, false)).toBe(false);
  });

  it('requires exact modifiers', () => {
    expect(matchesKeybind(ev('K', { ctrlKey: true, shiftKey: true }), modK, false)).toBe(false);
    expect(
      matchesKeybind(
        ev('K', { ctrlKey: true, shiftKey: true }),
        parseKeybind('Mod+Shift+K')!,
        false,
      ),
    ).toBe(true);
  });

  it('falls back to the physical key only for non-printable output (Alt on macOS)', () => {
    expect(
      matchesKeybind(ev('˚', { altKey: true, code: 'KeyK' }), parseKeybind('Alt+K')!, true),
    ).toBe(true);
    // Shifted symbols are matched by the character they produce.
    expect(
      matchesKeybind(
        ev('?', { ctrlKey: true, shiftKey: true, code: 'Slash' }),
        parseKeybind('Mod+Shift+?')!,
        false,
      ),
    ).toBe(true);
  });

  it('respects non-QWERTY layouts', () => {
    // Dvorak: the QWERTY "/" key types "z"; Ctrl+Z must not fire Mod+/.
    expect(
      matchesKeybind(ev('z', { ctrlKey: true, code: 'Slash' }), parseKeybind('Mod+/')!, false),
    ).toBe(false);
    // Dvorak: QWERTY "K" types "t"; Ctrl+T must not fire Mod+K.
    expect(
      matchesKeybind(ev('t', { ctrlKey: true, code: 'KeyK' }), parseKeybind('Mod+K')!, false),
    ).toBe(false);
    expect(
      matchesKeybind(ev('k', { ctrlKey: true, code: 'KeyV' }), parseKeybind('Mod+K')!, false),
    ).toBe(true);
  });

  it('records keybinds from events', () => {
    expect(keybindFromEvent(ev('Shift', { shiftKey: true }), false)).toBeNull();
    const kb = keybindFromEvent(ev('K', { metaKey: true, shiftKey: true, code: 'KeyK' }), true)!;
    expect(serializeKeybind(kb)).toBe('Mod+Shift+K');
  });

  it('records shortcuts the same way it matches them (round trip)', () => {
    const presses: [string, KeyEventLike, boolean][] = [
      ['Mod+Shift+?', ev('?', { ctrlKey: true, shiftKey: true, code: 'Slash' }), false], // US Ctrl+Shift+/
      ['Mod+Z', ev('z', { ctrlKey: true, code: 'Slash' }), false], // Dvorak Ctrl+Z
      ['Mod+K', ev('k', { metaKey: true, code: 'KeyK' }), true],
      ['Alt+K', ev('˚', { altKey: true, code: 'KeyK' }), true], // macOS Option+K
    ];
    for (const [expected, press, mac] of presses) {
      const recorded = keybindFromEvent(press, mac)!;
      expect(serializeKeybind(recorded)).toBe(expected);
      expect(matchesKeybind(press, recorded, mac)).toBe(true);
      expect(matchesKeybind(press, parseKeybind(serializeKeybind(recorded))!, mac)).toBe(true);
    }
  });

  it('formats per platform', () => {
    const kb = parseKeybind('Mod+Shift+K')!;
    expect(formatKeybind(kb, true)).toBe('⇧⌘K');
    expect(formatKeybind(kb, false)).toBe('Ctrl+Shift+K');
    expect(formatKeybind(parseKeybind('Alt+Up')!, false)).toBe('Alt+↑');
  });

  it('detects mac platforms', () => {
    expect(isMacPlatform({ platform: 'MacIntel' })).toBe(true);
    expect(isMacPlatform({ platform: 'Linux x86_64' })).toBe(false);
  });
});

describe('CommandRegistry', () => {
  it('registers, rejects duplicates and disposes', () => {
    const reg = new CommandRegistry();
    const listener = vi.fn();
    reg.subscribe(listener);
    const off = reg.register({ id: 'a', title: 'A', run: () => undefined }, 'plugin-x');
    expect(reg.get('a')?.owner).toBe('plugin-x');
    expect(() => reg.register({ id: 'a', title: 'dup', run: () => undefined })).toThrow(/already/u);
    off();
    expect(reg.all()).toEqual([]);
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it('executes with error isolation and respects enabled()', async () => {
    const onError = vi.fn();
    const reg = new CommandRegistry(onError);
    reg.register({ id: 'boom', title: 'Boom', run: () => Promise.reject(new Error('x')) });
    reg.register({ id: 'off', title: 'Off', enabled: () => false, run: vi.fn() });
    expect(await reg.execute('boom')).toBe(false);
    expect(onError).toHaveBeenCalledOnce();
    expect(await reg.execute('off')).toBe(false);
    expect(await reg.execute('missing')).toBe(false);
  });

  it('treats an enabled() that throws as disabled and reports it against the owner, once', async () => {
    const onError = vi.fn();
    const reg = new CommandRegistry(onError);
    const run = vi.fn();
    reg.register(
      {
        id: 'x',
        title: 'X',
        enabled: () => {
          throw new Error('boom');
        },
        run,
      },
      'plugin-x',
    );
    await expect(reg.execute('x')).resolves.toBe(false);
    await expect(reg.execute('x')).resolves.toBe(false);
    expect(run).not.toHaveBeenCalled();
    expect(onError).toHaveBeenCalledOnce();
    expect(onError.mock.calls[0]?.[1]).toMatchObject({ id: 'x', owner: 'plugin-x' });
  });

  it('resolves overrides and finds conflicts', () => {
    const commands = [
      { id: 'a', title: 'A', keybind: 'Mod+K', run: () => undefined },
      { id: 'b', title: 'B', keybind: 'Mod+J', run: () => undefined },
      { id: 'c', title: 'C', keybind: 'Mod+L', run: () => undefined },
    ];
    const bindings = resolveKeybinds(commands, { b: 'Mod+K', c: '' });
    expect([...bindings.keys()]).toEqual(['a', 'b']);
    expect(findKeybindConflicts(bindings)).toEqual([['a', 'b']]);
  });

  it('treats ids named like Object.prototype members as ordinary ids', () => {
    const run = () => undefined;
    const commands = [
      { id: 'toString', title: 'T', keybind: 'Mod+K', run },
      { id: '__proto__', title: 'P', keybind: 'Mod+L', run },
      { id: 'constructor', title: 'C', run },
    ];
    // No override of their own: the default keybind stands (and nothing throws).
    const bindings = resolveKeybinds(commands, {});
    expect([...bindings.keys()]).toEqual(['toString', '__proto__']);
    // An override keyed by such an id still applies.
    const own = Object.fromEntries([['constructor', 'Mod+J']]);
    expect([...resolveKeybinds(commands, own).keys()]).toContain('constructor');
  });
});

describe('KeybindDispatcher', () => {
  it("hands a matched command to the context's defer, which decides when it runs", () => {
    const reg = new CommandRegistry();
    const run = vi.fn();
    reg.register({ id: 'toggle', title: 'Toggle', keybind: 'Mod+K', run });
    const d = new KeybindDispatcher(reg, () => ({}), false);
    let later: (() => void) | null = null;
    const defer = (fn: () => void) => {
      later = fn;
    };
    expect(d.handle(ev('x', {}), { inEditable: false, defer })).toBeNull();
    expect(later).toBeNull();
    expect(d.handle(ev('k', { ctrlKey: true }), { inEditable: false, defer })).toBe('toggle');
    expect(run).not.toHaveBeenCalled();
    later!();
    expect(run).toHaveBeenCalledOnce();
  });

  it('skips a command whose enabled() throws and reports it, without throwing', () => {
    const onError = vi.fn();
    const reg = new CommandRegistry(onError);
    const run = vi.fn();
    reg.register(
      {
        id: 'bad',
        title: 'Bad',
        keybind: 'Mod+J',
        enabled: () => {
          throw new Error('boom');
        },
        run: vi.fn(),
      },
      'plugin-x',
    );
    reg.register({ id: 'good', title: 'Good', keybind: 'Mod+J', run });
    const d = new KeybindDispatcher(reg, () => ({}), false);
    expect(d.handle(ev('j', { ctrlKey: true }), { inEditable: false })).toBe('good');
    expect(run).toHaveBeenCalledOnce();
    expect(onError).toHaveBeenCalledOnce();
    expect(onError.mock.calls[0]?.[1]).toMatchObject({ id: 'bad', owner: 'plugin-x' });
  });

  it('dispatches matching commands, honouring editable focus', () => {
    const reg = new CommandRegistry();
    const run = vi.fn();
    const inInputs = vi.fn();
    reg.register({ id: 'toggle', title: 'Toggle', keybind: 'Mod+Shift+M', run });
    reg.register({
      id: 'switcher',
      title: 'Switcher',
      keybind: 'Mod+K',
      allowInInputs: true,
      run: inInputs,
    });
    let overrides: Record<string, string> = {};
    const d = new KeybindDispatcher(reg, () => overrides, false);

    expect(d.handle(ev('M', { ctrlKey: true, shiftKey: true }), { inEditable: false })).toBe(
      'toggle',
    );
    expect(run).toHaveBeenCalledOnce();
    expect(d.handle(ev('M', { ctrlKey: true, shiftKey: true }), { inEditable: true })).toBeNull();
    expect(d.handle(ev('k', { ctrlKey: true }), { inEditable: true })).toBe('switcher');

    overrides = { toggle: 'Alt+M' };
    expect(d.handle(ev('M', { ctrlKey: true, shiftKey: true }), { inEditable: false })).toBeNull();
    expect(d.handle(ev('m', { altKey: true }), { inEditable: false })).toBe('toggle');
  });
});
