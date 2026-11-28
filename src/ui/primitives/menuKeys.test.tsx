import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { ContextMenu, DropdownMenu, isContextMenuKey } from './Menu';
import { resetMenuOpeners } from './menuReturn';
import { TooltipProvider } from './Tooltip';

afterEach(() => {
  cleanup();
  resetMenuOpeners();
});

const NONE = { shiftKey: false, ctrlKey: false, metaKey: false, altKey: false };
const entries = () => [{ kind: 'item' as const, id: 'go', label: 'Go', onSelect: () => undefined }];

// The keys that open an item's menu (M9, M16). WebKitGTK turns Shift+F10 and the Menu key into a
// `contextmenu` event on its own, so a journey cannot tell whether the app handles them.
const OPENING: [string, KeyboardEventInit][] = [
  ['the Menu key', { key: 'ContextMenu' }],
  ['Shift+F10', { key: 'F10', shiftKey: true }],
  ['Ctrl+Enter', { key: 'Enter', ctrlKey: true }],
  ['Cmd+Enter (the Meta key)', { key: 'Enter', metaKey: true }],
];
const NOT_OPENING: [string, KeyboardEventInit][] = [
  ['F10 alone', { key: 'F10' }],
  ['Ctrl+Shift+F10', { key: 'F10', shiftKey: true, ctrlKey: true }],
  ['Alt+Shift+F10', { key: 'F10', shiftKey: true, altKey: true }],
  ['Cmd+Shift+F10', { key: 'F10', shiftKey: true, metaKey: true }],
  ['Enter alone', { key: 'Enter' }],
  ['Shift+Enter', { key: 'Enter', shiftKey: true }],
  ['Ctrl+Shift+Enter', { key: 'Enter', ctrlKey: true, shiftKey: true }],
  ['Alt+Ctrl+Enter', { key: 'Enter', ctrlKey: true, altKey: true }],
  ['Ctrl+M', { key: 'm', ctrlKey: true }],
];

describe('isContextMenuKey', () => {
  it.each(OPENING)('is true for %s', (_name, init) => {
    expect(isContextMenuKey({ ...NONE, ...init } as KeyboardEvent)).toBe(true);
  });
  it.each(NOT_OPENING)('is false for %s', (_name, init) => {
    expect(isContextMenuKey({ ...NONE, ...init } as KeyboardEvent)).toBe(false);
  });
});

describe('opening a menu from the keyboard', () => {
  it.each(OPENING)('a row opens its context menu on %s', async (_name, init) => {
    render(
      <TooltipProvider>
        <ContextMenu entries={entries} label="Options">
          <div role="group" tabIndex={0} aria-label="Row">
            row
          </div>
        </ContextMenu>
      </TooltipProvider>,
    );
    fireEvent.keyDown(screen.getByRole('group', { name: 'Row' }), init);
    expect(await screen.findByRole('menuitem', { name: 'Go' })).toBeTruthy();
  });

  it.each(NOT_OPENING)('a row opens no menu on %s', (_name, init) => {
    render(
      <TooltipProvider>
        <ContextMenu entries={entries} label="Options">
          <div role="group" tabIndex={0} aria-label="Row">
            row
          </div>
        </ContextMenu>
      </TooltipProvider>,
    );
    fireEvent.keyDown(screen.getByRole('group', { name: 'Row' }), init);
    expect(screen.queryByRole('menuitem')).toBeNull();
  });

  it.each(OPENING)('a dropdown trigger opens its menu on %s', async (_name, init) => {
    render(
      <TooltipProvider>
        <DropdownMenu entries={entries} label="Options">
          <button type="button">Open</button>
        </DropdownMenu>
      </TooltipProvider>,
    );
    fireEvent.keyDown(screen.getByRole('button', { name: 'Open' }), init);
    expect(await screen.findByRole('menuitem', { name: 'Go' })).toBeTruthy();
  });
});
