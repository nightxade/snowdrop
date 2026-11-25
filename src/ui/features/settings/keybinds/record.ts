/**
 * Keybind recording and validation, pure so it's unit-tested. Recording uses
 * core's keybindFromEvent, which records exactly what the dispatcher will
 * match, on any keyboard layout.
 */
import {
  findKeybindConflicts,
  keybindFromEvent,
  parseKeybind,
  resolveKeybinds,
  serializeKeybind,
  type Command,
  type KeyEventLike,
} from '@/core/commands';

export type RecordOutcome =
  { type: 'cancel' } | { type: 'unbind' } | { type: 'set'; keybind: string };

/** null = keep listening (a bare modifier was pressed). */
export function recordKey(event: KeyEventLike, isMac: boolean): RecordOutcome | null {
  const plain = !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey;
  if (plain && event.key === 'Escape') return { type: 'cancel' };
  // Tab and Shift+Tab keep moving focus: a shortcut on either would trap keyboard users.
  if (event.key === 'Tab' && !event.ctrlKey && !event.metaKey && !event.altKey)
    return { type: 'cancel' };
  if (plain && (event.key === 'Backspace' || event.key === 'Delete')) return { type: 'unbind' };
  const kb = keybindFromEvent(event, isMac);
  return kb ? { type: 'set', keybind: serializeKeybind(kb) } : null;
}

const NAVIGATION_KEYS = new Set([
  'arrowup',
  'arrowdown',
  'arrowleft',
  'arrowright',
  'home',
  'end',
  'pageup',
  'pagedown',
  'escape',
]);

/** Why a binding can't be used for this command, or null if it's fine. */
export function keybindProblem(
  keybind: string,
  command: Pick<Command, 'allowInInputs' | 'keybind'>,
): string | null {
  const kb = parseKeybind(keybind);
  if (!kb) return 'That key can’t be used as a shortcut.';
  const hasModifier = kb.mod || kb.ctrl || kb.meta || kb.alt;
  const printable = kb.key.length === 1;
  // Works even while typing, so a bare letter would eat that letter in the composer.
  if (command.allowInInputs && printable && !hasModifier)
    return 'Add Ctrl, Alt or Cmd: this shortcut also works while typing, so a plain key would get in the way of writing.';
  // A global shortcut on Enter, Space or a letter would stop buttons activating and the typed
  // character starting a message. The command's own default stays allowed, whatever it is.
  const own = command.keybind ? parseKeybind(command.keybind) : null;
  const isDefault = own !== null && serializeKeybind(own) === serializeKeybind(kb);
  if (!hasModifier && (printable || kb.key === 'enter') && !isDefault)
    return 'Add Ctrl, Alt or Cmd: Enter, Space and plain keys are for pressing buttons and typing.';
  // The keys that move around a page or close a dialog: bound bare, they would stop doing that.
  if (!hasModifier && !kb.shift && NAVIGATION_KEYS.has(kb.key) && !isDefault)
    return 'Add Ctrl, Alt, Shift or Cmd: arrows, Home, End, PageUp, PageDown and Esc are for moving around and closing dialogs.';
  return null;
}

/** commandId → the other command ids bound to the same keys. */
export function keybindConflicts(
  commands: readonly Command[],
  overrides: Readonly<Record<string, string>>,
): Map<string, string[]> {
  const out = new Map<string, string[]>();
  for (const group of findKeybindConflicts(resolveKeybinds(commands, overrides))) {
    for (const id of group)
      out.set(
        id,
        group.filter((other) => other !== id),
      );
  }
  return out;
}

/** Shortcuts browsers keep for themselves (close/new tab/window): they may never reach Snowdrop. */
const RESERVED = new Set(['w', 't', 'n']);

export function browserReserved(keybind: string): string | null {
  const kb = parseKeybind(keybind);
  if (!kb || !(kb.mod || kb.ctrl || kb.meta) || kb.alt || !RESERVED.has(kb.key)) return null;
  return 'Your browser probably keeps this shortcut for itself (tabs and windows), so it may never reach Snowdrop. Snowdrop installed as an app usually gets it.';
}

/** Other commands currently bound to `keybind` (after overrides). */
export function boundTo(
  commands: readonly Command[],
  overrides: Readonly<Record<string, string>>,
  keybind: string,
  exceptId: string,
): string[] {
  const target = parseKeybind(keybind);
  if (!target) return [];
  const combo = serializeKeybind(target);
  const out: string[] = [];
  for (const [id, kb] of resolveKeybinds(commands, overrides))
    if (id !== exceptId && serializeKeybind(kb) === combo) out.push(id);
  return out;
}

/**
 * Overrides to write when `commandId` takes `keybind` from `owners`: the new
 * binding (or null = back to its default) and an unbind for each previous owner.
 */
export function planReassign(
  command: Pick<Command, 'id' | 'keybind'>,
  keybind: string,
  owners: readonly string[],
): [string, string | null][] {
  return [
    [command.id, keybind === (command.keybind ?? '') ? null : keybind],
    ...owners.map((id): [string, string | null] => [id, '']),
  ];
}
