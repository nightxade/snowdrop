/**
 * Desktop notifications (docs/agents/ARCHITECTURE.md, "Data flow") for new incoming messages.
 *
 * Rules, in order (see `decideNotification`):
 * 1. Notifications on, mode not "none", permission granted.
 * 2. Only other people's normal (non-system, non-deleted) messages, and, as
 *    on Signal Desktop, someone else's reaction or vote on the user's own
 *    message or poll (a reaction taken back or replaced withdraws it).
 * 3. Never for the conversation you're looking at: window focused, page
 *    visible, conversation open and scrolled to the newest message.
 * 4. A muted conversation or space stays silent unless the message mentions
 *    you or a plugin boosts it (Keyword Alerts).
 * 5. "Mentions only": groups notify only on mentions/boosts; direct messages
 *    still notify (they're addressed to you).
 *
 * A notification is withdrawn when it no longer applies: the chat is read
 * (here or on another device), or the message it is about is deleted.
 *
 * The browser API is injected so the rules are testable headless.
 */
import { ignored, stripInvisible } from '@/core/lib';
import {
  isConversationBlocked,
  mentionsContact,
  messageSummary,
  parseConversationId,
  POLL_EMOJI,
  pollEndedText,
  type ConversationId,
  type Message,
  type MessageId,
  type SummarySource,
} from '@/core/domain';
import type { Clock, Unsubscribe } from '@/core/lib';
import {
  DEFAULT_LOCAL_CONVERSATION,
  HOME,
  isMuted,
  selectMessageRequestState,
  UNKNOWN_CONTACT_NAME,
  uiSelectors,
  type Stores,
} from '@/core/stores';

export type NotificationPermissionState = 'default' | 'granted' | 'denied' | 'unsupported';

export interface ShownNotification {
  close(): void;
  /**
   * For a platform that hands the notification over asynchronously: resolves
   * `false` if that hand-over failed (no notification service answered).
   * Absent where showing cannot fail after `show` returned.
   */
  delivered?: Promise<boolean>;
}

/** How a test notification went (Settings → Notifications → Send a test). */
export type NotificationTestResult = 'shown' | 'refused' | 'undelivered';

export interface NotificationApi {
  permission(): NotificationPermissionState;
  /**
   * Non-null while the platform is still loading, so `permission()` isn't known yet:
   * resolves once it is. Optional: an API that knows at once need not have it.
   */
  whenReady?(): Promise<void> | null;
  request(): Promise<NotificationPermissionState>;
  /**
   * Calls `listener` when `permission()` may have a new answer (the platform
   * finished loading, the user changed it outside the app). Optional: an API
   * that never changes its mind need not have it.
   */
  subscribe?(listener: () => void): Unsubscribe;
  /** Shows a notification; returns null when the platform refused. */
  show(
    content: { title: string; body: string; tag: string },
    onClick: () => void,
  ): ShownNotification | null;
}

/**
 * What a notification announces, so it can be withdrawn when that no longer
 * applies: `seq` is the arrival position it is read once the chat's read
 * position reaches; a reaction or vote is read when the chat's unread
 * activity for its target message (`sentAt`) is cleared.
 */
export type NotificationSource =
  | { kind: 'message'; messageId: MessageId; seq: number | undefined }
  | { kind: 'poll-end'; messageId: MessageId; seq: number | undefined }
  | { kind: 'reaction'; messageId: MessageId; sentAt: number; actorId: string }
  | { kind: 'vote'; messageId: MessageId; sentAt: number };

export interface NotificationDecision {
  title: string;
  body: string;
  conversationId: ConversationId;
  /** Why it got through a mute/mentions-only filter, if it did. */
  reason: 'mention' | 'boost' | 'normal';
  source: NotificationSource;
}

/** Someone else's vote on a poll of ours, or the end of someone's poll (see SyncEvents.pollActivity). */
export interface PollActivityEvent {
  kind: 'vote' | 'end';
  message: Message;
  actorId: string;
  live: boolean;
  /** When the server got it (epoch ms), when the transport reports it. */
  serverAt?: number;
}

/** Someone else's reaction to a message of the user's, or one taken back (see SyncEvents.reactionActivity). */
export interface ReactionActivityEvent {
  kind: 'react' | 'unreact';
  message: Message;
  actorId: string;
  emoji: string;
  at: number;
  live: boolean;
  /** When the server got it (epoch ms), when the transport reports it. */
  serverAt?: number;
}

export interface NotificationServiceDeps {
  stores: Stores;
  api: NotificationApi;
  clock: Clock;
  /** New stored messages, and news about polls and reactions, with initial-sync provenance (SyncService). */
  source: {
    on(
      event: 'messageArrived',
      fn: (event: { message: Message; live: boolean; serverAt?: number }) => void,
    ): Unsubscribe;
    on(event: 'pollActivity', fn: (event: PollActivityEvent) => void): Unsubscribe;
    on(event: 'reactionActivity', fn: (event: ReactionActivityEvent) => void): Unsubscribe;
    on(event: 'messageRemoved', fn: (event: { message: Message }) => void): Unsubscribe;
  };
  /** Plugin boosters (Registries.boostReason). */
  boost?: (message: Message) => string | null;
  /** Page visibility; defaults to "visible". */
  isVisible?: () => boolean;
  /** Brings the app window to the front (window.focus). */
  focusWindow?: () => void;
  /** After a click opened a conversation (the app focuses its composer). */
  onOpened?: (id: ConversationId) => void;
}

/** Modals a notification click may close: none of them hold unsaved input. */
const DISMISSIBLE_MODALS = new Set(['switcher', 'shortcuts', 'settings']);

const MAX_BODY = 140;

function spaceOf(stores: Stores, id: ConversationId): string | null {
  for (const space of Object.values(stores.spaces.getState().spaces))
    if (space.categories.some((c) => c.conversationIds.includes(id))) return space.id;
  return null;
}

/** Plain-text preview that never reveals spoilers. */
export function notificationText(message: SummarySource, nameFor: (id: string) => string): string {
  const text = messageSummary(message, nameFor) || 'New message';
  return text.length > MAX_BODY ? `${text.slice(0, MAX_BODY - 1)}…` : text;
}

/** What a notification may be judged on, besides the text: who, where and how important. */
interface Gate {
  conversationId: ConversationId;
  important: boolean;
  /** Who it is from; a blocked person never notifies. */
  authorId?: string;
}

/**
 * The rules that don't depend on what is being announced: the settings, not
 * announcing what the user is looking at, mute, and "mentions only".
 */
function passesGate(
  stores: Stores,
  gate: Gate,
  options: { now: number; visible: boolean },
): boolean {
  const settings = stores.settings.getState().notifications;
  if (!settings.enabled || settings.mode === 'none') return false;
  const id = gate.conversationId;
  const ui = stores.ui.getState();
  if (options.visible && uiSelectors.viewing(id)(ui)) return false;
  // Blocked people and groups are silent, whatever else would let it through.
  const contacts = stores.contacts.getState().byId;
  const conversation = stores.conversations.getState().byId[id];
  if (
    gate.authorId !== undefined &&
    Object.hasOwn(contacts, gate.authorId) &&
    contacts[gate.authorId]?.blocked
  )
    return false;
  if (conversation && isConversationBlocked(conversation, (cid) => contacts[cid])) return false;

  const local = stores.local.getState().conversations[id] ?? DEFAULT_LOCAL_CONVERSATION;
  const spaceId = spaceOf(stores, id);
  const spaceMuted = spaceId ? (stores.spaces.getState().spaces[spaceId]?.muted ?? false) : false;
  const muted = spaceMuted || isMuted(local.muted, options.now);
  if (muted && !gate.important) return false;
  if (settings.mode === 'mentions' && chatFacts(stores, id).isGroup && !gate.important)
    return false;
  return true;
}

function nameResolver(stores: Stores): (id: string) => string {
  const contacts = stores.contacts.getState().byId;
  const self = stores.session.getState().self;
  // The id is the sender's: only an own entry is a contact (never `constructor`). The name is
  // shown as plain text in the title and body, so it is cleaned again here.
  return (cid) => {
    const known = Object.hasOwn(contacts, cid) ? contacts[cid]?.name : undefined;
    const name = known ?? (cid === self?.id ? self.name : undefined);
    return stripInvisible(name ?? '').trim() || UNKNOWN_CONTACT_NAME;
  };
}

/**
 * What a notification needs to know about the conversation. One the stores
 * don't list yet (a group message that beat the group's description) is judged
 * as the safe thing: a message request, so no preview is shown, and a group
 * if its id says so, so "mentions only" still applies.
 */
function chatFacts(
  stores: Stores,
  id: ConversationId,
): { isGroup: boolean; title: string | null; request: boolean } {
  const conversation = stores.conversations.getState().byId[id];
  if (conversation) {
    return {
      isGroup: conversation.kind === 'group',
      title: stripInvisible(conversation.title).trim() || null,
      request: selectMessageRequestState(stores, id) !== 'accepted',
    };
  }
  return {
    isGroup: parseConversationId(id)?.kind === 'group',
    title: null,
    request: stores.local.getState().acceptedChats[id] === undefined,
  };
}

/** The title a notification carries: the group, or the person in a direct chat. */
function notificationTitle(stores: Stores, id: ConversationId, author: string): string {
  const { isGroup, title, request } = chatFacts(stores, id);
  if (!isGroup) return author;
  return request || title === null ? `${author} in ${title ?? 'a group'}` : title;
}

/** Pure decision for one message given the current state (exported for tests). */
export function decideNotification(
  stores: Stores,
  message: Message,
  options: { now: number; visible: boolean; boost?: string | null },
): NotificationDecision | null {
  const settings = stores.settings.getState().notifications;
  const selfId = stores.session.getState().self?.id ?? null;
  if (message.kind !== 'normal' || message.deleted || message.authorId === selfId) return null;

  const id = message.conversationId;
  const mentioned = selfId !== null && mentionsContact(message, selfId);
  const boosted = Boolean(options.boost);
  if (
    !passesGate(
      stores,
      { conversationId: id, important: mentioned || boosted, authorId: message.authorId },
      options,
    )
  )
    return null;

  const { isGroup, request } = chatFacts(stores, id);
  const nameFor = nameResolver(stores);
  const author = nameFor(message.authorId);
  // An unaccepted message request, as Signal Desktop shows it: the sender
  // (and group) in the title, and "Message Request" instead of the text, so
  // a stranger's words never reach the desktop before the user has decided.
  const title = notificationTitle(stores, id, author);
  let body = settings.showPreview
    ? request
      ? 'Message Request'
      : notificationText(message, nameFor)
    : 'New message';
  if (isGroup && settings.showPreview && !request) body = `${author}: ${body}`;
  // The reason names the keyword the message holds: no more shown than the text itself would be.
  if (options.boost && !mentioned && settings.showPreview && !request)
    body = `${options.boost} · ${body}`;
  return {
    title,
    body,
    conversationId: id,
    reason: mentioned ? 'mention' : boosted ? 'boost' : 'normal',
    source: { kind: 'message', messageId: message.id, seq: message.seq },
  };
}

/**
 * Signal Desktop's notifications for polls: someone else's vote on a poll the
 * user created (`Mira voted in the poll "Where to eat?"`), and someone ending
 * their poll (`Mira ended the poll: Where to eat?`). The same rules as a
 * message apply, minus mentions and boosts; with previews off it is only
 * "New message", never the question.
 */
export function decidePollNotification(
  stores: Stores,
  event: PollActivityEvent,
  options: { now: number; visible: boolean },
): NotificationDecision | null {
  const settings = stores.settings.getState().notifications;
  const selfId = stores.session.getState().self?.id ?? null;
  const { message } = event;
  if (!message.poll || message.deleted || event.actorId === selfId) return null;
  const id = message.conversationId;
  if (
    !passesGate(stores, { conversationId: id, important: false, authorId: event.actorId }, options)
  )
    return null;
  const actor = nameResolver(stores)(event.actorId);
  const { request } = chatFacts(stores, id);
  const question = stripInvisible(message.poll.question);
  const text =
    event.kind === 'vote'
      ? `${actor} voted in the poll "${question}"`
      : `${POLL_EMOJI} ${pollEndedText(actor, question)}`;
  return {
    title: notificationTitle(stores, id, actor),
    body: settings.showPreview ? (request ? 'Message Request' : text) : 'New message',
    conversationId: id,
    reason: 'normal',
    source:
      event.kind === 'vote'
        ? { kind: 'vote', messageId: message.id, sentAt: message.sentAt }
        : {
            // The "ended the poll" line is the newest message by now: read once the chat is.
            kind: 'poll-end',
            messageId: message.id,
            seq: stores.conversations.getState().lastMessage[id]?.seq,
          },
  };
}

/**
 * Signal Desktop's notification for a reaction to a message of the user's own
 * (`Ana reacted 👍 to: Where to eat?`): the same rules as a message, minus
 * mentions and boosts; with previews off it is only "New message".
 */
export function decideReactionNotification(
  stores: Stores,
  event: ReactionActivityEvent,
  options: { now: number; visible: boolean },
): NotificationDecision | null {
  const settings = stores.settings.getState().notifications;
  const selfId = stores.session.getState().self?.id ?? null;
  const { message } = event;
  if (
    event.kind !== 'react' ||
    message.deleted ||
    message.authorId !== selfId ||
    event.actorId === selfId
  )
    return null;
  const id = message.conversationId;
  if (
    !passesGate(stores, { conversationId: id, important: false, authorId: event.actorId }, options)
  )
    return null;
  const nameFor = nameResolver(stores);
  const actor = nameFor(event.actorId);
  const { request } = chatFacts(stores, id);
  const text = `${actor} reacted ${event.emoji} to: ${notificationText(message, nameFor)}`;
  return {
    title: notificationTitle(stores, id, actor),
    body: settings.showPreview ? (request ? 'Message Request' : text) : 'New message',
    conversationId: id,
    reason: 'normal',
    source: {
      kind: 'reaction',
      messageId: message.id,
      sentAt: message.sentAt,
      actorId: event.actorId,
    },
  };
}

export class NotificationService {
  private unsub: Unsubscribe | null = null;
  private unsubPolls: Unsubscribe | null = null;
  private unsubReactions: Unsubscribe | null = null;
  private unsubRemoved: Unsubscribe | null = null;
  private unsubStores: Unsubscribe[] = [];
  private startedAt = Infinity;
  /** The notification on screen per conversation, with what it announces. */
  private readonly shown = new Map<
    ConversationId,
    { handle: ShownNotification; source: NotificationSource }
  >();

  constructor(private readonly deps: NotificationServiceDeps) {}

  /**
   * Whether something the server received at `serverAt` predates this launch. Without that time
   * it is dated by when it reached this device (now, never before the launch), never by the
   * sender's clock, which can be wrong.
   */
  private beforeLaunch(serverAt: number | undefined): boolean {
    const at = serverAt ?? this.deps.clock.now();
    return at < this.startedAt;
  }

  /** Runs `run` now, or once the platform has answered if it hasn't (never dropped, never queued beyond that load). */
  private whenKnown(run: () => void): void {
    const loading = this.deps.api.whenReady?.() ?? null;
    if (!loading) {
      run();
      return;
    }
    // Only for the run it arrived in: after a stop and start it is old news.
    const unsub = this.unsub;
    void loading.then(() => {
      if (this.unsub !== null && this.unsub === unsub) run();
    });
  }

  start(): void {
    if (this.unsub) return;
    this.startedAt = this.deps.clock.now();
    this.unsub = this.deps.source.on('messageArrived', ({ message, live, serverAt }) => {
      // Old envelopes are replayed rather than announced: the initial sync
      // (`live` is false), signal-cli's catch-up drain after a reconnect
      // (`notificationsHeld`, see SyncService's CatchUpTracker), and what the
      // daemon is still draining after that hold ends, which is told apart by
      // when the server received the envelope: before this launch means it
      // queued while the app was offline. Where the transport doesn't report
      // that, the time it reached this device stands in (not the sender's clock).
      const held = this.deps.stores.session.getState().notificationsHeld;
      if (live && !held && !this.beforeLaunch(serverAt)) this.whenKnown(() => this.handle(message));
    });
    this.unsubPolls = this.deps.source.on('pollActivity', (event) => {
      // Replayed (parked, or drained after a reconnect) news is old news, as for messages.
      const held = this.deps.stores.session.getState().notificationsHeld;
      // A poll event carries no time of its own, so only the server's receive time can date it.
      if (event.live && !held && !this.beforeLaunch(event.serverAt))
        this.whenKnown(() => this.handlePoll(event));
    });
    this.unsubReactions = this.deps.source.on('reactionActivity', (event) => {
      // A reaction taken back or replaced withdraws what announced it, however it arrives.
      this.withdrawReaction(event);
      const held = this.deps.stores.session.getState().notificationsHeld;
      // Replayed (parked, drained after a reconnect, or older than this run) news is old news, as for messages.
      if (event.kind === 'react' && event.live && !held && !this.beforeLaunch(event.serverAt))
        this.whenKnown(() => this.handleReaction(event));
    });
    this.unsubRemoved = this.deps.source.on('messageRemoved', ({ message }) => {
      for (const [id, { source }] of [...this.shown]) {
        if (source.messageId === message.id) this.dismiss(id);
      }
    });
    // Read elsewhere, or in Snowdrop: what a notification announces is read once the chat's
    // read position passes it, or the unread reactions and votes on its target are cleared.
    const { conversations, local } = this.deps.stores;
    this.unsubStores = [
      conversations.subscribe((state, prev) => {
        if (state.readCursors === prev.readCursors || this.shown.size === 0) return;
        for (const [id, { source }] of [...this.shown]) {
          if (source.kind !== 'message' && source.kind !== 'poll-end') continue;
          const cursor = state.readCursors[id];
          if (
            source.seq !== undefined &&
            cursor !== undefined &&
            cursor !== prev.readCursors[id] &&
            cursor >= source.seq
          )
            this.dismiss(id);
        }
      }),
      local.subscribe((state, prev) => {
        if (state.unreadActivity === prev.unreadActivity || this.shown.size === 0) return;
        for (const [id, { source }] of [...this.shown]) {
          if (source.kind !== 'reaction' && source.kind !== 'vote') continue;
          const wasUnread = prev.unreadActivity[id]?.includes(source.sentAt) === true;
          if (wasUnread && state.unreadActivity[id]?.includes(source.sentAt) !== true)
            this.dismiss(id);
        }
      }),
    ];
  }

  stop(): void {
    this.unsub?.();
    this.unsub = null;
    this.unsubPolls?.();
    this.unsubPolls = null;
    this.unsubReactions?.();
    this.unsubReactions = null;
    this.unsubRemoved?.();
    this.unsubRemoved = null;
    for (const off of this.unsubStores) off();
    this.unsubStores = [];
    for (const n of this.shown.values()) n.handle.close();
    this.shown.clear();
  }

  /** Takes a conversation's notification down (it was read, or what it announced is gone). */
  private dismiss(id: ConversationId): void {
    this.shown.get(id)?.handle.close();
    this.shown.delete(id);
  }

  /** The reaction a notification announced was taken back or replaced. */
  private withdrawReaction(event: ReactionActivityEvent): void {
    const id = event.message.conversationId;
    const source = this.shown.get(id)?.source;
    if (
      source?.kind === 'reaction' &&
      source.messageId === event.message.id &&
      source.actorId === event.actorId
    )
      this.dismiss(id);
  }

  permission(): NotificationPermissionState {
    return this.deps.api.permission();
  }

  requestPermission(): Promise<NotificationPermissionState> {
    return this.deps.api.request();
  }

  /** Runs `listener` whenever `permission()` may have changed; returns the way to stop. */
  onPermissionChange(listener: () => void): Unsubscribe {
    return this.deps.api.subscribe?.(listener) ?? (() => undefined);
  }

  /** A sample notification (Settings → Notifications → Send a test). */
  async test(): Promise<NotificationTestResult> {
    if (this.permission() !== 'granted') return 'refused';
    const shown = this.deps.api.show(
      {
        title: 'Snowdrop',
        body: 'Notifications are working. This is how new messages will appear.',
        tag: 'snowdrop-test',
      },
      () => this.deps.focusWindow?.(),
    );
    if (shown === null) return 'refused';
    return (await (shown.delivered ?? Promise.resolve(true))) ? 'shown' : 'undelivered';
  }

  /** Returns the decision taken (for tests and debugging). */
  handle(message: Message): NotificationDecision | null {
    if (this.deps.api.permission() !== 'granted') return null;
    const decision = decideNotification(this.deps.stores, message, {
      now: this.deps.clock.now(),
      visible: this.deps.isVisible?.() ?? true,
      boost: this.deps.boost?.(message) ?? null,
    });
    return decision ? this.show(decision) : null;
  }

  private show(decision: NotificationDecision): NotificationDecision {
    const id = decision.conversationId;
    // One notification per conversation: a newer message replaces the older one.
    this.shown.get(id)?.handle.close();
    const shown = this.deps.api.show(
      { title: decision.title, body: decision.body, tag: `snowdrop:${id}` },
      () => {
        this.open(id);
      },
    );
    if (shown) this.shown.set(id, { handle: shown, source: decision.source });
    else this.shown.delete(id);
    return decision;
  }

  /** Returns the decision taken, like `handle`. */
  handleReaction(event: ReactionActivityEvent): NotificationDecision | null {
    if (this.deps.api.permission() !== 'granted') return null;
    const decision = decideReactionNotification(this.deps.stores, event, {
      now: this.deps.clock.now(),
      visible: this.deps.isVisible?.() ?? true,
    });
    return decision ? this.show(decision) : null;
  }

  /** Returns the decision taken, like `handle`. */
  handlePoll(event: PollActivityEvent): NotificationDecision | null {
    if (this.deps.api.permission() !== 'granted') return null;
    const decision = decidePollNotification(this.deps.stores, event, {
      now: this.deps.clock.now(),
      visible: this.deps.isVisible?.() ?? true,
    });
    return decision ? this.show(decision) : null;
  }

  /** Click → focus the window and open the conversation where it lives. */
  open(id: ConversationId): void {
    const { stores } = this.deps;
    this.deps.focusWindow?.();
    const kind = stores.conversations.getState().byId[id]?.kind;
    const space = kind === 'group' ? (spaceOf(stores, id) ?? HOME) : HOME;
    const modal = stores.ui.getState().modal;
    if (modal && DISMISSIBLE_MODALS.has(modal.type)) stores.ui.getState().closeModal();
    stores.ui.getState().selectConversation(id, space);
    this.dismiss(id);
    this.deps.onOpened?.(id);
  }
}

/** The Notification API of the browser, or an inert stand-in where there is none. */
export function browserNotificationApi(): NotificationApi {
  const N = typeof Notification === 'undefined' ? null : Notification;
  return {
    permission: () => (N ? N.permission : 'unsupported'),
    subscribe: (listener) => {
      // The site setting can change under us (the address bar's lock menu).
      let status: PermissionStatus | null = null;
      let live = true;
      if (!('permissions' in navigator)) return () => undefined;
      navigator.permissions
        .query({ name: 'notifications' })
        .then((result) => {
          if (!live) return;
          status = result;
          status.addEventListener('change', listener);
        })
        .catch(ignored('permission status is only used to refresh the notification setting'));
      return () => {
        live = false;
        status?.removeEventListener('change', listener);
      };
    },
    request: async () => (N ? await N.requestPermission() : 'unsupported'),
    show: ({ title, body, tag }, onClick) => {
      if (N?.permission !== 'granted') return null;
      try {
        const n = new N(title, { body, tag, icon: '/snowdrop.svg', silent: true });
        n.onclick = () => {
          onClick();
          n.close();
        };
        return {
          close: () => {
            n.close();
          },
        };
      } catch {
        // Some platforms (Android Chrome) only allow notifications from a service worker.
        return null;
      }
    },
  };
}
