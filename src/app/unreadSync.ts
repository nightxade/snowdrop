/**
 * Debounces and mirrors the frontend's total unread count to the desktop
 * shell (tray badge, taskbar/dock badge, window title —
 * src-tauri/src/tray.rs) via `desktopSetUnread` (src/app/platform.ts).
 * Pulled out of `createSnowdrop.ts` so the debounce/change-only logic is
 * unit-testable on its own, without booting a whole Snowdrop instance or
 * faking `isTauri()` (createSnowdrop.test.ts never runs inside Tauri, so
 * this code path is otherwise untested there — see docs/agents/DESKTOP.md).
 */
import type { Cancel, Scheduler } from '@/core/lib';
import type { ConversationId, LocalConversationState } from '@/core/domain';

export interface UnreadTotal {
  count: number;
  mentions: number;
}

/** ~250ms, per the brief: frequent enough to feel live, rare enough that a
 * burst of incoming messages (or a bulk mark-as-read) sends once. */
export const UNREAD_DEBOUNCE_MS = 250;

/** The longest delay a timer is armed with; a farther expiry re-arms when this one fires. */
const MAX_WAKE_MS = 2 ** 31 - 1;

/**
 * A change nothing in the stores announces: a timed mute ending. `next` is the earliest
 * future moment (ms) the total can change by itself, or null.
 */
export interface UnreadExpiry {
  next: () => number | null;
  now: () => number;
}

/**
 * Call `notify()` on every store change that might affect the total; it
 * coalesces bursts into a single `compute()` + `send()` roughly
 * `debounceMs` later, and skips the send entirely when the computed total
 * didn't actually change since the last one sent.
 */
export class UnreadSync {
  private pending: Cancel | null = null;
  private last: UnreadTotal | null = null;
  private wake: Cancel | null = null;

  constructor(
    private readonly scheduler: Scheduler,
    private readonly compute: () => UnreadTotal,
    private readonly send: (total: UnreadTotal) => void,
    private readonly debounceMs: number = UNREAD_DEBOUNCE_MS,
    private readonly expiry?: UnreadExpiry,
  ) {}

  /** Schedules a flush unless one's already pending (further calls before it fires are free). */
  notify(): void {
    if (this.pending) return;
    this.pending = this.scheduler.setTimeout(() => {
      this.pending = null;
      this.flush();
    }, this.debounceMs);
  }

  /** Computes now and sends immediately, but only if the total actually changed. */
  flush(): void {
    this.arm();
    const total = this.compute();
    if (this.last && this.last.count === total.count && this.last.mentions === total.mentions) {
      return;
    }
    this.last = total;
    this.send(total);
  }

  /** Re-arms the one timer at the earliest moment the total changes by itself (a mute ending). */
  private arm(): void {
    if (!this.expiry) return;
    this.wake?.();
    this.wake = null;
    const at = this.expiry.next();
    if (at === null) return;
    const delay = Math.min(MAX_WAKE_MS, Math.max(0, at - this.expiry.now()));
    this.wake = this.scheduler.setTimeout(() => {
      this.wake = null;
      this.flush();
    }, delay);
  }

  /** Cancels a pending debounce and the mute timer (composition-root teardown); safe to call repeatedly. */
  dispose(): void {
    this.pending?.();
    this.pending = null;
    this.wake?.();
    this.wake = null;
  }
}

const sameMute = (
  a: LocalConversationState['muted'],
  b: LocalConversationState['muted'],
): boolean => (typeof a === 'boolean' || typeof b === 'boolean' ? a === b : a.until === b.until);

type LocalById = Partial<Record<ConversationId, LocalConversationState>>;

/**
 * Whether the local state changed in a way the unread total (or when a timed mute ends) depends
 * on: archived, muted, marked unread. Drafts change on every keystroke and pins never matter,
 * so neither re-counts.
 */
export function unreadInputsChanged(prev: LocalById, next: LocalById): boolean {
  if (prev === next) return false;
  const ids = new Set([...Object.keys(prev), ...Object.keys(next)]);
  for (const id of ids) {
    const a = prev[id as ConversationId];
    const b = next[id as ConversationId];
    if (a === b) continue;
    if (
      (a?.archived ?? false) !== (b?.archived ?? false) ||
      (a?.markedUnread ?? false) !== (b?.markedUnread ?? false) ||
      !sameMute(a?.muted ?? false, b?.muted ?? false)
    )
      return true;
  }
  return false;
}
