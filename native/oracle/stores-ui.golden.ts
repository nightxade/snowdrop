import { test } from 'vitest';
import type { ConversationId, MessageId } from '@/core/domain';
import { makeMessage } from '@/core/domain/testing';
import { createUiStore, uiSelectors, type UiState, type UiStore } from '@/core/stores/ui';
import { golden, Random } from './golden';

const CHATS = ['group:a', 'group:b', 'dm:c'] as ConversationId[];
const PLACES = ['home', 's1', 's2'];
const MESSAGES = ['m-1', 'm-2', 'm-3'] as MessageId[];

type Op =
  | { op: 'select'; chat: ConversationId; space: string | null }
  | { op: 'edit'; chat: ConversationId; msg: MessageId }
  | { op: 'draft' | 'toast'; text: string }
  | { op: 'selectSpace' | 'forget'; space: string }
  | { op: 'remember'; chat: ConversationId; space: string }
  | { op: 'deselect'; chat: ConversationId }
  | { op: 'members'; open: boolean | null }
  | { op: 'modal'; type: string }
  | { op: 'closeModal' | 'stopEdit' | 'closeKeeping' | 'cover' | 'hideZoom' }
  | { op: 'reply'; chat: ConversationId; msg: MessageId | null; source: MessageId | null }
  | { op: 'mentions'; label: string }
  | { op: 'preview'; url: string }
  | { op: 'focus' | 'signingOut' | 'relinking' | 'themes'; on: boolean }
  | { op: 'uncover' | 'dismiss'; n: number }
  | { op: 'marker'; chat: ConversationId; seq: number | null }
  | { op: 'scrolled'; chat: ConversationId; on: boolean }
  | { op: 'archive'; space: string | null }
  | { op: 'zoom'; percent: number };

function maker(random: Random): () => Op {
  const chat = () => random.pick(CHATS);
  const msg = () => random.pick(MESSAGES);
  const place = () => random.pick(PLACES);
  const maybePlace = () => (random.chance(0.5) ? place() : null);
  const on = () => random.chance(0.5);
  const edit = (): Op => ({ op: 'edit', chat: chat(), msg: msg() });
  const draft = (): Op => ({ op: 'draft', text: random.pick(['', 'typed', 'more']) });
  const select = (): Op => ({ op: 'select', chat: chat(), space: maybePlace() });
  const makers: (() => Op)[] = [
    select,
    select,
    edit,
    edit,
    draft,
    draft,
    () => ({ op: 'selectSpace', space: place() }),
    () => ({ op: 'remember', chat: chat(), space: place() }),
    () => ({ op: 'deselect', chat: chat() }),
    () => ({ op: 'members', open: random.chance(0.5) ? on() : null }),
    () => ({ op: 'modal', type: random.pick(['settings', 'shortcuts']) }),
    () => ({ op: 'closeModal' }),
    () => ({ op: 'reply', chat: chat(), msg: on() ? msg() : null, source: on() ? msg() : null }),
    () => ({ op: 'stopEdit' }),
    () => ({ op: 'closeKeeping' }),
    () => ({ op: 'mentions', label: random.pick(['@X', '@Y']) }),
    () => ({ op: 'preview', url: 'https://example.org' }),
    () => ({ op: 'focus', on: on() }),
    () => ({ op: 'cover' }),
    () => ({ op: 'uncover', n: random.int(0, 3) }),
    () => ({ op: 'marker', chat: chat(), seq: on() ? random.int(1, 9) : null }),
    () => ({ op: 'scrolled', chat: chat(), on: on() }),
    () => ({ op: 'signingOut', on: on() }),
    () => ({ op: 'relinking', on: on() }),
    () => ({ op: 'themes', on: on() }),
    () => ({ op: 'archive', space: maybePlace() }),
    () => ({ op: 'forget', space: random.pick(['s1', 's2']) }),
    () => ({ op: 'toast', text: random.pick(['a', 'b', 'c']) }),
    () => ({ op: 'dismiss', n: random.int(0, 5) }),
    () => ({ op: 'zoom', percent: random.pick([90, 100, 110]) }),
    () => ({ op: 'hideZoom' }),
  ];
  return () => random.pick(makers)();
}

function apply(store: UiStore, releases: (() => void)[], o: Op): void {
  const s = store.getState();
  switch (o.op) {
    case 'select':
      s.selectConversation(o.chat, o.space ?? undefined);
      break;
    case 'selectSpace':
      s.selectSpace(o.space);
      break;
    case 'remember':
      s.rememberConversation(o.chat, o.space);
      break;
    case 'deselect':
      s.deselectConversation(o.chat);
      break;
    case 'members':
      s.toggleMemberList(o.open ?? undefined);
      break;
    case 'modal':
      s.openModal({ type: o.type });
      break;
    case 'closeModal':
      s.closeModal();
      break;
    case 'reply':
      s.setReplyTo(
        o.chat,
        o.msg,
        o.source === null
          ? undefined
          : { ...makeMessage({ conversationId: o.chat, authorId: 'x', sentAt: 1 }), id: o.source },
      );
      break;
    case 'edit': {
      // What the edit action does.
      const open = s.editing;
      if (open?.conversationId === o.chat && open.messageId === o.msg) {
        const { session: _spent, ...same } = open;
        s.setEditing(same);
      } else s.setEditing({ conversationId: o.chat, messageId: o.msg });
      break;
    }
    case 'stopEdit':
      s.setEditing(null);
      break;
    case 'closeKeeping':
      s.closeEditingKeepingDraft();
      break;
    case 'draft':
      s.setEditDraft(o.text);
      break;
    case 'mentions':
      s.setEditMentions([{ id: 'x', label: o.label }]);
      break;
    case 'preview':
      s.dismissEditPreview(o.url);
      break;
    case 'focus':
      s.setWindowFocused(o.on);
      break;
    case 'cover':
      releases.push(s.coverChat());
      break;
    case 'uncover': {
      const [release] = releases.splice(o.n % Math.max(1, releases.length), 1);
      release?.();
      break;
    }
    case 'marker':
      s.setUnreadMarker(o.chat, o.seq);
      break;
    case 'scrolled':
      s.setScrolledUp(o.chat, o.on);
      break;
    case 'signingOut':
      s.setSigningOut(o.on);
      break;
    case 'relinking':
      s.setRelinking(o.on);
      break;
    case 'themes':
      s.setThemesOpen(o.on);
      break;
    case 'archive':
      s.setArchiveOpenIn(o.space);
      break;
    case 'forget':
      s.forgetSpace(o.space);
      break;
    case 'toast':
      s.pushToast({ message: o.text, kind: 'info', source: 'core' });
      break;
    case 'dismiss':
      s.dismissToast(s.toasts[o.n % Math.max(1, s.toasts.length)]?.id ?? '0');
      break;
    case 'zoom':
      s.showZoomNotice(o.percent);
      break;
    case 'hideZoom':
      s.hideZoomNotice();
      break;
  }
}

const edit = (t: UiState['editing'] & object) => ({
  chat: t.conversationId,
  msg: t.messageId,
  draft: t.draft ?? null,
  mentions: t.mentions?.map((m) => m.label) ?? null,
  preview: t.dismissedPreview ?? null,
  session: t.session,
});

function seen(s: UiState) {
  return {
    space: s.selectedSpace,
    open: s.selectedConversationBySpace,
    members: s.memberListOpen,
    modal: s.modal?.type ?? null,
    editing: s.editing ? edit(s.editing) : null,
    themes: s.themesOpen,
    signingOut: s.signingOut,
    relinking: s.relinking,
    archive: s.archiveOpenIn,
    zoom: s.zoomNotice ? [s.zoomNotice.percent, s.zoomNotice.id] : null,
    toasts: s.toasts.map((t) => [Number(t.id), t.message]),
    covered: uiSelectors.chatCovered(s),
    chats: CHATS.map((c) => ({
      reply: s.replyTo[c] ?? null,
      source: s.replySource[c]?.id ?? null,
      parked: s.parkedEdits[c] ? edit(s.parkedEdits[c]) : null,
      marker: s.unreadMarkers[c] ?? null,
      scrolled: uiSelectors.scrolledUp(c)(s),
      viewing: uiSelectors.viewing(c)(s),
    })),
    drafts: Object.keys(s.parkedDrafts)
      .sort()
      .map((key) => edit(s.parkedDrafts[key]!)),
  };
}

test('ui operations', () => {
  const random = new Random(61);
  const make = maker(random);
  const runs = Array.from({ length: 150 }, () => random.list(5, 40, make));
  golden('core', 'stores_ui', runs, (run) => {
    let n = 0;
    const store = createUiStore(() => String(++n));
    const releases: (() => void)[] = [];
    return run.map((o) => {
      apply(store, releases, o);
      return seen(store.getState());
    });
  });
});
