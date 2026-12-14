import {
  memo,
  useEffect,
  useId,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  type KeyboardEvent,
} from 'react';
import { useStore } from 'zustand';
import {
  formatClock,
  isPendingMessageId,
  mentionsContact,
  messageId,
  canSendToGroup,
  EDIT_WINDOW_MS,
  isNoteToSelf,
  type ConversationId,
  type Message,
  type MessageId,
} from '@/core/domain';
import { messagesSelectors, sessionSelectors } from '@/core/stores';
import {
  conversationFocusPolicyActive,
  overlayOwnsKeys,
  useBackendFeature,
  useBelowBreakpoint,
  useSnowdrop,
} from '@/ui/hooks';
import { PortalOwnerProvider } from '@/ui/hooks/portalOwner';
import { ContextMenu, Drawer, EmojiPicker, VisuallyHidden } from '@/ui/primitives';
import { useMessageRequestState } from '@/ui/features/conversation';
import { useChatController } from '../ChatController';
import { useHistoryRead } from './useHistoryRead';
import {
  useRowActive,
  useRowEntered,
  useRowFlashing,
  useRowHovered,
  useRowState,
  type RowActionHandler,
} from '../list/rowState';
import * as act from './actions';
import { HoverBar } from './HoverBar';
import { MessageActionSheet } from './MessageActionSheet';
import { deletedText, MessageContent } from './MessageContent';
import { buildMessageMenu } from './messageMenu';
import { useMessageDialogs } from './useMessageDialogs';
import { isQuickDelete } from './useQuickDeleteHeld';
import { QuoteHeader } from './QuoteHeader';
import { firstControl, useInertUntilEntered, useLongPress, useMessageNames } from './rowHooks';
import { useRenderProbe } from '../lib/useRenderProbe';
import styles from './MessageItem.module.css';

export interface MessageItemProps {
  conversationId: ConversationId;
  id: MessageId;
  /** Continues the previous author's group: no avatar/header. */
  continuation: boolean;
  /** Small profile pictures in the gutter of header rows. */
  showAvatars: boolean;
  /** One line per message with a name on every row (the TUI shell). */
  oneLine?: boolean;
}

/** Row key bindings (Enter, Control+Shift+S and Control+Shift+Delete are handled apart). */
const KEY_ACTIONS: Partial<Record<string, act.MessageActionId>> = {
  r: 'reply',
  e: 'edit',
  '+': 'react',
  '=': 'react',
  delete: 'delete',
};

const HOVER_BAR = '[data-snowdrop="hover-bar"]';

const MAX_TIMER_MS = 2 ** 31 - 1;

/** Touch-first layouts: no hover bar on tap; long-press opens an action sheet instead. */
const TOUCH_QUERY = '(pointer: coarse)';

/**
 * One message row (role=article). Subscribes to its own message by id, so
 * an edit, reaction or receipt re-renders only this row. Keyboard: the list
 * is one roving tab stop; Enter steps into the row's controls (hover bar
 * first), Escape steps back out; R/E/+/Delete act on the row.
 */
export const MessageItem = memo(function MessageItem({
  conversationId,
  id,
  continuation,
  showAvatars,
  oneLine = false,
}: MessageItemProps) {
  const app = useSnowdrop();
  const { stores } = app;
  const hasStickers = useBackendFeature('stickers');
  const chat = useChatController();
  const stored = useStore(stores.messages, messagesSelectors.message(conversationId, id));
  // A sending message is swapped for its sent version (same row key, new id). The store changes
  // first and the virtualiser hands this row the new id a render later: for that render the old id
  // is gone. Keep showing the last message instead of rendering nothing, which would remove the
  // row (and the focus on it) from the page for a frame.
  const [lastStored, setLastStored] = useState(stored);
  if (stored && stored !== lastStored) setLastStored(stored);
  const m = stored ?? lastStored;
  const nameFor = useMessageNames(m);
  // A quote of a message deleted for everyone stops showing its text, also in a reply received
  // before the deletion (the quote keeps the text it arrived with).
  const quotedId = m?.quote ? messageId(m.quote.authorId, m.quote.sentAt) : undefined;
  const quotedDeleted = useStore(stores.messages, (s) => {
    const original = quotedId === undefined ? undefined : s.windows[conversationId]?.byId[quotedId];
    return original?.deleted === true ? original : undefined;
  });
  const selfId = useStore(stores.session, sessionSelectors.selfId);
  // Re-render the row when the conversation is accepted or the user may (no longer) write in it,
  // so its actions (permissionsFor) unlock and lock.
  useMessageRequestState(conversationId);
  useStore(stores.conversations, (s) => canSendToGroup(s.byId[conversationId], selfId));
  const clock24h = useStore(stores.settings, (s) => s.appearance.clock24h);
  const editing = useStore(stores.ui, (s) => s.editing?.messageId === id);
  const replyTarget = useStore(stores.ui, (s) => s.replyTo[conversationId] === id);
  const touch = useBelowBreakpoint('drawer', TOUCH_QUERY);
  const rows = useRowState();
  const hovered = useRowHovered(id);
  const flash = useRowFlashing(id);
  const tabStop = useRowActive(id);
  const entered = useRowEntered(id);
  const row = useRef<HTMLDivElement>(null);
  useHistoryRead(row, m);
  const domId = useId();
  const [focused, setFocused] = useState(false);
  /** Focus is on the row itself (selected with the arrows or j/k), not on one of its controls. */
  const [rowFocus, setRowFocus] = useState(false);
  const [, closeWindows] = useReducer((n: number) => n + 1, 0);
  const [contextOpen, setContextOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);
  /** The picker was opened with the + key: it closes back onto the row, not the bar's button. */
  const pickerFromKey = useRef(false);
  const [sheetOpen, setSheetOpen] = useState(false);
  const perms = m ? act.permissionsFor(app, m) : undefined;
  const { callbacks: dialog, dialogs } = useMessageDialogs(m, row, perms);
  /** What the table's actions run with; each surface overrides what it does differently. */
  const actionContext = (
    msg: Message,
    p: act.MessagePermissions,
    over: Partial<act.ActionContext> = {},
  ): act.ActionContext => ({
    app,
    chat,
    m: msg,
    p,
    openPicker: () => {
      pickerFromKey.current = true;
      setFocused(true);
      setPickerOpen(true);
    },
    requestDelete: dialog.confirmDelete,
    openDetails: dialog.openDetails,
    requestEndPoll: dialog.requestEndPoll,
    requestPin: dialog.requestPin,
    open: () => false,
    ...over,
  });
  const longPress = useLongPress(() => {
    setSheetOpen(true);
  });

  useInertUntilEntered(row, entered);
  useRenderProbe(id);
  // Edit and delete-for-everyone close 24 hours after sending: re-render the row then, so its
  // bar and menu stop offering them without waiting for something else to touch it.
  const windowCloses =
    m && m.authorId === selfId && !isNoteToSelf(conversationId, selfId)
      ? m.sentAt + EDIT_WINDOW_MS
      : undefined;
  useEffect(() => {
    if (windowCloses === undefined) return;
    const wait = windowCloses - Date.now();
    // Not for a message long past it, nor beyond what a timer can hold.
    if (wait <= 0 || wait > MAX_TIMER_MS) return;
    const timer = setTimeout(closeWindows, wait + 50);
    return () => {
      clearTimeout(timer);
    };
  }, [windowCloses]);
  useLayoutEffect(() => rows.mount(id), [rows, id]);

  // Row actions for keyboard layers (Vim mode). Reads the message fresh, so
  // the registration itself stays stable across renders.
  const actions = useRef<RowActionHandler>(() => false);
  useEffect(() => {
    actions.current = (action) => {
      const msg = messagesSelectors.message(conversationId, id)(stores.messages.getState());
      if (!msg) return false;
      const p = act.permissionsFor(app, msg);
      const ctx = actionContext(msg, p, {
        // Always through the confirm dialog (like the Delete key without Ctrl+Shift).
        requestDelete: dialog.confirmDelete,
        open: () => {
          const media = row.current?.querySelector<HTMLElement>('[data-open-attachment]');
          if (media) {
            media.click();
            return true;
          }
          const quoted = msg.quote;
          if (!quoted || msg.deleted) return false;
          void chat.reveal(conversationId, messageId(quoted.authorId, quoted.sentAt), {
            focus: true,
          });
          return true;
        },
      });
      return act.runMessageAction(action, ctx, 'command');
    };
  });
  useLayoutEffect(() => rows.registerActions(id, (action) => actions.current(action)), [rows, id]);
  // WebKitGTK can take focus off a row without a blur (a resize that relays the list out): the row
  // must not keep its keyboard highlight once focus turns up anywhere else.
  useEffect(() => {
    if (!focused) return;
    const onFocusIn = (e: FocusEvent) => {
      if (e.target instanceof Node && row.current?.contains(e.target)) return;
      setFocused(false);
      if (entered) rows.enter(null);
    };
    document.addEventListener('focusin', onFocusIn, true);
    return () => {
      document.removeEventListener('focusin', onFocusIn, true);
    };
  }, [focused, entered, rows]);
  // Entering moves focus to the first control (the hover bar once it has mounted).
  useEffect(() => {
    if (!entered || !row.current) return;
    const frame = requestAnimationFrame(() => {
      if (row.current?.contains(document.activeElement) && document.activeElement !== row.current)
        return;
      const target = row.current ? firstControl(row.current) : null;
      target?.focus();
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [entered]);

  // A message deleted for everyone while the reader is in its bar (or its reaction picker): the
  // buttons go with the content, and focus goes back to the row, as Esc would, not to the page.
  // Only when focus was in the row (or its picker) until then: not after the reader clicked or
  // tabbed elsewhere.
  const deleted = m?.deleted === true;
  // The reaction picker open when the chat stops taking reactions (blocked, or left, meanwhile)
  // goes the same way: it closes, and focus in it goes to the row.
  const reactGone = pickerOpen && perms !== undefined && !perms.canReact;
  useEffect(() => {
    if (reactGone) setPickerOpen(false);
  }, [reactGone]);
  const focusHere = useRef(false);
  useLayoutEffect(() => {
    if (!(focused || entered || pickerOpen)) {
      focusHere.current = false;
      return undefined;
    }
    const inside = (n: EventTarget | null) =>
      n instanceof Element &&
      (!!row.current?.contains(n) || (pickerOpen && !!n.closest('[role="dialog"]')));
    focusHere.current = inside(document.activeElement);
    const onFocusIn = (e: FocusEvent) => {
      focusHere.current = inside(e.target);
    };
    const onPointerDown = (e: Event) => {
      if (!inside(e.target)) focusHere.current = false;
    };
    document.addEventListener('focusin', onFocusIn, true);
    document.addEventListener('pointerdown', onPointerDown, true);
    return () => {
      document.removeEventListener('focusin', onFocusIn, true);
      document.removeEventListener('pointerdown', onPointerDown, true);
    };
  }, [focused, entered, pickerOpen]);
  useLayoutEffect(() => {
    if (!(deleted || reactGone) || !focusHere.current) return;
    const at = document.activeElement;
    if (at && at !== document.body) return;
    rows.enter(null);
    row.current?.focus();
  }, [deleted, reactGone, rows]);
  // The bar going while focus is in it (an edit starts, the message is deleted): focus goes to the
  // row, never to the page; focus the user put elsewhere is left (`focusHere`, as above).
  const hadBar = useRef(false);
  useLayoutEffect(() => {
    const hasBar = row.current?.querySelector(HOVER_BAR) != null;
    const at = document.activeElement;
    if (hadBar.current && !hasBar && focusHere.current && (!at || at === document.body)) {
      rows.enter(null);
      row.current?.focus();
    }
    hadBar.current = hasBar;
  });

  if (!m || !perms) return null;
  const name = nameFor(m.authorId);
  const picker = pickerOpen && !m.deleted && perms.canReact;
  const active = (hovered && !touch) || focused || menuOpen || contextOpen || picker;
  const mentionsMe = selfId !== null && m.authorId !== selfId && mentionsContact(m, selfId);
  const pending = isPendingMessageId(m.id) && m.status === 'pending';
  const labelId = `${domId}-label`;
  const bodyId = `${domId}-body`;

  const menu = () =>
    buildMessageMenu(app, chat, m, {
      openPicker: () => {
        pickerFromKey.current = false;
        setPickerOpen(true);
      },
      requestDelete: dialog.confirmDelete,
      openDetails: dialog.openDetails,
      requestEndPoll: dialog.requestEndPoll,
      requestPin: dialog.requestPin,
      openStickerPack: dialog.openStickerPack,
      openCustomEmoji: dialog.openCustomEmoji,
    });
  const leaveRow = () => {
    rows.enter(null);
    row.current?.focus();
  };
  // After a save or a cancel the user goes on writing (Discord, Signal Desktop); with Vim's
  // navigation on, the composer is never taken unasked and the list keeps focus (M11).
  const editDone = () => {
    if (conversationFocusPolicyActive()) leaveRow();
    else {
      rows.enter(null);
      chat.focusComposer();
    }
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (e.target !== e.currentTarget) {
      // Escape steps out of an entered row — unless it just closed a menu or
      // popover. (A tooltip also "handles" Escape, but shouldn't cost a press.)
      if (e.key === 'Escape' && entered && !overlayOwnsKeys(document)) {
        e.preventDefault();
        leaveRow();
      }
      return;
    }
    if (e.defaultPrevented) return;
    // Decided now, not when the row last rendered: an edit window may have closed since.
    const live = act.permissionsFor(app, m);
    // Ctrl+Shift (or Meta+Shift) on this very key press skips the delete question; Shift alone
    // does not (the key event is the one reliable source of the modifiers: no listener runs for a
    // row whose bar is not showing).
    const quick = isQuickDelete(e);
    const ctx = actionContext(m, live, {
      requestDelete: quick ? dialog.runDelete : dialog.confirmDelete,
    });
    const run = (action: act.MessageActionId) => act.runMessageAction(action, ctx, 'command');
    const key = e.key.toLowerCase();
    // Signal Desktop's shortcut for forwarding the focused message.
    if (quick && key === 's') {
      if (!act.messageActionEnabled('forward', live, m)) return;
      run('forward');
      e.preventDefault();
      return;
    }
    if (quick && key === 'delete') {
      e.preventDefault();
      run('delete');
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (key === 'enter' && !editing) {
      rows.enter(id);
      setFocused(true);
      e.preventDefault();
      return;
    }
    // Backspace deletes nothing (only Delete does) but stays the row's, as it always was.
    if (key === 'backspace') {
      e.preventDefault();
      return;
    }
    const action = Object.hasOwn(KEY_ACTIONS, key) ? KEY_ACTIONS[key] : undefined;
    if (!action) return;
    // One of the row's keys is always handled, even when the action is refused (an edit says why):
    // it must not fall through to the composer as text.
    e.preventDefault();
    run(action);
  };

  // The row's own context menu replaces the bar (and the time tooltip) while it's open. A row only
  // selected from the keyboard shows no bar, which would cover the message above; Enter steps in
  // and brings it (M9).
  const barWanted =
    (hovered && !touch) || (focused && !rowFocus) || entered || menuOpen || contextOpen || picker;
  const showBar = barWanted && !editing && m.kind === 'normal' && !touch && !contextOpen;
  const article = (
    <div
      ref={row}
      className={styles.row}
      role="article"
      aria-labelledby={labelId}
      aria-describedby={bodyId}
      aria-keyshortcuts="Enter R E Plus Delete Control+Shift+Delete Control+Shift+S"
      data-snowdrop="message"
      data-oneline={oneLine ? '' : undefined}
      data-continuation={continuation && !oneLine ? '' : undefined}
      data-mention={mentionsMe ? '' : undefined}
      data-reply-target={replyTarget ? '' : undefined}
      data-pending={pending ? '' : undefined}
      data-failed={perms.failed ? '' : undefined}
      data-flash={flash ? '' : undefined}
      data-message-active={active ? '' : undefined}
      // The roving tab stop (j/k, gg/G land here): a stable marker that
      // doesn't depend on `:focus-visible` (see MessageItem.module.css).
      data-current={tabStop ? '' : undefined}
      data-roving-item
      data-message-id={m.id}
      tabIndex={tabStop ? 0 : -1}
      onPointerEnter={(e) => {
        if (e.pointerType === 'mouse') rows.setHovered(id);
      }}
      onPointerMove={(e) => {
        // Re-claims hover after a scroll moved another row under the pointer.
        if (e.pointerType === 'mouse' && !hovered) rows.setHovered(id);
        longPress.onPointerMove(e);
      }}
      onPointerLeave={() => {
        rows.leave(id);
      }}
      onPointerDown={longPress.onPointerDown}
      onPointerUp={longPress.onPointerUp}
      onPointerCancel={longPress.onPointerCancel}
      onContextMenu={(e) => {
        // On touch the long-press sheet replaces the browser's own menu.
        if (touch) e.preventDefault();
      }}
      onFocus={(e) => {
        if (e.target === e.currentTarget) rows.setActive(id);
        setRowFocus(e.target === e.currentTarget);
        // Keyboard focus inside the row shows the hover bar; a mouse click inside the row doesn't pin it, but
        // focus inside the bar itself (a clicked button) keeps it, whatever the pointer does.
        setFocused(e.target.matches(':focus-visible') || e.target.closest(HOVER_BAR) !== null);
      }}
      onBlur={(e) => {
        if (e.currentTarget.contains(e.relatedTarget)) return;
        setFocused(false);
        setRowFocus(false);
        if (entered) rows.enter(null);
      }}
      onKeyDown={onKeyDown}
    >
      <VisuallyHidden id={labelId}>
        {`${name}, ${formatClock(m.sentAt, { clock24h })}${m.editedAt !== undefined ? ', edited' : ''}`}
      </VisuallyHidden>
      {/* First in DOM order so Enter → Tab reaches it before the content. */}
      {showBar && (
        <HoverBar
          message={m}
          actions={actionContext(m, perms, { requestDelete: dialog.runDelete })}
          pickerOpen={picker}
          onPickerOpenChange={(open) => {
            if (open) pickerFromKey.current = false;
            setPickerOpen(open);
          }}
          pickerReturnFocus={() => {
            const fromKey = pickerFromKey.current;
            pickerFromKey.current = false;
            // A message deleted under the picker: the row, whichever of this and the effect above runs first.
            return fromKey || ((m.deleted || !perms.canReact) && focusHere.current)
              ? row.current
              : null;
          }}
          menuOpen={menuOpen}
          onMenuOpenChange={setMenuOpen}
          menu={menu}
          onReact={(emoji) => {
            act.react(app, m, emoji);
          }}
        />
      )}
      {m.quote && !m.deleted && (
        <div className={styles.quote}>
          <QuoteHeader
            quote={m.quote}
            nameFor={nameFor}
            conversationId={conversationId}
            {...(quotedDeleted ? { deleted: deletedText(quotedDeleted, selfId, nameFor) } : {})}
            onJump={() => {
              const quoted = m.quote;
              if (quoted)
                void chat.reveal(conversationId, messageId(quoted.authorId, quoted.sentAt), {
                  focus: true,
                });
            }}
          />
        </div>
      )}
      <MessageContent
        message={m}
        conversationId={conversationId}
        nameFor={nameFor}
        selfId={selfId}
        showAvatars={showAvatars}
        oneLine={oneLine}
        continuation={continuation}
        editing={editing}
        pending={pending}
        menuOpen={contextOpen}
        bodyId={bodyId}
        onEditDone={editDone}
        onViewPollVotes={dialog.openPollVotes}
        onOpenStickerPack={hasStickers ? dialog.openStickerPack : undefined}
      />
    </div>
  );

  // Always wrapped, and switched off on touch: a different tree above the breakpoint would build
  // the row again when the window crosses it, closing its photo viewer and dropping its focus.
  return (
    <PortalOwnerProvider value={m.id}>
      <ContextMenu
        entries={menu}
        onOpenChange={setContextOpen}
        label="Message actions"
        disabled={touch}
      >
        {article}
      </ContextMenu>
      {touch && <MessageActionSheet open={sheetOpen} onOpenChange={setSheetOpen} entries={menu} />}
      {touch && picker && (
        // No hover bar to anchor to on touch: the full picker comes up as a sheet.
        <Drawer side="bottom" open onOpenChange={setPickerOpen} label="Add reaction">
          <EmojiPicker
            autoFocus={false}
            onSelect={(emoji) => {
              setPickerOpen(false);
              act.react(app, m, emoji);
            }}
          />
        </Drawer>
      )}
      {dialogs}
    </PortalOwnerProvider>
  );
});
