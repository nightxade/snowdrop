import { describe, expect, it } from 'vitest';
import type { KeyEventLike } from '@/core/commands';
import {
  boundTo,
  browserReserved,
  keybindConflicts,
  keybindProblem,
  planReassign,
  recordKey,
} from './record';

const ev = (key: string, mods: Partial<KeyEventLike> = {}): KeyEventLike => ({
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...mods,
});

describe('keybind recorder', () => {
  it('records portable bindings and keeps listening on bare modifiers', () => {
    expect(recordKey(ev('Control', { ctrlKey: true }), false)).toBeNull();
    expect(recordKey(ev('k', { ctrlKey: true, code: 'KeyK' }), false)).toEqual({
      type: 'set',
      keybind: 'Mod+K',
    });
    expect(recordKey(ev('k', { metaKey: true, code: 'KeyK' }), true)).toEqual({
      type: 'set',
      keybind: 'Mod+K',
    });
    expect(recordKey(ev('ArrowUp', { altKey: true, shiftKey: true }), false)).toEqual({
      type: 'set',
      keybind: 'Alt+Shift+Up',
    });
  });

  it('cancels on Escape or Tab and unbinds on Backspace/Delete', () => {
    expect(recordKey(ev('Escape'), false)).toEqual({ type: 'cancel' });
    expect(recordKey(ev('Tab'), false)).toEqual({ type: 'cancel' });
    // Shift+Tab moves focus back: it ends the recording too, never becomes a binding.
    expect(recordKey(ev('Tab', { shiftKey: true }), false)).toEqual({ type: 'cancel' });
    expect(recordKey(ev('Tab', { ctrlKey: true }), false)).toEqual({
      type: 'set',
      keybind: 'Mod+Tab',
    });
    expect(recordKey(ev('Backspace'), false)).toEqual({ type: 'unbind' });
    expect(recordKey(ev('Delete'), false)).toEqual({ type: 'unbind' });
    // With a modifier these are ordinary shortcuts.
    expect(recordKey(ev('Escape', { shiftKey: true }), false)).toEqual({
      type: 'set',
      keybind: 'Shift+Escape',
    });
  });

  it('rejects plain keys for commands that also run while typing', () => {
    expect(keybindProblem('K', { allowInInputs: true })).toMatch(/Ctrl, Alt or Cmd/u);
    expect(keybindProblem('Mod+K', {})).toBeNull();
    expect(keybindProblem('Mod+K', { allowInInputs: true })).toBeNull();
    expect(keybindProblem('F2', { allowInInputs: true })).toBeNull();
  });

  it('rejects unmodified Enter, Space and printable keys for any command, except its own default', () => {
    for (const plain of ['K', 'Shift+K', '/', '1', 'Enter', 'Shift+Enter', 'Space'])
      expect(keybindProblem(plain, {})).toMatch(/Enter, Space and plain keys/u);
    expect(keybindProblem('Shift+PageDown', {})).toBeNull();
    expect(keybindProblem('F2', {})).toBeNull();
    expect(keybindProblem('Alt+Enter', {})).toBeNull();
    expect(keybindProblem('Mod+Space', {})).toBeNull();
    expect(keybindProblem('Enter', { keybind: 'Enter' })).toBeNull();
    expect(keybindProblem('J', { keybind: 'j' })).toBeNull();
    expect(keybindProblem('J', { keybind: 'K' })).not.toBeNull();
  });

  it('rejects unmodified navigation keys and Escape, except a command’s own default', () => {
    for (const bare of [
      'Up',
      'Down',
      'Left',
      'Right',
      'Home',
      'End',
      'PageUp',
      'PageDown',
      'Escape',
    ])
      expect(keybindProblem(bare, {})).toMatch(/arrows, Home, End, PageUp, PageDown and Esc/u);
    // A modifier makes them ordinary shortcuts; function keys were never refused.
    for (const fine of ['Alt+Up', 'Mod+Home', 'Shift+PageUp', 'Shift+Escape', 'F1', 'F12'])
      expect(keybindProblem(fine, {})).toBeNull();
    expect(keybindProblem('Up', { keybind: 'Up' })).toBeNull();
  });

  it('reports conflicts after overrides, both ways', () => {
    const commands = [
      { id: 'a', title: 'A', keybind: 'Mod+K', run: () => undefined },
      { id: 'b', title: 'B', keybind: 'Mod+J', run: () => undefined },
      { id: 'c', title: 'C', run: () => undefined },
    ];
    expect(keybindConflicts(commands, {}).size).toBe(0);
    const clash = keybindConflicts(commands, { b: 'Mod+K', c: 'Mod+K' });
    expect(clash.get('a')).toEqual(['b', 'c']);
    expect(clash.get('c')).toEqual(['a', 'b']);
    // Unbinding resolves it.
    expect(keybindConflicts(commands, { b: '' }).size).toBe(0);
  });

  it('finds who holds a shortcut and plans a reassign (S3)', () => {
    const commands = [
      { id: 'a', title: 'A', keybind: 'Mod+K', run: () => undefined },
      { id: 'b', title: 'B', keybind: 'Mod+J', run: () => undefined },
    ];
    expect(boundTo(commands, {}, 'Mod+K', 'b')).toEqual(['a']);
    expect(boundTo(commands, { a: '' }, 'Mod+K', 'b')).toEqual([]);
    expect(planReassign(commands[1]!, 'Mod+K', ['a'])).toEqual([
      ['b', 'Mod+K'],
      ['a', ''],
    ]);
    // Taking back its own default clears the override.
    expect(planReassign(commands[1]!, 'Mod+J', [])).toEqual([['b', null]]);
  });

  it('warns about shortcuts browsers keep (S3)', () => {
    expect(browserReserved('Mod+W')).toMatch(/browser/u);
    expect(browserReserved('Ctrl+T')).toMatch(/browser/u);
    expect(browserReserved('Mod+Shift+N')).toMatch(/browser/u);
    expect(browserReserved('Mod+K')).toBeNull();
    expect(browserReserved('Alt+W')).toBeNull();
  });
});
