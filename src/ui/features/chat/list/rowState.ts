import { createContext, use, useSyncExternalStore } from 'react';
import type { ConversationId, MessageId } from '@/core/domain';
import type { DeleteKind } from '../message/actions';

/**
 * List-wide row state that must be exclusive: only one row is hovered (a
 * row scrolled out from under a still pointer never gets pointerleave, so
 * per-row flags would leave stale hover bars behind), and only one row
 * flashes after a jump. Rows subscribe by id and re-render only when their
 * own flag flips — the virtualiser's rows needn't re-render at all.
 */
/** Actions a row performs on itself (keyboard layers reach them through the list). */
export type MessageAction =
  'reply' | 'forward' | 'edit' | 'react' | 'copyText' | 'copyMarkdown' | 'delete' | 'pin' | 'open';

export type RowActionHandler = (action: MessageAction) => boolean;

/** A dialog about one message (`MessageDialogs` shows it). */
export type RowDialog = { messageId: MessageId; conversationId: ConversationId } & (
  | { kind: 'delete'; how: DeleteKind }
  /** What confirming would do. */
  | { kind: 'pin'; pin: boolean }
  | { kind: 'emoji'; name: string }
  | { kind: 'details' | 'end-poll' | 'poll-votes' | 'sticker-pack' }
);

export class RowState {
  private hovered: MessageId | null = null;
  private flashing: MessageId | null = null;
  /** The roving tab stop: the one message row reachable with Tab. */
  private active: MessageId | null = null;
  /** A row the user "entered" (Enter): its inner controls are tabbable. */
  private entered: MessageId | null = null;
  private readonly listeners = new Set<() => void>();

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  };

  private emit(): void {
    for (const fn of this.listeners) fn();
  }

  setHovered(id: MessageId | null): void {
    if (this.hovered === id) return;
    this.hovered = id;
    this.emit();
  }

  /** Clears the hover only if it is still `id` (leave events can arrive late). */
  leave(id: MessageId): void {
    if (this.hovered === id) this.setHovered(null);
  }

  isHovered(id: MessageId): boolean {
    return this.hovered === id;
  }

  flash(id: MessageId | null): void {
    if (this.flashing === id) return;
    this.flashing = id;
    this.emit();
  }

  isFlashing(id: MessageId): boolean {
    return this.flashing === id;
  }

  private readonly mounted = new Set<MessageId>();

  /** Rows report mount/unmount so the list knows whether the tab stop is rendered. */
  mount(id: MessageId): () => void {
    this.mounted.add(id);
    this.emit();
    return () => {
      this.mounted.delete(id);
      this.emit();
    };
  }

  /** True when the roving tab stop is a rendered row (else the scroller takes Tab). */
  get activeMounted(): boolean {
    return this.active !== null && this.mounted.has(this.active);
  }

  get activeId(): MessageId | null {
    return this.active;
  }

  setActive(id: MessageId): void {
    if (this.active === id) return;
    this.active = id;
    this.emit();
  }

  isActive(id: MessageId): boolean {
    return this.active === id;
  }

  enter(id: MessageId | null): void {
    if (this.entered === id) return;
    this.entered = id;
    this.emit();
  }

  isEntered(id: MessageId): boolean {
    return this.entered === id;
  }

  /**
   * The open message dialog. Held here, not in the row it was opened from: the virtualiser drops a
   * row that scrolls out of view, and the dialog must not go with it.
   */
  dialog: RowDialog | null = null;

  setDialog(dialog: RowDialog | null): void {
    if (this.dialog === dialog) return;
    this.dialog = dialog;
    this.emit();
  }

  private readonly actions = new Map<MessageId, RowActionHandler>();

  /** A mounted row exposes its actions (reply, react, delete…), which own row-local UI. */
  registerActions(id: MessageId, handler: RowActionHandler): () => void {
    this.actions.set(id, handler);
    return () => {
      if (this.actions.get(id) === handler) this.actions.delete(id);
    };
  }

  /** Runs an action on a mounted row; false if it isn't mounted or the action doesn't apply. */
  runAction(id: MessageId, action: MessageAction): boolean {
    return this.actions.get(id)?.(action) ?? false;
  }
}

/** Provided by `RowStateProvider`, together with the dialogs the rows open. */
export const RowStateContext = createContext<RowState | null>(null);

/** Standalone rows (tests, previews) get a private state. */
const fallback = new RowState();

export function useRowState(): RowState {
  return use(RowStateContext) ?? fallback;
}

export function useRowHovered(id: MessageId): boolean {
  const rows = useRowState();
  return useSyncExternalStore(rows.subscribe, () => rows.isHovered(id));
}

export function useRowFlashing(id: MessageId): boolean {
  const rows = useRowState();
  return useSyncExternalStore(rows.subscribe, () => rows.isFlashing(id));
}

export function useRowActive(id: MessageId): boolean {
  const rows = useRowState();
  return useSyncExternalStore(rows.subscribe, () => rows.isActive(id));
}

export function useRowEntered(id: MessageId): boolean {
  const rows = useRowState();
  return useSyncExternalStore(rows.subscribe, () => rows.isEntered(id));
}

export function useRowDialog(): RowDialog | null {
  const rows = useRowState();
  return useSyncExternalStore(rows.subscribe, () => rows.dialog);
}
