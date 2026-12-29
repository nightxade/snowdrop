import { defineExtension } from '../types';
import { defineSettings } from '../settings';

/** The most a keyword list may hold (the setting's `maxLength`). */
export const KEYWORDS_MAX_LENGTH = 1000;

// Scripts written without spaces between words: a keyword there matches inside a run of text.
const UNSPACED =
  /^[\p{scx=Han}\p{scx=Hiragana}\p{scx=Katakana}\p{scx=Thai}\p{scx=Lao}\p{scx=Khmer}\p{scx=Myanmar}]$/u;
const WORD = '[\\p{L}\\p{N}]';

/** One keyword's RegExp, built once (a bounded cache); null for a blank keyword. */
const compiled = new Map<string, RegExp | null>();
function regexFor(raw: string): RegExp | null {
  const key = raw.trim().toLowerCase();
  if (compiled.has(key)) return compiled.get(key) ?? null;
  let re: RegExp | null = null;
  if (key) {
    // A boundary is needed at an end only where the keyword is in a script that uses spaces.
    const first = /^./su.exec(key)?.[0] ?? '';
    const last = /.$/su.exec(key)?.[0] ?? '';
    const before = UNSPACED.test(first) ? '' : `(?<!${WORD})`;
    const after = UNSPACED.test(last) ? '' : `(?!${WORD})`;
    re = new RegExp(`${before}${key.replace(/[.*+?^${}()|[\]\\]/gu, '\\$&')}${after}`, 'gu');
  }
  if (compiled.size >= 500) compiled.clear();
  compiled.set(key, re);
  return re;
}

/**
 * Where a keyword occurs in `text`, as `[start, end)` offsets: whole words, except that a keyword
 * in a script written without spaces (Han, kana, Thai, Lao, Khmer, Myanmar) matches as a substring.
 */
export function keywordSpans(text: string, keyword: string): [number, number][] {
  const re = regexFor(keyword);
  if (!re) return [];
  return [...text.toLowerCase().matchAll(re)].map((m) => [m.index, m.index + m[0].length]);
}

/** Case-insensitive match (see `keywordSpans`); returns the first keyword found. */
export function matchKeyword(text: string, keywords: readonly string[]): string | null {
  const lower = text.toLowerCase();
  for (const raw of keywords) {
    const re = regexFor(raw);
    if (re && lower.search(re) !== -1) return raw.trim();
  }
  return null;
}

// The setting's text split once per value, not once per message per render.
let lastRaw: string | null = null;
let lastList: string[] = [];
function keywordList(raw: string): string[] {
  if (raw !== lastRaw) {
    lastRaw = raw;
    lastList = raw.split(',');
  }
  return lastList;
}

import type { ConversationId, Message } from '@/core/domain';
import { uiSelectors } from '@/core/stores';
import type { ComponentLike, MessageSlotProps } from '../registries';

export interface KeywordAlertsUi {
  /**
   * Builds the decoration shown next to the author of a matching message.
   * Receives the matcher so the component stays in sync with the settings.
   */
  highlight?: (matcher: (message: Message) => string | null) => ComponentLike<MessageSlotProps>;
  /** Builds what marks the keyword in the text of a matching message; it is in every message's row. */
  underline?: (matcher: (message: Message) => string | null) => ComponentLike<MessageSlotProps>;
  /** CSS injected while highlighting is on (e.g. tinting the matching row). */
  highlightCss?: string;
}

/**
 * Keyword Alerts. Headless by default (toast + notification booster); the
 * app passes the UI half (a decoration component) so core stays React-free.
 */
export function createKeywordAlertsPlugin(ui: KeywordAlertsUi = {}) {
  return defineExtension({
    id: 'keyword-alerts',
    name: 'Keyword Alerts',
    description:
      'Get notified when someone says a word you care about, even in muted or mentions-only conversations.',
    authors: ['snowdrop'],
    tags: ['notifications', 'messages'],
    settings: defineSettings({
      keywords: {
        type: 'string',
        label: 'Keywords',
        description:
          'Comma-separated words or phrases (up to 1000 characters). Matching ignores case. Chinese, Japanese, Thai, Lao, Khmer and Burmese words match inside a run of text.',
        default: '',
        maxLength: KEYWORDS_MAX_LENGTH,
        placeholder: 'deploy, lunch, climbing',
      },
      highlight: {
        type: 'boolean',
        label: 'Highlight matching messages',
        description: 'Tints matching messages and shows the keyword next to the author.',
        default: true,
      },
      toast: {
        type: 'boolean',
        label: 'In-app toast',
        description: 'Also show a toast inside Snowdrop when a keyword comes up.',
        default: true,
      },
    }),
    start(ctx) {
      const selfId = () => ctx.stores.session.getState().self?.id;
      const matcher = (message: Message): string | null => {
        if (message.authorId === selfId() || message.kind !== 'normal' || message.deleted)
          return null;
        return matchKeyword(message.body, keywordList(ctx.settings.get('keywords')));
      };
      ctx.notifications.addBooster((message) => {
        const hit = matcher(message);
        return hit ? `Keyword “${hit}”` : null;
      });
      // Same rule as desktop notifications: nothing for what you're looking at.
      const viewing = (id: string) =>
        uiSelectors.viewing(id as ConversationId)(ctx.stores.ui.getState());
      ctx.backend.onMessage((message, { live }) => {
        if (!ctx.settings.get('toast')) return;
        // Replayed messages are old news, as for desktop notifications: the initial sync, and the
        // backlog the daemon drains while the catch-up hold is on.
        if (!live || ctx.stores.session.getState().notificationsHeld) return;
        const hit = matcher(message);
        if (!hit || viewing(message.conversationId)) return;
        const conv = ctx.stores.conversations.getState().byId[message.conversationId];
        ctx.toast(`“${hit}” mentioned in ${conv?.title ?? 'a conversation'}`, 'info');
      });

      // Highlight UI follows its setting live.
      let undo: (() => void)[] = [];
      const sync = (on: boolean) => {
        for (const fn of undo) fn();
        undo = [];
        if (!on) return;
        if (ui.highlight) undo.push(ctx.messages.addDecoration('keyword', ui.highlight(matcher)));
        if (ui.underline) undo.push(ctx.messages.addAccessory('underline', ui.underline(matcher)));
        if (ui.highlightCss) undo.push(ctx.styles.inject(ui.highlightCss, 'highlight'));
      };
      sync(ctx.settings.get('highlight'));
      let last = ctx.settings.get('highlight');
      ctx.settings.subscribe((values) => {
        if (values.highlight !== last) sync((last = values.highlight));
      });
    },
  });
}

export const keywordAlertsPlugin = createKeywordAlertsPlugin();
