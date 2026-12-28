import { ChartBar, Ellipsis, FileUp, Mic, Smile, Sticker } from 'lucide-react';
import { memo, useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { useStore } from 'zustand';
import { CoreCommand, NavCommand } from '@/core/commands';
import type { ConversationId, ConversationView } from '@/core/domain';
import { messagesSelectors, uiSelectors } from '@/core/stores';
import {
  setConversationFocusResolver,
  useBackendFeature,
  useKeybindLabel,
  useObservableList,
  useSnowdrop,
} from '@/ui/hooks';
import { useConversationView } from '@/ui/features/conversation';
import {
  DropdownMenu,
  EmojiPickerPopover,
  IconButton,
  Slot,
  type MenuEntry,
} from '@/ui/primitives';
import { useChatController } from '../ChatController';
import * as act from '../message/actions';
import { CustomEmojiPanel } from './CustomEmojiPanel';
import { AttachmentTray } from './AttachmentTray';
import { ComposerLinkPreview } from './ComposerLinkPreview';
import { PollCreateDialog } from './PollCreateDialog';
import { emptyPollDraft, pollDraftsOf, pollDraftStarted, type PollDraft } from './pollDraft';
import { ReplyBar } from './ReplyBar';
import { StickerPicker } from './StickerPicker';
import { TypingLine } from './TypingLine';
import { useVoiceRecorder } from '../voice/useVoiceRecorder';
import { VoiceDraftBar, VoiceRecorderBar } from '../voice/VoiceBars';
import { useAutocompleteField } from './useAutocompleteField';
import { useAutoGrow } from './useAutoGrow';
import { useEditHint } from './useEditHint';
import { useComposer } from './useComposer';
import { useEditGuard } from './useEditGuard';
import { useComposerSurface } from './useComposerSurface';
import { usePasteFiles } from './usePasteFiles';
import { useTypeToFocus } from './useTypeToFocus';
import styles from './Composer.module.css';

/** The message composer for one conversation (remounted per conversation). */
export const Composer = memo(function Composer({
  conversationId,
}: {
  conversationId: ConversationId;
}) {
  const conversation = useConversationView(conversationId);
  if (!conversation) return null;
  return <ComposerInner key={conversationId} conversation={conversation} />;
});

function ComposerInner({ conversation }: { conversation: ConversationView }) {
  const app = useSnowdrop();
  const { stores, commands } = app;
  const chat = useChatController();
  const conversationId = conversation.id;
  const state = useComposer(conversation);
  const { text, setText } = state;
  const onPaste = usePasteFiles(state.addFiles, () => app.readClipboardFiles, state.setError);
  const replyTo = useStore(stores.ui, uiSelectors.replyTo(conversationId));
  const enterToSend = useStore(stores.settings, (s) => s.behaviour.enterToSend);
  const textarea = useRef<HTMLTextAreaElement>(null);
  // The same element as state, for what must follow it across the voice recorder's remounts.
  const [textareaEl, setTextareaEl] = useState<HTMLTextAreaElement | null>(null);
  /** The field is to have the focus as soon as it is back from under a voice message. */
  const focusNext = useRef(false);
  const bindTextarea = useCallback((el: HTMLTextAreaElement | null) => {
    textarea.current = el;
    setTextareaEl(el);
    if (el && focusNext.current) {
      focusNext.current = false;
      el.focus();
    }
  }, []);
  const takeEditHint = useEditHint(textareaEl);
  const fileInput = useRef<HTMLInputElement>(null);
  const [field, setField] = useState<HTMLDivElement | null>(null);
  const [emojiOpen, setEmojiOpen] = useState(false);
  const [stickersOpen, setStickersOpen] = useState(false);
  const [pollOpen, setPollOpen] = useState(false);
  // Kept per chat while the app runs (closing the dialog or switching chats doesn't lose a poll
  // half typed), and forgotten once sent.
  const parkedPolls = pollDraftsOf(stores.ui);
  const [pollDraft, setPollDraftState] = useState<PollDraft>(
    () => parkedPolls.get(conversationId) ?? emptyPollDraft(),
  );
  const setPollDraft = (next: PollDraft) => {
    setPollDraftState(next);
    if (pollDraftStarted(next)) parkedPolls.set(conversationId, next);
    else parkedPolls.delete(conversationId);
  };
  // Polls are offered in groups only, as Signal Desktop does (a one-to-one poll is behind a flag there).
  const canPoll = conversation.kind === 'group' && app.send.capabilities.polls;
  // Only backends with stickers get the button.
  const canSendStickers = useBackendFeature('stickers');
  const accessories = useObservableList(app.registries.composerAccessories);
  // An accessory may describe the field's state (Vim's mode) on this id (ComposerSlotProps).
  const descriptionId = useId();
  const syncCaret = useRef<() => void>(() => undefined);
  const suggestions = useComposerSurface({
    textarea: textareaEl,
    id: conversationId,
    setText,
    syncCaret: () => {
      syncCaret.current();
    },
    submit: () => {
      void state.submit();
    },
    leave: () => {
      leave();
    },
  });

  /**
   * Escape in the field and on a recording that waits here, also from Vim's Normal mode: back to
   * the messages, with the draft kept. That is the message being answered, or else the newest one.
   * With nothing written the reply is over; otherwise Escape on the messages drops it. An empty
   * draft marks an unread chat read.
   */
  const leave = () => {
    const ui = stores.ui.getState();
    // The field, not `text`: a key layer may have just edited it in this tick.
    const empty = (textarea.current?.value ?? text) === '' && state.attachments.length === 0;
    const answered = ui.replyTo[conversationId];
    if (answered) {
      if (empty) ui.setReplyTo(conversationId, null);
      const list = chat.navigation;
      if (list) {
        if (!list.focusMessage(answered))
          void chat.reveal(conversationId, answered, { focus: true });
        return;
      }
    } else if (empty) {
      const unread = stores.conversations.getState().unread[conversationId]?.count ?? 0;
      if (unread > 0 || conversation.markedUnread === true)
        void commands.execute(CoreCommand.MarkRead);
    }
    void commands.execute(NavCommand.FocusLatestMessage).then((ok) => {
      if (!ok) textarea.current?.blur();
    });
  };

  const field_ = useAutocompleteField({
    textarea,
    anchor: field,
    text,
    setText,
    memberIds: conversation.memberIds,
    conversationId: conversation.id,
    onMention: state.addMention,
    slash: true,
    suggestions,
  });
  const { replace } = field_;
  useEffect(() => {
    syncCaret.current = field_.syncCaret;
  });
  useAutoGrow(textarea, text);
  useTypeToFocus(textarea);

  const focus = useCallback(() => {
    textarea.current?.focus();
  }, []);

  /** For what the field takes the place of. */
  const focusWhenBack = () => {
    if (textarea.current) focus();
    else focusNext.current = true;
  };

  useEditGuard(conversationId, focus);

  const voice = useVoiceRecorder({
    onRecorded: (recording, outcome, limit) => {
      if (outcome === 'send') {
        focusWhenBack();
        void state.sendVoiceNote(recording);
        return;
      }
      state.addVoiceNote(recording);
      if (limit) state.setError('Recording stopped at the one hour limit. Send it or cancel.');
    },
    onError: (message) => {
      state.setError(message);
    },
    onDiscarded: focusWhenBack,
  });
  const voiceDraft =
    state.attachments.length === 1 && state.attachments[0]?.voiceNote === true
      ? state.attachments[0]
      : undefined;
  const recording = voice.phase !== 'idle';
  // As in Signal Desktop: the record button stands in while there is nothing to send.
  const canRecord = text === '' && state.attachments.length === 0 && !recording;
  const recordShortcut = useKeybindLabel(CoreCommand.RecordVoiceNote);
  // The registered handle reads these at call time, so it never needs re-registering.
  const voiceRef = useRef({ voice, state, text, recording });
  useEffect(() => {
    voiceRef.current = { voice, state, text, recording };
  });
  const addFiles = useCallback((files: readonly File[]) => {
    const { state: current, recording: busy } = voiceRef.current;
    if (busy) current.setError('A voice message must have only one attachment.');
    else current.addFiles(files);
  }, []);
  const startVoiceNote = useCallback(() => {
    const { voice: v, state: current, text: draft } = voiceRef.current;
    if (draft !== '') return;
    if (current.attachments.length > 0) {
      current.setError('A voice message must have only one attachment.');
      return;
    }
    v.start();
  }, []);
  useEffect(
    () => chat.registerComposer({ conversationId, addFiles, focus, startVoiceNote }),
    [chat, conversationId, addFiles, focus, startVoiceNote],
  );
  // Navigating to this conversation (switcher, profile "Message") lands in the composer.
  useEffect(
    () => setConversationFocusResolver((id) => (id === conversationId ? textarea.current : null)),
    [conversationId],
  );

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (field_.onKeyDown(e)) return;
    if (e.key === 'Enter') {
      const sends = enterToSend ? !e.shiftKey : e.shiftKey || e.ctrlKey || e.metaKey;
      if (sends) {
        e.preventDefault();
        void state.submit();
      }
      return;
    }
    if (
      e.key === 'ArrowUp' &&
      text === '' &&
      state.attachments.length === 0 &&
      !e.shiftKey &&
      !e.altKey &&
      // Mod+↑ is the quick reply key, not this one.
      !e.ctrlKey &&
      !e.metaKey
    ) {
      // The newest message the edit rules allow (never a sticker, a voice note or one too old).
      const last = messagesSelectors.newestWhere(
        conversationId,
        (m) => act.permissionsFor(app, m).canEdit,
      )(stores.messages.getState());
      if (last) {
        e.preventDefault();
        act.startEdit(app, last);
        void chat.reveal(conversationId, last.id);
      }
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      leave();
    }
  };

  // One menu holds everything that isn't the text itself: a file, a poll (groups) and a voice message.
  const moreEntries = (): MenuEntry[] => [
    {
      kind: 'item',
      id: 'upload',
      label: 'Upload a file',
      icon: <FileUp size={16} />,
      onSelect: () => fileInput.current?.click(),
    },
    ...(canPoll
      ? [
          {
            kind: 'item' as const,
            id: 'poll',
            label: 'Poll',
            icon: <ChartBar size={16} />,
            onSelect: () => {
              setPollOpen(true);
            },
          },
        ]
      : []),
    ...(canRecord
      ? [
          {
            kind: 'item' as const,
            id: 'voice',
            label: 'Voice message',
            icon: <Mic size={16} />,
            ...(recordShortcut ? { hint: recordShortcut } : {}),
            onSelect: voice.start,
          },
        ]
      : []),
  ];

  const placeholder =
    conversation.kind === 'group'
      ? `Message #${conversation.title}`
      : `Message @${conversation.title}`;

  return (
    <div className={styles.composer} data-snowdrop="composer" data-pane-title="message">
      {state.error && (
        <p className={styles.error} role="alert">
          {state.error}
        </p>
      )}
      <div
        className={styles.shell}
        data-tui-bare
        data-reply={replyTo ? '' : undefined}
        data-link-preview={state.linkPreview.url ? '' : undefined}
      >
        {replyTo && (
          <ReplyBar
            conversationId={conversationId}
            messageId={replyTo}
            onCancel={() => {
              stores.ui.getState().setReplyTo(conversationId, null);
              focus();
            }}
          />
        )}
        <ComposerLinkPreview view={state.linkPreview} />
        <div className={styles.box} data-tui-bare ref={setField}>
          {voice.phase !== 'idle' ? (
            <VoiceRecorderBar
              phase={voice.phase}
              levels={voice.levels}
              startedAt={voice.startedAt}
              onCancel={() => {
                focusWhenBack();
                voice.cancel();
              }}
              onSend={() => {
                voice.finish('send');
              }}
            />
          ) : voiceDraft?.previewUrl ? (
            <VoiceDraftBar
              playKey={`draft:${voiceDraft.id}`}
              url={voiceDraft.previewUrl}
              levels={voiceDraft.levels ?? []}
              duration={voiceDraft.duration ?? 0}
              onCancel={() => {
                focusWhenBack();
                state.removeAttachment(voiceDraft.id);
              }}
              onSend={() => {
                focusWhenBack();
                void state.submit();
              }}
              onLeave={leave}
            />
          ) : (
            <>
              <AttachmentTray
                attachments={state.attachments}
                onRemove={(id) => {
                  state.removeAttachment(id);
                  // The button that was pressed goes with the file: keep the user in the composer.
                  focus();
                }}
              />
              <div className={styles.field}>
                <input
                  ref={fileInput}
                  type="file"
                  multiple
                  hidden
                  tabIndex={-1}
                  onChange={(e) => {
                    state.addFiles([...(e.target.files ?? [])]);
                    e.target.value = '';
                    focus();
                  }}
                />
                <textarea
                  ref={bindTextarea}
                  className={styles.input}
                  rows={1}
                  value={text}
                  placeholder={placeholder}
                  aria-label={placeholder}
                  aria-describedby={accessories.length > 0 ? descriptionId : undefined}
                  {...field_.inputProps}
                  spellCheck
                  onChange={(e) => {
                    setText(e.target.value, takeEditHint(e.target));
                    field_.syncCaret();
                  }}
                  onSelect={field_.syncCaret}
                  onKeyDown={onKeyDown}
                  data-snowdrop="composer-input"
                  onPaste={onPaste}
                />
                <Slot
                  name="composer.accessories"
                  entries={accessories}
                  props={{ conversationId, descriptionId }}
                  className={styles.accessories}
                />
                {canSendStickers && (
                  <StickerPicker
                    conversationId={conversationId}
                    open={stickersOpen}
                    onOpenChange={setStickersOpen}
                    onPick={(sticker) => {
                      void state.sendSticker(sticker);
                    }}
                    onCloseFocus={focus}
                  >
                    <IconButton
                      label="Stickers"
                      icon={<Sticker />}
                      className={styles.button}
                      active={stickersOpen}
                    />
                  </StickerPicker>
                )}
                <EmojiPickerPopover
                  customContent={
                    <CustomEmojiPanel
                      onSelect={(insert) => {
                        const el = textarea.current;
                        const start = el?.selectionStart ?? text.length;
                        const end = el?.selectionEnd ?? text.length;
                        replace(start, end, insert);
                        setEmojiOpen(false);
                        requestAnimationFrame(focus);
                      }}
                    />
                  }
                  open={emojiOpen}
                  onOpenChange={(open) => {
                    setEmojiOpen(open);
                    if (!open) requestAnimationFrame(focus);
                  }}
                  onSelect={(emoji) => {
                    const el = textarea.current;
                    const start = el?.selectionStart ?? text.length;
                    const end = el?.selectionEnd ?? text.length;
                    replace(start, end, emoji);
                  }}
                  side="top"
                  align="end"
                >
                  <IconButton
                    label="Emoji"
                    icon={<Smile />}
                    className={styles.button}
                    active={emojiOpen}
                  />
                </EmojiPickerPopover>
                <DropdownMenu entries={moreEntries} side="top" align="end" label="More options">
                  <IconButton label="More options" icon={<Ellipsis />} className={styles.button} />
                </DropdownMenu>
              </div>
            </>
          )}
        </div>
      </div>
      {pollOpen && (
        <PollCreateDialog
          draft={pollDraft}
          onDraftChange={setPollDraft}
          // Opened from the More menu, but done here: back to the message box, not the menu's button.
          returnFocus={() => textarea.current}
          onSend={(poll) => {
            setPollOpen(false);
            setPollDraft(emptyPollDraft());
            requestAnimationFrame(focus);
            void state.sendPoll(poll);
          }}
          onClose={() => {
            setPollOpen(false);
            requestAnimationFrame(focus);
          }}
        />
      )}
      {field_.popover}
      <TypingLine conversationId={conversationId} />
    </div>
  );
}
