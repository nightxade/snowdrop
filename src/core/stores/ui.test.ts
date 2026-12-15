import { describe, expect, it } from 'vitest';
import type { MessageId } from '@/core/domain';
import { conversationIdFor, makeMessage } from '@/core/domain/testing';
import {
  createUiStore,
  HOME,
  MAX_TOASTS,
  PER_CONVERSATION_STATE,
  uiSelectors,
  type UiState,
} from './ui';

describe('uiStore view state of Settings and zoom', () => {
  it('starts with the theme picker collapsed and remembers it opened', () => {
    const store = createUiStore();
    expect(store.getState().themesOpen).toBe(false);
    store.getState().setThemesOpen(true);
    expect(store.getState().themesOpen).toBe(true);
    store.getState().setThemesOpen(false);
    expect(store.getState().themesOpen).toBe(false);
  });

  it('shows a zoom level as a new notice each time, and clears it', () => {
    const store = createUiStore();
    expect(store.getState().zoomNotice).toBeNull();
    store.getState().showZoomNotice(110);
    const first = store.getState().zoomNotice;
    expect(first?.percent).toBe(110);
    store.getState().showZoomNotice(110);
    // The same level again is still a new notice (its timer restarts).
    expect(store.getState().zoomNotice?.id).not.toBe(first?.id);
    store.getState().hideZoomNotice();
    expect(store.getState().zoomNotice).toBeNull();
  });
});

describe('uiStore', () => {
  it('remembers the selected conversation per space', () => {
    const store = createUiStore();
    const a = conversationIdFor('a');
    const b = conversationIdFor('b');
    store.getState().selectConversation(a);
    store.getState().selectConversation(b, 'space-1');
    expect(uiSelectors.selectedConversation(store.getState())).toBe(b);
    store.getState().selectSpace(HOME);
    expect(uiSelectors.selectedConversation(store.getState())).toBe(a);
  });

  it('does not count a chat under Settings as looked at, but one under a small dialog is', () => {
    const store = createUiStore();
    const a = conversationIdFor('a');
    store.getState().selectConversation(a);
    const viewing = () => uiSelectors.viewing(a)(store.getState());
    expect(viewing()).toBe(true);
    store.getState().openModal({ type: 'newMessage' });
    expect(viewing()).toBe(true);
    store.getState().openModal({ type: 'settings' });
    expect(viewing()).toBe(false);
    store.getState().closeModal();
    expect(viewing()).toBe(true);
    store.getState().setScrolledUp(a, true);
    expect(viewing()).toBe(false);
    store.getState().setScrolledUp(a, false);
    store.getState().setWindowFocused(false);
    expect(viewing()).toBe(false);
  });

  it('does not count a chat under a registered full-screen overlay as looked at', () => {
    const store = createUiStore();
    const a = conversationIdFor('a');
    store.getState().selectConversation(a);
    const viewing = () => uiSelectors.viewing(a)(store.getState());
    const first = store.getState().coverChat();
    const second = store.getState().coverChat();
    expect(viewing()).toBe(false);
    first();
    first();
    expect(viewing()).toBe(false);
    second();
    expect(viewing()).toBe(true);
  });

  it('keeps the typed text of an edit that gives way to the edit of another message', () => {
    const ui = createUiStore();
    const conversationId = conversationIdFor('a');
    const first = { conversationId, messageId: 'm-1' as MessageId };
    const second = { conversationId, messageId: 'm-2' as MessageId };
    ui.getState().setEditing(first);
    ui.getState().setEditDraft('typed in the first');
    ui.getState().setEditing(second);
    expect(ui.getState().editing).toMatchObject({ messageId: 'm-2' });
    expect(ui.getState().editing?.draft).toBeUndefined();
    ui.getState().setEditDraft('typed in the second');
    const before = ui.getState().editing?.session;
    // Back to the first: it reopens with its text, in a session of its own, and the second keeps its text.
    ui.getState().setEditing(first);
    expect(ui.getState().editing).toMatchObject({ messageId: 'm-1', draft: 'typed in the first' });
    expect(ui.getState().editing?.session).not.toBe(before);
    ui.getState().setEditing(second);
    expect(ui.getState().editing).toMatchObject({ messageId: 'm-2', draft: 'typed in the second' });
    // Closing an edit (save, cancel) drops it rather than parking it.
    ui.getState().setEditing(null);
    ui.getState().setEditing(first);
    expect(ui.getState().editing?.draft).toBe('typed in the first');
    ui.getState().setEditing(null);
    expect(ui.getState().parkedDrafts).toEqual({});
  });

  it('closes an edit keeping its typed text, and just closes one with none', () => {
    const ui = createUiStore();
    const conversationId = conversationIdFor('a');
    const target = { conversationId, messageId: 'm-1' as MessageId };
    ui.getState().closeEditingKeepingDraft();
    expect(ui.getState().editing).toBeNull();
    // Nothing typed: closed, nothing kept.
    ui.getState().setEditing(target);
    ui.getState().closeEditingKeepingDraft();
    expect(ui.getState().editing).toBeNull();
    expect(ui.getState().parkedDrafts).toEqual({});
    // Typed text comes back when the message is edited again.
    ui.getState().setEditing(target);
    ui.getState().setEditDraft('typed');
    ui.getState().closeEditingKeepingDraft();
    expect(ui.getState().editing).toBeNull();
    ui.getState().setEditing(target);
    expect(ui.getState().editing).toMatchObject({ messageId: 'm-1', draft: 'typed' });
  });

  it('caps the toast queue', () => {
    let n = 0;
    const store = createUiStore(() => `t${++n}`);
    for (let i = 0; i < MAX_TOASTS + 2; i++)
      store.getState().pushToast({ message: `m${i}`, kind: 'info', source: 'core' });
    expect(store.getState().toasts).toHaveLength(MAX_TOASTS);
    expect(store.getState().toasts[0]?.message).toBe('m2');
    store.getState().dismissToast('t3');
    expect(store.getState().toasts.map((t) => t.id)).toEqual(['t4', 't5', 't6']);
  });

  it('gives every edit of the same message a session of its own', () => {
    const ui = createUiStore();
    const target = {
      conversationId: conversationIdFor('a'),
      messageId: 'm-1' as MessageId,
    };
    ui.getState().setEditing(target);
    const first = ui.getState().editing?.session;
    ui.getState().setEditing(null);
    ui.getState().setEditing(target);
    const second = ui.getState().editing?.session;
    expect(first).toBeDefined();
    expect(second).toBeDefined();
    expect(second).not.toBe(first);
    // A caller that passes its session keeps it.
    ui.getState().setEditing({ ...target, session: second! });
    expect(ui.getState().editing?.session).toBe(second);
  });

  describe('an edit left behind by switching chats', () => {
    const a = conversationIdFor('a');
    const b = conversationIdFor('b');
    const target = { conversationId: a, messageId: 'm-1' as MessageId };

    it('comes back with its text when its chat is opened again', () => {
      const ui = createUiStore();
      ui.getState().selectConversation(a);
      ui.getState().setEditing(target);
      ui.getState().setEditDraft('typed so far');
      ui.getState().setEditMentions([{ id: 'x', label: '@X' }]);
      const before = ui.getState().editing?.session;
      ui.getState().selectConversation(b);
      expect(ui.getState().editing).toBeNull();
      ui.getState().selectConversation(a);
      expect(ui.getState().editing).toMatchObject({
        messageId: 'm-1',
        draft: 'typed so far',
        mentions: [{ id: 'x', label: '@X' }],
      });
      // A new session, so the editor takes focus again.
      expect(ui.getState().editing?.session).not.toBe(before);
      expect(ui.getState().parkedEdits).toEqual({});
    });

    it('is dropped when nothing was typed, and stays when the same chat is opened again', () => {
      const ui = createUiStore();
      ui.getState().selectConversation(a);
      ui.getState().setEditing(target);
      ui.getState().selectConversation(a);
      expect(ui.getState().editing).toMatchObject({ messageId: 'm-1' });
      ui.getState().selectConversation(b);
      ui.getState().selectConversation(a);
      expect(ui.getState().editing).toBeNull();
    });
  });

  describe('a conversation that is gone for good', () => {
    const a = conversationIdFor('gone-a');
    const b = conversationIdFor('gone-b');
    const fill = (ui: ReturnType<typeof createUiStore>) => {
      const m = makeMessage({ conversationId: a, authorId: 'x', sentAt: 1000, seq: 1 });
      ui.getState().selectConversation(a);
      ui.getState().setEditing({ conversationId: a, messageId: m.id });
      ui.getState().setEditDraft('half typed');
      ui.getState().setReplyTo(a, m.id, m);
      ui.getState().setScrollAnchor(a, { messageId: m.id, offset: 3, atBottom: false });
      ui.getState().setUnreadMarker(a, 4);
      ui.getState().setScrolledUp(a, true);
      ui.getState().selectConversation(b); // parks the edit
      ui.getState().setEditing({ conversationId: b, messageId: 'other' as MessageId });
      ui.getState().selectConversation(a);
      ui.getState().setEditing({ conversationId: a, messageId: 'second' as MessageId });
      ui.getState().setEditDraft('second typed');
      ui.getState().setEditing({ conversationId: a, messageId: m.id }); // parks 'second'
      ui.getState().setEditDraft('first again');
      ui.getState().selectConversation(b);
    };

    it('loses all its per-conversation state, and the editor does not come back', () => {
      const ui = createUiStore();
      fill(ui);
      const keep = conversationIdFor('keep');
      ui.getState().setUnreadMarker(keep, 9);
      ui.getState().deselectConversation(a);
      ui.getState().selectConversation(a);
      const s = ui.getState();
      expect(s.editing).toBeNull();
      expect(s.replyTo[a]).toBeUndefined();
      expect(s.replySource[a]).toBeUndefined();
      expect(s.scrollAnchors[a]).toBeUndefined();
      expect(s.unreadMarkers[a]).toBeUndefined();
      expect(s.scrolledUp[a]).toBeUndefined();
      expect(s.parkedEdits[a]).toBeUndefined();
      expect(Object.keys(s.parkedDrafts).filter((k) => k.startsWith(`${a}|`))).toEqual([]);
      expect(s.unreadMarkers[keep]).toBe(9);
    });

    it('closes an edit that is open in it', () => {
      const ui = createUiStore();
      ui.getState().selectConversation(a);
      ui.getState().setEditing({ conversationId: a, messageId: 'm' as MessageId });
      ui.getState().deselectConversation(a);
      expect(ui.getState().editing).toBeNull();
    });

    it('covers every per-conversation map the store has', () => {
      const ui = createUiStore();
      const state = ui.getState() as unknown as Record<string, unknown>;
      // Anything that is a plain map in the state must be cleared per conversation or be known
      // not to be keyed by one; a new map falls in neither and fails here.
      const notKeyedByConversation = [
        'selectedConversationBySpace',
        'modal',
        'revealRequest',
        'editing',
        'parkedDrafts',
      ];
      const maps = Object.entries(state)
        .filter(([, v]) => typeof v === 'object' && v !== null && !Array.isArray(v))
        .map(([k]) => k);
      const known: readonly string[] = [...PER_CONVERSATION_STATE, ...notKeyedByConversation];
      expect(maps.filter((k) => !known.includes(k))).toEqual([]);
      expect(PER_CONVERSATION_STATE.every((k) => k in (state as unknown as UiState))).toBe(true);
    });
  });
});
