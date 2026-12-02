import { ArrowLeft, LoaderCircle, Send } from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { useStore } from 'zustand';
import { isMacPlatform } from '@/core/commands';
import {
  composableContacts,
  initialsFor,
  isForwardable,
  MAX_FORWARD_TARGETS,
  messageRequestState,
  type ConversationId,
  type Message,
  type MessageId,
} from '@/core/domain';
import {
  selectConversationViews,
  sessionSelectors,
  UNKNOWN_CONTACT_NAME,
  localOrganisation,
} from '@/core/stores';
import { conversationFocusTarget, useSnowdrop } from '@/ui/hooks';
import { ConversationAvatar, formatPhone, PersonAvatar } from '@/ui/features/conversation';
import { Button, Kbd, Modal, VisuallyHidden } from '@/ui/primitives';
import {
  CommandPalette,
  CommandPaletteInput,
  CommandPaletteList,
  CommandPaletteRows,
  highlight,
  type PaletteRow,
} from '@/ui/primitives/CommandPalette';
import { ForwardPreview } from './ForwardPreview';
import { readPreviewImage, useForwardMedia } from './media';
import {
  buildForwardTargets,
  draftHasContent,
  draftOf,
  draftWithEdit,
  previewStillApplies,
  searchForwardTargets,
  type ForwardDraft,
  type ForwardEdit,
  type ForwardFileRef,
  type ForwardTarget,
  type TargetMatch,
} from './model';
import { forwardToTargets, type ForwardItem } from './send';
import styles from './forward.module.css';

export interface ForwardDialogProps {
  /** The conversation the messages are in. */
  conversationId: ConversationId;
  messageIds: readonly MessageId[];
  onClose: () => void;
}

interface Failure {
  /** The chats it did go to. */
  sent: string[];
  /** How many messages there were, for a chat that got only some of them. */
  total: number;
  failed: { id: ConversationId; title: string; reason: string; got: number }[];
}

const plural = (n: number, one: string, other: string) => `${n} ${n === 1 ? one : other}`;

/** "Mira", "Mira and Jon", "Mira, Jon and 1 more". */
function nameList(names: readonly string[]): string {
  if (names.length <= 2) return names.join(' and ');
  return `${names.slice(0, 2).join(', ')} and ${names.length - 2} more`;
}

/**
 * Forward to: pick up to five chats (search by name or number, Enter picks,
 * ↑/↓ move), then send. A single message that can be changed (Signal
 * Desktop's rule: not a sticker or a voice message) goes through a second step
 * first, where its text can be edited and files or the link preview taken out.
 * Received files are fetched before anything is sent, with the reason shown for
 * one that can't be. Each chat gets its own ordinary send, so it appears there
 * with a normal pending / failed state and Retry.
 */
export function ForwardDialog({ conversationId, messageIds, onClose }: ForwardDialogProps) {
  const app = useSnowdrop();
  const { stores } = app;
  const contactsById = useStore(stores.contacts, (s) => s.byId);
  const byId = useStore(stores.conversations, (s) => s.byId);
  const local = useStore(stores.local, (s) => localOrganisation(s.conversations));
  const acceptedChats = useStore(stores.local, (s) => s.acceptedChats);
  const self = useStore(stores.session, sessionSelectors.self);
  const selfId = self?.id ?? null;

  // Only what the user changed is state; the rest follows the messages as they are now (an edit
  // that arrives while the dialog is open is what gets forwarded). A message that leaves the
  // window meanwhile is kept as it last was.
  const [edits, setEdits] = useState<Record<string, ForwardEdit>>({});
  const windowById = useStore(stores.messages, (s) => s.windows[conversationId]?.byId);
  const [lastSeen, setLastSeen] = useState<Record<string, Message>>(() => {
    const window = stores.messages.getState().windows[conversationId];
    return Object.fromEntries(
      messageIds.flatMap((id) => (window?.byId[id] ? [[id, window.byId[id]]] : [])),
    );
  });
  if (messageIds.some((id) => windowById?.[id] !== undefined && windowById[id] !== lastSeen[id])) {
    setLastSeen(
      Object.fromEntries(
        messageIds.flatMap((id) => {
          const m = windowById?.[id] ?? lastSeen[id];
          return m ? [[id, m]] : [];
        }),
      ),
    );
  }
  const drafts = useMemo<ForwardDraft[]>(() => {
    const names = (id: string) => contactsById[id]?.name ?? UNKNOWN_CONTACT_NAME;
    return messageIds
      .flatMap((id) => {
        const m = windowById?.[id] ?? lastSeen[id];
        return m && isForwardable(m) ? [draftWithEdit(draftOf(m, names), edits[id])] : [];
      })
      .sort((a, b) => a.order - b.order);
  }, [windowById, lastSeen, messageIds, contactsById, edits]);
  const nameFor = (id: string) => contactsById[id]?.name ?? UNKNOWN_CONTACT_NAME;
  const lonely = drafts.length === 1 ? drafts[0] : undefined;

  const [phase, setPhase] = useState<'pick' | 'edit'>('pick');
  const [query, setQuery] = useState('');
  const [active, setActive] = useState('');
  const [selected, setSelected] = useState<ConversationId[]>([]);
  const [notice, setNotice] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const alive = useRef(true);
  /** How many of the messages each chat already has, so a retry sends only the rest. */
  const delivered = useRef(new Map<ConversationId, ReadonlySet<string>>());
  /** The failed message a chat was left with (item key to nonce), replaced when it is tried again. */
  const refused = useRef(new Map<ConversationId, ReadonlyMap<string, string>>());
  const searchRef = useRef<HTMLInputElement>(null);
  const editorRef = useRef<HTMLTextAreaElement>(null);
  const editorId = useId();
  const media = useForwardMedia(conversationId, drafts);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  // A message being forwarded that is deleted for everyone (or expires) meanwhile closes the dialog,
  // with a short toast: its text must never go out (M15, a dialog whose subject disappears closes).
  const subjectGone = useStore(stores.messages, (s) =>
    messageIds.some((id) => {
      const m = s.windows[conversationId]?.byId[id];
      return m ? m.deleted === true : s.gone[id] === true;
    }),
  );
  useEffect(() => {
    if (!subjectGone) return;
    stores.ui
      .getState()
      .pushToast({ message: 'This message was deleted', kind: 'info', source: 'core' });
    onClose();
  }, [subjectGone, stores, onClose]);
  // Nothing left to forward (the messages are gone): nothing to show.
  const empty = drafts.length === 0;
  useEffect(() => {
    if (empty) onClose();
  }, [empty, onClose]);
  // Moving between the steps takes the keyboard to the new step's own field.
  const entered = useRef(false);
  useEffect(() => {
    if (!entered.current) {
      entered.current = true;
      return;
    }
    if (phase === 'edit') {
      const field = editorRef.current;
      field?.focus();
      field?.setSelectionRange(field.value.length, field.value.length);
    } else searchRef.current?.focus();
  }, [phase]);

  const targets = useMemo(
    () =>
      buildForwardTargets({
        views: selectConversationViews(byId, local),
        contacts: contactsById,
        composable: composableContacts(contactsById, selfId),
        self,
        requestState: (view) =>
          messageRequestState(view, {
            selfId,
            contact: (id) => contactsById[id],
            acceptedHere: acceptedChats[view.id] !== undefined,
          }),
      }),
    [byId, local, contactsById, acceptedChats, selfId, self],
  );
  const matches = useMemo(() => searchForwardTargets(query, targets), [query, targets]);
  const picked = selected.flatMap((id) => targets.find((t) => t.id === id) ?? []);
  const searching = query.trim() !== '';

  const states = drafts.flatMap((d) => d.files.map((f) => media.stateOf(d, f)));
  const waiting = states.some((s) => s.status === 'loading' || s.status === 'backfilling');
  const broken = states.some((s) => s.status === 'error');
  const complete = drafts.every(draftHasContent);
  const ready = !waiting && !broken && complete;
  /** The primary button goes on to the editor (a message that can change) rather than sending. */
  const goesOn = phase === 'pick' && lonely?.editable === true;
  const canPrimary = selected.length > 0 && !sending && (goesOn || ready);

  const toggle = (target: ForwardTarget) => {
    setFailure(null);
    if (selected.includes(target.id)) {
      // A picked chat always comes off, even one that became unavailable since (M5).
      setNotice(null);
      setSelected(selected.filter((id) => id !== target.id));
    } else if (target.unavailable) {
      setNotice(`${target.title}: ${target.unavailable}.`);
    } else if (selected.length >= MAX_FORWARD_TARGETS) {
      setNotice(`You can forward to ${MAX_FORWARD_TARGETS} chats at most.`);
    } else {
      setNotice(null);
      setSelected([...selected, target.id]);
    }
  };

  const editDraft = (draft: ForwardDraft, change: (edit: ForwardEdit) => ForwardEdit) => {
    setEdits((current) => ({
      ...current,
      [draft.messageId]: change(current[draft.messageId] ?? {}),
    }));
  };
  const removeFile = (draft: ForwardDraft, file: ForwardFileRef) => {
    editDraft(draft, (edit) => ({
      ...edit,
      removedFiles: [...(edit.removedFiles ?? []), file.key],
    }));
  };
  const removePreview = (draft: ForwardDraft) => {
    editDraft(draft, (edit) => ({ ...edit, previewRemoved: true }));
  };

  /** What goes out, with every file's bytes in hand. */
  const itemsToSend = async (): Promise<ForwardItem[]> => {
    const items: ForwardItem[] = [];
    for (const draft of drafts) {
      if (draft.sticker) {
        items.push({ id: draft.messageId, kind: 'sticker', sticker: draft.sticker });
        continue;
      }
      const files = draft.files.flatMap((file) => {
        const state = media.stateOf(draft, file);
        return state.status === 'ready'
          ? [
              {
                fileName: file.fileName,
                contentType: file.contentType,
                data: state.blob,
                ...(file.width !== undefined ? { width: file.width } : {}),
                ...(file.height !== undefined ? { height: file.height } : {}),
                ...(file.voiceNote ? { voiceNote: true } : {}),
              },
            ]
          : [];
      });
      const link = draft.preview && previewStillApplies(draft) ? draft.preview : undefined;
      const picture = link?.image;
      const bytes = picture ? await readPreviewImage(app, conversationId, picture) : null;
      items.push({
        id: draft.messageId,
        kind: 'message',
        text: draft.text,
        files,
        ...(link
          ? {
              preview: {
                url: link.url,
                title: link.title ?? link.url,
                ...(link.description ? { description: link.description } : {}),
                ...(picture && bytes
                  ? {
                      image: {
                        contentType: picture.contentType,
                        data: bytes,
                        ...(picture.width !== undefined ? { width: picture.width } : {}),
                        ...(picture.height !== undefined ? { height: picture.height } : {}),
                      },
                    }
                  : {}),
              },
            }
          : {}),
      });
    }
    return items;
  };

  const send = async () => {
    if (sending || selected.length === 0 || !ready) return;
    setSending(true);
    setFailure(null);
    const items = await itemsToSend();
    const results = await forwardToTargets(app, picked, items, delivered.current, refused.current);
    for (const r of results) {
      if (r.ok) {
        delivered.current.delete(r.id);
        refused.current.delete(r.id);
      } else {
        delivered.current.set(r.id, new Set(r.delivered));
        if (r.refused) refused.current.set(r.id, new Map([[r.refused.key, r.refused.nonce]]));
        else refused.current.delete(r.id);
      }
    }
    // The names the chat list shows, taken from the chats picked (they stay known if a chat goes).
    const titleOf = (id: ConversationId) => picked.find((t) => t.id === id)?.title || 'this chat';
    // A chat that became unavailable after it was picked is skipped and named, while others went;
    // when nothing went at all it is a failure like any other, so the dialog stays for another pick.
    const wentTo = results.filter((r) => r.ok).length;
    const skipped = wentTo > 0 ? results.flatMap((r) => (!r.ok && r.skipped ? [r] : [])) : [];
    const failed = results.flatMap((r) =>
      r.ok || skipped.includes(r)
        ? []
        : [{ id: r.id, title: titleOf(r.id), reason: r.reason, got: r.sent }],
    );
    const ui = stores.ui.getState();
    if (failed.length === 0) {
      const sentTo = results.flatMap((r) => (r.ok ? [titleOf(r.id)] : []));
      const skippedNote = skipped.map((r) => `${titleOf(r.id)} (${r.reason.replace(/\.$/u, '')})`);
      ui.pushToast({
        message:
          (sentTo.length === 1
            ? `Forwarded to ${sentTo[0] ?? 'the chat'}`
            : `Forwarded to ${sentTo.length} chats`) +
          (skippedNote.length > 0 ? `. Not sent to ${nameList(skippedNote)}.` : ''),
        kind: skipped.length > 0 ? 'info' : 'success',
        source: 'core',
      });
      if (alive.current) onClose();
    } else if (alive.current) {
      // What went through stays sent; the rest stays picked, ready to try again.
      setSelected(selected.filter((id) => failed.some((f) => f.id === id)));
      setFailure({
        sent: results.flatMap((r) => (r.ok ? [titleOf(r.id)] : [])),
        total: items.length,
        failed,
      });
      setSending(false);
    } else {
      // The dialog was closed while this ran: say so where the user is looking now.
      ui.pushToast({
        message: `Couldn't forward to ${plural(failed.length, 'chat', 'chats')}`,
        kind: 'error',
        source: 'core',
      });
    }
  };

  const primary = () => {
    if (goesOn) setPhase('edit');
    else void send();
  };

  const onKeyDownCapture = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.nativeEvent.isComposing || e.key !== 'Enter' || !(e.ctrlKey || e.metaKey)) return;
    // Before the list's own Enter, which would pick the highlighted chat.
    e.preventDefault();
    e.stopPropagation();
    if (canPrimary) primary();
  };

  if (empty || subjectGone) return null;

  const row = ({ target, indices }: TargetMatch): PaletteRow => ({
    type: 'item',
    key: target.id,
    value: target.id,
    checked: selected.includes(target.id),
    onSelect: () => {
      toggle(target);
    },
    icon: target.view ? (
      <ConversationAvatar conversation={target.view} size={24} />
    ) : (
      <PersonAvatar
        size={24}
        contactId={target.contact?.id ?? target.id}
        fallback={initialsFor(target.title).slice(0, 2)}
        color={target.contact?.color ?? 'var(--snowdrop-avatar-1)'}
      />
    ),
    meta: (
      <span data-unavailable={target.unavailable ? '' : undefined}>
        {[
          target.unavailable ?? target.meta,
          target.number && !target.unavailable && target.kind === 'direct'
            ? formatPhone(target.number)
            : null,
          target.request ? 'Message request' : null,
        ]
          .filter(Boolean)
          .join(' · ')}
      </span>
    ),
    children: highlight(target.title, indices),
  });

  const recent = matches.filter((m) => m.target.view !== undefined);
  const contacts = matches.filter((m) => m.target.view === undefined);
  const rows: PaletteRow[] = searching
    ? matches.map(row)
    : [
        ...(recent.length > 0
          ? [
              { type: 'heading' as const, key: 'h:recent', text: 'Recent chats' },
              ...recent.map(row),
            ]
          : []),
        ...(contacts.length > 0
          ? [
              { type: 'heading' as const, key: 'h:contacts', text: 'Contacts' },
              ...contacts.map(row),
            ]
          : []),
      ];
  const emptyText =
    matches.length > 0
      ? undefined
      : searching
        ? `No chats match “${query.trim()}”.`
        : 'No chats to forward to yet.';

  const failureAlert = (
    <div className={styles.notice} role="alert" data-error="">
      {failure &&
        [
          failure.sent.length > 0 ? `Sent to ${nameList(failure.sent)}.` : '',
          `Couldn't send to ${nameList(failure.failed.map((f) => f.title))}: ${failure.failed[0]?.reason ?? ''}`,
          ...failure.failed.flatMap((f) =>
            f.got > 0
              ? [`${f.title} has ${f.got} of ${failure.total}; Send will add only the rest.`]
              : [],
          ),
        ]
          .filter(Boolean)
          .join(' ')}
    </div>
  );

  const gone = picked.filter((t) => t.unavailable);
  const names = nameList(picked.map((t) => (t.unavailable ? `${t.title} (unavailable)` : t.title)));
  let hint: string | null = null;
  if (!goesOn && waiting) hint = 'Waiting for the attachments to download.';
  else if (broken) hint = 'Remove the attachment that couldn’t be downloaded to go on.';
  else if (!goesOn && !complete) hint = 'There is nothing left to send.';
  else if (gone.length > 0)
    hint = `${gone[0]?.title ?? ''}: ${gone[0]?.unavailable ?? ''}. It will be skipped.`;
  else if (picked.some((t) => t.request)) hint = 'Forwarding to a message request accepts it.';
  const combo = isMacPlatform() ? '⌘↩' : 'Ctrl+Enter';

  return (
    <Modal
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title="Forward to"
      description={
        phase === 'pick'
          ? `Choose up to ${MAX_FORWARD_TARGETS} chats to forward to.`
          : `Review the message, then send it to ${names}.`
      }
      placement="top"
      size="lg"
      flush
      className={styles.modal}
      returnFocus={() => {
        const first = messageIds[0];
        const row = first
          ? document.querySelector<HTMLElement>(
              `[data-snowdrop="message-log"] [data-message-id="${CSS.escape(first)}"]`,
            )
          : null;
        return row ?? conversationFocusTarget(conversationId);
      }}
      footer={
        <div className={styles.footer}>
          <div className={styles.summary}>
            <span className={styles.names} aria-live="polite">
              {picked.length > 0 ? names : `Choose up to ${MAX_FORWARD_TARGETS} chats`}
              {picked.length > 0 && (
                <VisuallyHidden>{` (${picked.length} of ${MAX_FORWARD_TARGETS} chosen)`}</VisuallyHidden>
              )}
            </span>
            {hint ? (
              <span className={styles.hint}>{hint}</span>
            ) : (
              <span className={styles.keys}>
                <Kbd combo={combo} /> {goesOn ? 'next' : 'send'}
              </span>
            )}
          </div>
          <div className={styles.actions}>
            {phase === 'edit' ? (
              <Button
                variant="ghost"
                icon={<ArrowLeft size={16} />}
                disabled={sending}
                onClick={() => {
                  setPhase('pick');
                }}
              >
                Back
              </Button>
            ) : (
              <Button variant="ghost" onClick={onClose}>
                Cancel
              </Button>
            )}
            <Button
              variant="primary"
              disabled={!canPrimary}
              icon={
                sending ? (
                  <LoaderCircle size={16} className={styles.spin} />
                ) : goesOn ? undefined : (
                  <Send size={16} />
                )
              }
              onClick={primary}
            >
              {sending ? 'Sending…' : goesOn ? 'Next' : 'Send'}
            </Button>
          </div>
        </div>
      }
    >
      <div className={styles.content} onKeyDownCapture={onKeyDownCapture}>
        {phase === 'pick' ? (
          <>
            <ForwardPreview
              drafts={drafts}
              media={media}
              nameFor={nameFor}
              showText
              disabled={sending}
              onRemoveFile={removeFile}
              onRemovePreview={removePreview}
            />
            <CommandPalette label="Chats to forward to" value={active} onValueChange={setActive}>
              <CommandPaletteInput
                ref={searchRef}
                data-autofocus
                value={query}
                onValueChange={(value) => {
                  setQuery(value);
                  setNotice(null);
                }}
                placeholder="Search chats and contacts"
                autoComplete="off"
                autoCorrect="off"
                spellCheck={false}
              />
              <div className={styles.notice} role="status">
                {notice}
              </div>
              {failureAlert}
              <CommandPaletteList label="Chats" empty={emptyText} multiselectable>
                <CommandPaletteRows rows={rows} />
              </CommandPaletteList>
            </CommandPalette>
          </>
        ) : (
          lonely && (
            <div className={styles.editor}>
              <label className={styles.label} htmlFor={editorId}>
                Message
              </label>
              <textarea
                id={editorId}
                ref={editorRef}
                data-autofocus
                className={styles.textarea}
                rows={5}
                value={lonely.text}
                readOnly={sending}
                aria-busy={sending ? true : undefined}
                onChange={(e) => {
                  const text = e.target.value;
                  editDraft(lonely, (edit) => ({ ...edit, text }));
                  setFailure(null);
                }}
              />
              <ForwardPreview
                drafts={drafts}
                media={media}
                nameFor={nameFor}
                showText={false}
                disabled={sending}
                onRemoveFile={removeFile}
                onRemovePreview={removePreview}
              />
              {failureAlert}
            </div>
          )
        )}
      </div>
    </Modal>
  );
}
