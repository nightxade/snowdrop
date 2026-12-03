import { useCallback, useEffect, useRef, useState } from 'react';
import type { ConversationView } from '@/core/domain';
import { localSelectors } from '@/core/stores';
import { useSnowdrop } from '@/ui/hooks';
import {
  pickMention,
  reconcileMentions,
  resolveEditRange,
  restoresMentions,
  type EditHint,
  type MentionToken,
  type StashedMention,
} from './mentionTokens';

/**
 * The composer's draft for one conversation: the text (persisted per conversation, and
 * announced as typing) and its mention tokens.
 */
export function useDraft(conversation: ConversationView, setError: (error: string | null) => void) {
  const { stores, send } = useSnowdrop();
  const conversationId = conversation.id;
  const [text, setTextState] = useState(() =>
    localSelectors.draft(conversationId)(stores.local.getState()),
  );
  // Only the mentions picked from the list are mentions: they are kept with the draft, never
  // worked out again from the text (a typed "@Name" is plain text).
  const [tokens, setTokensState] = useState<MentionToken[]>(() => [
    ...(localSelectors.draftMentions(conversationId)(stores.local.getState()) ?? []),
  ]);
  // `stash`: mentions removed from the text, kept for this draft only so undo, paste or retyping
  // brings them back.
  const live = useRef<{ text: string; tokens: MentionToken[]; stash: readonly StashedMention[] }>({
    text,
    tokens,
    stash: [],
  });
  const setTokens = useCallback(
    (next: MentionToken[]) => {
      live.current.tokens = next;
      setTokensState(next);
      stores.local.getState().setDraftMentions(conversationId, next);
    },
    [stores, conversationId],
  );
  const setText = useCallback(
    (next: string, hint?: EditHint) => {
      const prev = live.current.text;
      live.current.text = next;
      setTextState(next);
      setError(null);
      stores.local.getState().setDraft(conversationId, next);
      // Nothing left to mention: a mention picked earlier must not turn a retyped name into one.
      if (next === '') {
        live.current.stash = [];
        setTokens([]);
      } else {
        // A mention deleted or edited in the text loses its token (kept aside in case the text
        // comes back), so a later pick of a person with the same name is that person's.
        const held = { tokens: live.current.tokens, stash: live.current.stash };
        const kept = reconcileMentions(
          prev,
          next,
          held,
          resolveEditRange(prev, next, hint),
          restoresMentions(hint),
        );
        live.current.stash = kept.stash;
        if (kept.tokens !== held.tokens) setTokens([...kept.tokens]);
      }
      void send.setTyping(conversationId, next.trim() !== '');
    },
    [stores, send, conversationId, setError, setTokens],
  );

  useEffect(
    () => () => {
      void send.setTyping(conversationId, false);
    },
    [send, conversationId],
  );

  /**
   * Puts back the words a send that did not go out took, never over newer input: the stored draft
   * is what counts (this composer may be a new one by now, with the chat reopened and typed in).
   */
  const restoreDraft = (draft: { text: string; tokens: MentionToken[] }) => {
    if (draft.text === '' || localSelectors.draft(conversationId)(stores.local.getState()) !== '')
      return;
    // Not `setText`: that would also clear the error that says why it came back.
    live.current.text = draft.text;
    setTextState(draft.text);
    stores.local.getState().setDraft(conversationId, draft.text);
    setTokens(draft.tokens);
  };

  return {
    text,
    setText,
    tokens,
    setTokens,
    /** `at`: where the label starts in the current text (the text already holds it). */
    addMention: (token: MentionToken, at: number) => {
      const picked = pickMention(
        { tokens: live.current.tokens, stash: live.current.stash },
        token,
        live.current.text,
        at,
      );
      live.current.stash = picked.stash;
      setTokens([...picked.tokens]);
    },
    restoreDraft,
  };
}
