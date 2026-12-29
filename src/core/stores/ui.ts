/**
 * Ephemeral view state. Lives in a store (not component state) so commands,
 * keybinds and plugins can drive navigation without touching React.
 */
import { createStore, type StoreApi } from 'zustand/vanilla';
import type { ConversationId, Message, MessageId } from '@/core/domain';
import { createNonce } from '@/core/lib';
import type { SpaceId } from './spaces';

/** Pseudo space id for Home (all DMs + unassigned groups). */
export const HOME = 'home';
/** `HOME` or a SpaceId. */
export type SpaceSelection = SpaceId;

export interface ModalState {
  type: string;
  props?: Record<string, unknown>;
}

export interface EditingTarget {
  conversationId: ConversationId;
  messageId: MessageId;
  /**
   * The editor's text, kept here (not in the row) so it survives the row
   * being virtualised away and back. Undefined until the user types.
   */
  draft?: string;
  /**
   * Mentions picked while editing, kept beside the draft for the same reason.
   * Undefined until one is picked (the editor then starts from the message's own).
   */
  mentions?: readonly { id: string; label: string }[];
  /** The link whose preview card the user removed while editing (kept for the same reason). */
  dismissedPreview?: string;
  /** Unique per edit started (never reused, even after the edit closes), so the editor autofocuses once per edit, not on remount. */
  session?: number;
}

export type ToastKind = 'info' | 'success' | 'error';

export interface Toast {
  id: string;
  message: string;
  kind: ToastKind;
  /** Plugin id or "core", shown for attribution. */
  source: string;
  /** A button on the toast (Undo): runs `run`, then the toast closes. */
  action?: { label: string; run: () => void };
}

/** Oldest toasts are dropped beyond this, so a chatty plugin can't flood the screen. */
export const MAX_TOASTS = 4;

/** A jump to a message asked for from outside the chat column (global search). */
export interface RevealRequest {
  conversationId: ConversationId;
  messageId: MessageId;
}

export interface UiState {
  selectedSpace: SpaceSelection;
  /** Last opened conversation per space, so switching spaces feels like switching servers. */
  selectedConversationBySpace: Record<SpaceSelection, ConversationId>;
  memberListOpen: boolean;
  modal: ModalState | null;
  replyTo: Record<ConversationId, MessageId>;
  /**
   * The message each reply is to, as it was when last seen: the quote and the reply bar need it
   * after the message has left the loaded window (scrolled far away, or its window closed).
   */
  replySource: Record<ConversationId, Message>;
  editing: EditingTarget | null;
  /**
   * Edits with typed text whose chat was left: opening that chat again reopens the editor with
   * the text. Only until the app closes (like the open edit itself).
   */
  parkedEdits: Record<ConversationId, EditingTarget>;
  /**
   * Edits with typed text that gave way to an edit of another message: editing that message again
   * reopens it with the text (keyed by chat and message; only until the app closes).
   */
  parkedDrafts: Record<string, EditingTarget>;
  windowFocused: boolean;
  /**
   * How many full-screen overlays that hide the chat are open (the photo viewer, Settings): the chat
   * behind one is not being looked at (N4). Each overlay registers itself with `coverChat`.
   */
  covers: number;
  /** Consumed (and cleared) by the chat column, which owns the message list. */
  revealRequest: RevealRequest | null;
  toasts: Toast[];
  /**
   * The space whose "Archived chats" view the sidebar shows, or null. Held here so the view
   * survives the sidebar moving into the navigation drawer and back.
   */
  archiveOpenIn: string | null;
  /**
   * Read-cursor snapshot taken when a conversation is opened. The "new
   * messages" divider uses this, so auto-marking read while the user looks at
   * the conversation doesn't make the divider jump or vanish.
   */
  unreadMarkers: Record<ConversationId, number>;
  /**
   * Conversations whose message list is scrolled away from the newest
   * message (or shows a detached window). Incoming messages there are not
   * "seen", so the sync engine doesn't auto-mark them read. Absent = the
   * bottom is visible.
   */
  scrolledUp: Record<ConversationId, true>;
  /**
   * A sign-out is under way. The flow clears the saved backend choice
   * early (it has to reach storage before the vault is removed), and the
   * app root would otherwise react by swapping to the Welcome screen and
   * unmounting the dialog that reports the flow's progress and errors. While
   * this is set the root keeps showing the running backend.
   */
  signingOut: boolean;
  /** The "Link again" screen is shown in place of the app. */
  relinking: boolean;
  /** Settings → Appearance: whether the theme picker is expanded (view state, not a setting). */
  themesOpen: boolean;
  /** The zoom level to flash on screen after a zoom key or wheel step; each one is new (`id`). */
  zoomNotice: { percent: number; id: number } | null;

  setThemesOpen(open: boolean): void;
  showZoomNotice(percent: number): void;
  hideZoomNotice(): void;
  selectSpace(space: SpaceSelection): void;
  selectConversation(conversationId: ConversationId, space?: SpaceSelection): void;
  /** Makes `space` show the conversation as its open one, without going there. */
  rememberConversation(conversationId: ConversationId, space: SpaceSelection): void;
  /**
   * The conversation is gone for good (deleted here or on the phone): no space has it open any
   * more, and everything held for it goes (see `PER_CONVERSATION_STATE`), the open editor included.
   */
  deselectConversation(conversationId: ConversationId): void;
  toggleMemberList(open?: boolean): void;
  openModal(modal: ModalState): void;
  closeModal(): void;
  /** Opens the conversation (in `space`) and asks its list to scroll to the message. */
  requestReveal(request: RevealRequest, space?: SpaceSelection): void;
  clearRevealRequest(): void;
  setReplyTo(conversationId: ConversationId, messageId: MessageId | null, source?: Message): void;
  setEditing(target: EditingTarget | null): void;
  /**
   * Closes the open edit without losing what was typed: with a typed draft it is kept for when
   * that message is edited again (as when another message's edit starts); without one it is
   * just closed. No-op when nothing is being edited.
   */
  closeEditingKeepingDraft(): void;
  /** Drops the text kept for `edit`, unless the message was edited again since. */
  forgetParkedEdit(edit: EditingTarget): void;
  /** Updates the open editor's text (no-op when nothing is being edited). */
  setEditDraft(draft: string): void;
  /** Replaces the open editor's picked mentions (no-op when nothing is being edited). */
  setEditMentions(mentions: readonly { id: string; label: string }[]): void;
  /** Records that the open editor's preview card for `url` was removed (no-op when not editing). */
  dismissEditPreview(url: string): void;
  setWindowFocused(focused: boolean): void;
  /** A full-screen overlay opened over the chat; call the returned function once when it closes. */
  coverChat(): () => void;
  setUnreadMarker(conversationId: ConversationId, seq: number | null): void;
  setScrolledUp(conversationId: ConversationId, scrolledUp: boolean): void;
  setSigningOut(signingOut: boolean): void;
  setRelinking(relinking: boolean): void;
  setArchiveOpenIn(space: string | null): void;
  /** A space is gone: forget the chat that was open there and its archive view. */
  forgetSpace(space: string): void;
  pushToast(toast: Omit<Toast, 'id'>): string;
  dismissToast(id: string): void;
}

/**
 * Every state map keyed by conversation id. `deselectConversation` drops a gone chat from each, so
 * a key added here is cleaned up (and a map missing here fails the store's test).
 * `editing` and `parkedDrafts` (keyed by chat and message) are handled beside them.
 */
export const PER_CONVERSATION_STATE = [
  'replyTo',
  'replySource',
  'parkedEdits',
  'unreadMarkers',
  'scrolledUp',
] as const satisfies readonly (keyof UiState)[];

const without = (map: object, id: string): object =>
  Object.fromEntries(Object.entries(map).filter(([key]) => key !== id));

const draftKey = (t: EditingTarget): string => `${t.conversationId}|${t.messageId}`;

export type UiStore = StoreApi<UiState>;

export function createUiStore(newId: () => string = () => createNonce('toast')): UiStore {
  // Never reset: closing an edit must not make the next edit of the same message look like the
  // one before it (the editor autofocuses once per session).
  let editSessions = 0;
  let zoomNotices = 0;
  return createStore<UiState>()((set, get) => ({
    selectedSpace: HOME,
    selectedConversationBySpace: {},
    memberListOpen: true,
    modal: null,
    revealRequest: null,
    replyTo: {},
    replySource: {},
    editing: null,
    parkedEdits: {},
    parkedDrafts: {},
    windowFocused: true,
    covers: 0,
    toasts: [],
    archiveOpenIn: null,
    unreadMarkers: {},
    scrolledUp: {},
    signingOut: false,
    relinking: false,
    themesOpen: false,
    zoomNotice: null,

    setThemesOpen: (themesOpen) => {
      set({ themesOpen });
    },
    showZoomNotice: (percent) => {
      set({ zoomNotice: { percent, id: ++zoomNotices } });
    },
    hideZoomNotice: () => {
      set({ zoomNotice: null });
    },
    selectSpace: (selectedSpace) => {
      set({ selectedSpace });
    },
    selectConversation: (conversationId, space) => {
      set((s) => {
        const target = space ?? s.selectedSpace;
        // An edit with typed text waits for its chat; the chat being opened gets its own back.
        const leaving = s.editing && s.editing.conversationId !== conversationId ? s.editing : null;
        const { [conversationId]: back, ...others } = s.parkedEdits;
        const parkedEdits =
          leaving?.draft === undefined ? others : { ...others, [leaving.conversationId]: leaving };
        const editing =
          s.editing?.conversationId === conversationId
            ? s.editing
            : back
              ? { ...back, session: ++editSessions }
              : null;
        return {
          parkedEdits,
          selectedSpace: target,
          selectedConversationBySpace: {
            ...s.selectedConversationBySpace,
            [target]: conversationId,
          },
          editing,
        };
      });
    },
    rememberConversation: (conversationId, space) => {
      set((s) =>
        s.selectedConversationBySpace[space] === conversationId
          ? s
          : {
              selectedConversationBySpace: {
                ...s.selectedConversationBySpace,
                [space]: conversationId,
              },
            },
      );
    },
    deselectConversation: (conversationId) => {
      set((s) => {
        const forgotten: Partial<UiState> = {};
        for (const key of PER_CONVERSATION_STATE) {
          if (conversationId in s[key])
            Object.assign(forgotten, { [key]: without(s[key], conversationId) });
        }
        const draftsOfIt = Object.keys(s.parkedDrafts).filter((k) =>
          k.startsWith(`${conversationId}|`),
        );
        if (draftsOfIt.length > 0) {
          forgotten.parkedDrafts = Object.fromEntries(
            Object.entries(s.parkedDrafts).filter(([k]) => !draftsOfIt.includes(k)),
          );
        }
        if (s.editing?.conversationId === conversationId) forgotten.editing = null;
        if (s.revealRequest?.conversationId === conversationId) forgotten.revealRequest = null;
        const open = Object.entries(s.selectedConversationBySpace);
        if (open.some(([, id]) => id === conversationId)) {
          forgotten.selectedConversationBySpace = Object.fromEntries(
            open.filter(([, id]) => id !== conversationId),
          );
        }
        return Object.keys(forgotten).length === 0 ? s : forgotten;
      });
    },
    toggleMemberList: (open) => {
      set((s) => ({ memberListOpen: open ?? !s.memberListOpen }));
    },
    openModal: (modal) => {
      set({ modal });
    },
    closeModal: () => {
      set({ modal: null });
    },
    requestReveal: (request, space) => {
      get().selectConversation(request.conversationId, space);
      set({ revealRequest: request });
    },
    clearRevealRequest: () => {
      set({ revealRequest: null });
    },
    setReplyTo: (conversationId, messageId, source) => {
      set((s) => {
        const { [conversationId]: _previous, ...rest } = s.replyTo;
        const { [conversationId]: _previousSource, ...restSource } = s.replySource;
        return {
          replyTo: messageId === null ? rest : { ...rest, [conversationId]: messageId },
          replySource:
            messageId !== null && source?.id === messageId
              ? { ...restSource, [conversationId]: source }
              : restSource,
        };
      });
    },
    setEditing: (editing) => {
      // Every edit started gets a session of its own, for the app's lifetime (autofocus once per
      // edit); a caller that passes `session` keeps its draft's session.
      set((s) => {
        if (editing === null) return { editing: null };
        const open = s.editing;
        const same =
          open?.conversationId === editing.conversationId && open.messageId === editing.messageId;
        // Another message's edit starts: the open one keeps its typed text for when it is edited again.
        const { [draftKey(editing)]: back, ...rest } = s.parkedDrafts;
        const leaving = open && !same && open.draft !== undefined ? open : null;
        const parkedDrafts = leaving ? { ...rest, [draftKey(leaving)]: leaving } : rest;
        const fresh = editing.session === undefined && editing.draft === undefined;
        const target = fresh && back ? back : editing;
        return {
          parkedDrafts,
          editing: {
            ...target,
            session: fresh && back ? ++editSessions : (editing.session ?? ++editSessions),
          },
        };
      });
    },
    closeEditingKeepingDraft: () => {
      set((s) => {
        const open = s.editing;
        if (!open) return s;
        return {
          editing: null,
          ...(open.draft !== undefined
            ? { parkedDrafts: { ...s.parkedDrafts, [draftKey(open)]: open } }
            : {}),
        };
      });
    },
    forgetParkedEdit: (edit) => {
      set((s) => {
        const { [draftKey(edit)]: draft, ...parkedDrafts } = s.parkedDrafts;
        const { [edit.conversationId]: open, ...parkedEdits } = s.parkedEdits;
        return {
          ...(draft?.session === edit.session ? { parkedDrafts } : {}),
          ...(open?.session === edit.session ? { parkedEdits } : {}),
        };
      });
    },
    setEditDraft: (draft) => {
      set((s) => (s.editing ? { editing: { ...s.editing, draft } } : s));
    },
    dismissEditPreview: (url) => {
      set((s) => (s.editing ? { editing: { ...s.editing, dismissedPreview: url } } : s));
    },
    setEditMentions: (mentions) => {
      set((s) => (s.editing ? { editing: { ...s.editing, mentions } } : s));
    },
    setWindowFocused: (windowFocused) => {
      set({ windowFocused });
    },
    coverChat: () => {
      set((s) => ({ covers: s.covers + 1 }));
      let released = false;
      return () => {
        if (released) return;
        released = true;
        set((s) => ({ covers: Math.max(0, s.covers - 1) }));
      };
    },
    setUnreadMarker: (conversationId, seq) => {
      set((s) => {
        const { [conversationId]: _previous, ...rest } = s.unreadMarkers;
        return { unreadMarkers: seq === null ? rest : { ...rest, [conversationId]: seq } };
      });
    },
    setScrolledUp: (conversationId, scrolledUp) => {
      set((s) => {
        if ((s.scrolledUp[conversationId] === true) === scrolledUp) return s;
        const { [conversationId]: _previous, ...rest } = s.scrolledUp;
        return { scrolledUp: scrolledUp ? { ...rest, [conversationId]: true } : rest };
      });
    },
    setRelinking: (relinking) => {
      set({ relinking });
    },
    setSigningOut: (signingOut) => {
      set({ signingOut });
    },
    setArchiveOpenIn: (space) => {
      set({ archiveOpenIn: space });
    },
    forgetSpace: (space) => {
      set((s) => {
        const forgotten: Partial<UiState> = {};
        if (space in s.selectedConversationBySpace) {
          forgotten.selectedConversationBySpace = Object.fromEntries(
            Object.entries(s.selectedConversationBySpace).filter(([key]) => key !== space),
          );
        }
        if (s.archiveOpenIn === space) forgotten.archiveOpenIn = null;
        return Object.keys(forgotten).length === 0 ? s : forgotten;
      });
    },
    pushToast: (toast) => {
      const id = newId();
      set((s) => ({ toasts: [...s.toasts, { ...toast, id }].slice(-MAX_TOASTS) }));
      return id;
    },
    dismissToast: (id) => {
      set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
    },
  }));
}

/** Modals that cover the whole window: the chat behind one is not being looked at (N4). */
const FULL_SCREEN_MODALS: readonly string[] = ['settings'];

/** Whether a full-screen overlay (Settings, or one registered with `coverChat`) covers the chat. */
const chatCovered = (s: UiState): boolean =>
  s.covers > 0 || (s.modal !== null && FULL_SCREEN_MODALS.includes(s.modal.type));

export const uiSelectors = {
  chatCovered,
  /**
   * The one notion of "the user is looking at this chat": the window has focus, the chat is the open
   * one, nothing covers it, and its newest messages are on screen (the list reports scrolling away).
   * Notifications, read receipts and read-on-arrival all ask this.
   */
  viewing: (id: ConversationId) => (s: UiState) =>
    s.windowFocused &&
    !chatCovered(s) &&
    (s.selectedConversationBySpace[s.selectedSpace] ?? null) === id &&
    s.scrolledUp[id] !== true,
  /** Whether the text typed in an editor that closed is kept for when its message is edited again. */
  isEditParked: (edit: EditingTarget) => (s: UiState) =>
    s.parkedDrafts[draftKey(edit)]?.session === edit.session ||
    s.parkedEdits[edit.conversationId]?.session === edit.session,
  selectedSpace: (s: UiState) => s.selectedSpace,
  selectedConversation: (s: UiState): ConversationId | null =>
    s.selectedConversationBySpace[s.selectedSpace] ?? null,
  memberListOpen: (s: UiState) => s.memberListOpen,
  modal: (s: UiState) => s.modal,
  revealRequest: (s: UiState) => s.revealRequest,
  replyTo: (id: ConversationId) => (s: UiState) => s.replyTo[id] ?? null,
  editing: (s: UiState) => s.editing,
  toasts: (s: UiState) => s.toasts,
  unreadMarker: (id: ConversationId) => (s: UiState) => s.unreadMarkers[id],
  scrolledUp: (id: ConversationId) => (s: UiState) => s.scrolledUp[id] === true,
};
