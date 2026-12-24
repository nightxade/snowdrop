/**
 * In-memory ChatBackend over a seeded demo world.
 *
 * Behaves like a well-mannered remote: calls are async (optionally with
 * latency), identities follow Signal's (author, sentAt) rule, own sends get
 * delivery/read receipts, and — when liveliness is on — people type, reply
 * and react. All timing goes through the injected clock/scheduler.
 */
import {
  applyDelete,
  applyEdit,
  applyPollTerminate,
  applyPollVote,
  applyReaction,
  colorForId,
  canAddMembers,
  canEditGroupInfo,
  canSendToGroup,
  directConversationId,
  formatDuration,
  groupConversationId,
  isGroupAdmin,
  messageId,
  mustChooseNewAdmin,
  parseConversationId,
  type Attachment,
  type ConnectionStatus,
  type Contact,
  type Conversation,
  type ConversationId,
  type LinkPreview,
  type Message,
  type RecipientQuery,
  type StickerContent,
} from '@/core/domain';
import {
  abortedError,
  AppError,
  Emitter,
  UnsupportedError,
  systemClock,
  systemScheduler,
  type Clock,
  type ErrorKind,
  type Scheduler,
  type Unsubscribe,
} from '@/core/lib';
import type {
  AbortOptions,
  BackendEvents,
  ChatBackend,
  Feature,
  ConversationPatch,
  EditInput,
  EditResult,
  OutgoingLinkPreview,
  GroupChange,
  HistoryPage,
  HistoryQuery,
  IdentityTrust,
  MarkReadOptions,
  ReadSummary,
  MessageRef,
  MessageRequestResponse,
  NewGroupInput,
  PinInput,
  PollVoteInput,
  ProfileUpdate,
  ReactInput,
  RecipientLookup,
  SafetyNumber,
  SendResult,
  SendInput,
  StickerPackDetails,
  StickerPackInfo,
  HistoryReadState,
  PhonePrivacySettings,
  LinkFlow,
  RelinkFlow,
} from '../types';
import { describeGroupChange } from '../groupLines';
import { MOCK_STICKER_PACKS, type MockStickerPack } from './content/stickers';
import { generateStickerUrl } from './images';
import { Liveliness, type LivelinessOptions } from './liveliness';
import { Random } from './prng';
import { buildWorld, type MockWorld } from './world';
import { FeatureStore } from '../features';

export interface MockBackendOptions {
  seed?: number;
  clock?: Clock;
  scheduler?: Scheduler;
  /** Simulated round-trip latency in ms (0 = resolve on the next microtask). */
  latencyMs?: number;
  liveliness?: LivelinessOptions;
  /** Pre-built world (tests); otherwise built from seed + clock. */
  world?: MockWorld;
  /**
   * Scroll-performance harness only (`?mockBulkMessages=` in the browser):
   * prepends this many synthetic older messages to one conversation's
   * history, so paging has thousands of pages to work through. Ignored when
   * `world` is given.
   */
  bulkMessages?: number;
}

export class MockBackendError extends AppError {
  override name = 'MockBackendError';

  /** The demo refuses before anything happens, so nothing was sent. */
  constructor(message: string, kind: ErrorKind = 'unknown') {
    super(kind, message, { outcome: 'not-sent' });
  }
}

/** A send the demo refuses like signal-cli does for a changed, unapproved key. */
class MockUntrustedIdentityError extends MockBackendError {
  readonly recipientFailures: { recipientId: string; reason: 'untrusted-identity' }[];
  constructor(recipientId: string) {
    super('Failed to send message due to untrusted identities', 'send-failed');
    this.recipientFailures = [{ recipientId, reason: 'untrusted-identity' }];
  }
}

/** Fake but stable 60 digits (12 groups of 5) for the demo: not a real safety number. */
function demoSafetyDigits(selfId: string, contactId: string, generation: number): string {
  let h = 2166136261;
  for (const c of `${selfId}|${contactId}|${generation}`)
    h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  const groups: string[] = [];
  for (let i = 0; i < 12; i++) {
    h = Math.imul(h ^ (h >>> 15), 2246822519) + i;
    groups.push(String((h >>> 0) % 100000).padStart(5, '0'));
  }
  return groups.join(' ');
}

export class MockBackend implements ChatBackend {
  /**
   * What the demo supports. `readSync`, `stickerPackInstall`,
   * `attachmentBackfill` and `deleteSync` are the demo's stand-ins for the
   * version-dependent ones, on from the start.
   */
  static readonly FEATURES: ReadonlySet<Feature> = new Set<Feature>([
    'history',
    'pins',
    'polls',
    'adminDelete',
    'conversationSettings',
    'groups',
    'lookup',
    'messageRequests',
    'blocking',
    'safetyNumbers',
    'attachmentBlob',
    'stickers',
    'profile',
    'readSync',
    'stickerPackInstall',
    'attachmentBackfill',
    'deleteSync',
    'attachmentDelete',
  ]);

  readonly kind = 'mock' as const;
  readonly world: MockWorld;
  readonly liveliness: Liveliness;

  private status: ConnectionStatus = 'offline';
  private readonly emitter = new Emitter<BackendEvents>();
  private readonly clock: Clock;
  private readonly scheduler: Scheduler;
  private readonly latencyMs: number;
  private readonly rnd: Random;
  private lastSentAt = 0;
  private failures: Error[] = [];
  readonly typingSent: { conversationId: ConversationId; typing: boolean }[] = [];
  /** What `markRead` resolves with (tests set it to simulate a failed receipt or sync). */
  readSummary: ReadSummary | undefined = undefined;
  /** Every `syncDeleteForMe` call, for tests asserting what was (not) sent. */
  readonly deleteSyncs: { conversationId: ConversationId; messages: MessageRef[] }[] = [];
  /** Every `deleteAttachments` call (the ids), for tests asserting what was (not) cleaned up. */
  readonly attachmentDeletes: string[][] = [];
  /** Errors the next `deleteAttachments` calls reject with, oldest first. */
  readonly attachmentDeleteFailures: Error[] = [];
  /** Errors the next `syncDeleteForMe` calls reject with, oldest first (tests simulate a failed sync). */
  readonly deleteSyncFailures: Error[] = [];
  /** Every `markRead` call, for tests asserting what was (not) sent. */
  readonly readReceiptsSent: {
    conversationId: ConversationId;
    messages: MessageRef[];
    syncOnly?: true;
  }[] = [];
  /**
   * The mock's features. A test turns one off to act like an old signal-cli
   * (`readSync`) or on to act like a patched one (`catchingUpSignal`,
   * `orderedCatchingUp`).
   */
  readonly capabilities = new FeatureStore(MockBackend.FEATURES);
  /** Every message-request answer, for the same reason. */
  /** Trust per person's key; absent is `default`. Seeded from `world.untrustedIds`. */
  private readonly identityTrust = new Map<string, IdentityTrust>();
  /** How many times a person's key was replaced (changes their demo safety number). */
  private readonly keyGeneration = new Map<string, number>();
  readonly requestResponses: {
    conversationId: ConversationId;
    response: MessageRequestResponse | 'block' | 'unblock';
  }[] = [];

  constructor(options: MockBackendOptions = {}) {
    const seed = options.seed ?? 42;
    this.clock = options.clock ?? systemClock;
    this.scheduler = options.scheduler ?? systemScheduler;
    this.latencyMs = options.latencyMs ?? 0;
    this.rnd = new Random(seed ^ 0x5eed);
    this.world =
      options.world ??
      buildWorld({
        seed,
        now: this.clock.now(),
        ...(options.bulkMessages ? { bulk: { count: options.bulkMessages } } : {}),
      });
    for (const id of this.world.untrustedIds) this.identityTrust.set(id, 'untrusted');
    this.liveliness = new Liveliness(
      {
        world: this.world,
        clock: this.clock,
        scheduler: this.scheduler,
        rnd: this.rnd,
        emit: (event, payload) => {
          this.emitter.emit(event, payload);
        },
        deliver: (message) => {
          this.deliver(message);
        },
      },
      options.liveliness,
    );
  }

  // ─── Lifecycle ─────────────────────────────────────────────────────────

  async connect(): Promise<void> {
    this.setStatus('connecting');
    await this.delay();
    this.setStatus('online');
    // The demo backend has no stale server queue to drain, so it's caught up
    // the moment it connects.
    this.emit('caughtUp', undefined);
  }

  async disconnect(): Promise<void> {
    this.liveliness.stop();
    await Promise.resolve();
    this.setStatus('offline');
  }

  getStatus(): ConnectionStatus {
    return this.status;
  }

  on<E extends keyof BackendEvents>(
    event: E,
    fn: (payload: BackendEvents[E]) => void,
  ): Unsubscribe {
    return this.emitter.on(event, fn);
  }

  // ─── Queries ───────────────────────────────────────────────────────────

  async getSelf(): Promise<Contact> {
    await this.delay();
    return structuredClone(this.world.self);
  }

  async listContacts(): Promise<Contact[]> {
    await this.delay();
    return [...this.world.contacts.values()]
      .filter((c) => !c.isSelf)
      .map((c) => structuredClone(c));
  }

  async listConversations(): Promise<Conversation[]> {
    await this.delay();
    return [...this.world.conversations.values()].map((c) => structuredClone(c));
  }

  // The demo's attachments, stickers and avatars carry their own `url`, it has
  // no phone archive, privacy settings or linking, and nothing to resume.
  resolveAttachmentUrl(): Promise<string> {
    return Promise.reject(new UnsupportedError('resolveAttachmentUrl'));
  }
  resolveStickerUrl(): Promise<string> {
    return Promise.reject(new UnsupportedError('resolveStickerUrl'));
  }
  resolveAvatarUrl(): Promise<string | null> {
    return Promise.reject(new UnsupportedError('resolveAvatarUrl'));
  }
  historyHasOutgoing(): Promise<boolean> {
    return Promise.reject(new UnsupportedError('historyHasOutgoing'));
  }
  remapHistoryMessages(): Promise<Message[]> {
    return Promise.reject(new UnsupportedError('remapHistoryMessages'));
  }
  getHistoryArchiveId(): Promise<string | null> {
    return Promise.reject(new UnsupportedError('getHistoryArchiveId'));
  }
  readHistory(): Promise<HistoryReadState[]> {
    return Promise.reject(new UnsupportedError('readHistory'));
  }
  getHistoryReadState(): Promise<HistoryReadState[]> {
    return Promise.reject(new UnsupportedError('getHistoryReadState'));
  }
  readPhonePrivacy(): Promise<PhonePrivacySettings> {
    return Promise.reject(new UnsupportedError('readPhonePrivacy'));
  }
  updatePhonePrivacy(): Promise<void> {
    return Promise.reject(new UnsupportedError('updatePhonePrivacy'));
  }
  syncContactsAndGroups(): Promise<void> {
    return Promise.reject(new UnsupportedError('syncContactsAndGroups'));
  }
  readonly link: LinkFlow = {
    start: () => Promise.reject(new UnsupportedError('link.start')),
    finish: () => Promise.reject(new UnsupportedError('link.finish')),
  };
  retainAttachmentUrl(): void {}
  releaseAttachmentUrl(): void {}
  retainStickerUrl(): void {}
  releaseStickerUrl(): void {}
  peekAvatarUrl(): undefined {
    return undefined;
  }
  hasPendingEvents(): boolean {
    return false;
  }

  // ─── Linking again (tests and journeys: the demo itself is never refused) ───

  private scan: ((sameAccount: boolean) => void) | null = null;

  canRelink(): boolean {
    return true;
  }

  /** The "phone" removes this device. */
  refuseAccount(): void {
    this.emitter.emit('accountRefused', undefined);
  }

  /** A phone scans the code `relink.start` gave: one on this account, or on another. */
  scanCode(sameAccount: boolean): boolean {
    const scan = this.scan;
    this.scan = null;
    scan?.(sameAccount);
    return scan !== null;
  }

  readonly relink: RelinkFlow = {
    start: () => Promise.resolve({ uri: 'sgnl://linkdevice?uuid=demo&pub_key=demo' }),
    finish: (_uri, _deviceName, options) =>
      new Promise((resolve, reject) => {
        this.scan = (sameAccount) => {
          if (sameAccount) resolve({ accountId: this.world.self.id });
          else
            reject(
              new AppError(
                'wrong-account',
                'That phone is on a different Signal account. Nothing from it was kept.',
              ),
            );
        };
        options?.signal?.addEventListener('abort', () => {
          this.scan = null;
          reject(new AppError('aborted', 'Request aborted'));
        });
      }),
    cancel: () => {
      this.scan = null;
      return Promise.resolve();
    },
  };
  acknowledge(): void {}

  async fetchHistory(
    conversationId: ConversationId,
    query: HistoryQuery,
    options?: AbortOptions,
  ): Promise<HistoryPage> {
    await this.delay(options?.signal);
    if (this.historyDelayMs > 0) await this.wait(this.historyDelayMs);
    const history = this.world.histories.get(conversationId) ?? [];
    const before = query.before;
    const end =
      before === undefined ? history.length : history.findIndex((m) => m.sentAt >= before);
    const stop = end === -1 ? history.length : end;
    const start = Math.max(0, stop - query.limit);
    const page: HistoryPage = {
      messages: history.slice(start, stop).map((m) => structuredClone(m)),
      hasMoreBefore: start > 0,
    };
    const readUpTo = this.world.readUpTo.get(conversationId);
    if (query.before === undefined && readUpTo !== undefined) page.readUpTo = readUpTo;
    return page;
  }

  /** Makes `lookupRecipient` answer `rate-limited` (the server's contact-discovery limit). */
  lookupRateLimited = false;

  /**
   * The demo's directory: the people in it (by number), the fictional
   * 202-555-0190…0199 numbers and any `demo.NN` username are on Signal;
   * everyone else isn't. A found stranger becomes a contact, so a first
   * message can reach them.
   */
  async lookupRecipient(query: RecipientQuery): Promise<RecipientLookup> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    if (this.lookupRateLimited) return { status: 'rate-limited' };
    const known = [...this.world.contacts.values()].find(
      (c) => !c.isSelf && query.kind === 'phone' && c.number === query.e164,
    );
    if (known) {
      return {
        status: 'found',
        id: known.id,
        name: known.name,
        ...(known.number ? { number: known.number } : {}),
      };
    }
    const registered =
      query.kind === 'phone'
        ? /^\+1202555019\d$/u.test(query.e164)
        : /^demo\.\d{2,}$/u.test(query.username);
    if (!registered) return { status: 'not-registered' };
    const label = query.kind === 'phone' ? query.e164 : query.username;
    const existing = [...this.world.contacts.values()].find((c) => c.name === label);
    const stranger = existing ?? {
      id: this.rnd.uuid(),
      name: label,
      color: '',
      ...(query.kind === 'phone' ? { number: query.e164 } : {}),
    };
    if (!existing) {
      stranger.color = colorForId(stranger.id);
      this.world.contacts.set(stranger.id, stranger);
    }
    return {
      status: 'found',
      id: stranger.id,
      name: stranger.name,
      ...(stranger.number ? { number: stranger.number } : {}),
      ...(query.kind === 'username' ? { username: query.username } : {}),
    };
  }

  // ─── Commands ──────────────────────────────────────────────────────────

  async send(input: SendInput, options?: AbortOptions): Promise<SendResult> {
    await this.delay(options?.signal);
    this.assertOnline();
    this.takeFailure();
    const conv = this.requireConversation(input.conversationId, true);
    if (!canSendToGroup(conv, this.world.self.id)) {
      throw new MockBackendError('Only admins can send messages in this group');
    }
    const peerId =
      conv.kind === 'direct' ? conv.memberIds.find((id) => id !== this.world.self.id) : undefined;
    if (peerId !== undefined && this.identityTrust.get(peerId) === 'untrusted')
      throw new MockUntrustedIdentityError(peerId);

    const sentAt = Math.max(this.clock.now(), this.lastSentAt + 1);
    this.lastSentAt = sentAt;
    // Like signal-cli's adapter for small own sends: nothing echoes our bytes
    // back, so keep them as a data: URL the UI can render after a reload.
    const attachments: Attachment[] = await Promise.all(
      (input.attachments ?? []).map(async (a, i) => ({
        id: `${sentAt.toString(36)}-${i}`,
        contentType: a.contentType,
        fileName: a.fileName,
        size: a.data.size,
        ...(a.voiceNote ? { voiceNote: true } : {}),
        ...(a.width !== undefined ? { width: a.width } : {}),
        ...(a.height !== undefined ? { height: a.height } : {}),
        ...(a.data.size <= INLINE_ATTACHMENT_MAX
          ? { url: await toDataUrl(a.data, a.contentType) }
          : {}),
      })),
    );
    const preview = input.preview
      ? await mockPreview(input.preview, `${sentAt.toString(36)}-preview`)
      : undefined;
    const selfId = this.world.self.id;
    const message: Message = {
      id: messageId(selfId, sentAt),
      conversationId: conv.id,
      authorId: selfId,
      sentAt,
      receivedAt: sentAt,
      body: input.body,
      ranges: input.ranges,
      attachments,
      reactions: [],
      status: 'sent',
      kind: 'normal',
    };
    if (input.quote) message.quote = input.quote;
    if (preview) message.previews = [preview];
    if (input.sticker) message.sticker = input.sticker;
    if (input.poll) message.poll = { ...input.poll, options: [...input.poll.options], votes: [] };
    this.append(message);
    this.scheduleReceipts(conv, sentAt);
    if (conv.kind === 'direct') this.liveliness.replyTo(conv.id);
    return { sentAt, attachments, ...(preview ? { preview } : {}) };
  }

  /** The demo's attachments carry their bytes in a `data:` URL; decoded here, like a download. */
  async readAttachmentBlob(
    _conversationId: ConversationId,
    attachment: Attachment,
    options?: { maxBytes?: number } & AbortOptions,
  ): Promise<Blob> {
    await this.delay(options?.signal);
    this.assertOnline();
    this.takeFailure();
    // Base64 (a sent file) or percent-encoded text (the demo's generated images).
    const match = /^data:([^;,]*)((?:;[^;,]*)*),(.*)$/su.exec(attachment.url ?? '');
    if (!match) throw new MockBackendError('Attachment not available');
    const base64 = (match[2] ?? '').split(';').includes('base64');
    const bytes = base64
      ? Uint8Array.from(atob(match[3] ?? ''), (c) => c.charCodeAt(0))
      : new TextEncoder().encode(decodeURIComponent(match[3] ?? ''));
    if (options?.maxBytes !== undefined && bytes.length > options.maxBytes)
      throw new MockBackendError('Attachment is too large');
    return new Blob([bytes], { type: match[1] ?? '' });
  }

  /** The demo packs the user has installed (the rest only show in a pack dialog). */
  private readonly installedPacks = new Set(
    MOCK_STICKER_PACKS.filter((p) => p.installed).map((p) => p.packId),
  );

  private packDetails(pack: MockStickerPack): StickerPackDetails {
    const stickers = pack.emoji.map((emoji, stickerId) => ({
      stickerId,
      emoji,
      url: generateStickerUrl(emoji),
    }));
    return {
      packId: pack.packId,
      title: pack.title,
      author: pack.author,
      installed: this.installedPacks.has(pack.packId),
      cover: stickers[0] ?? { stickerId: 0, emoji: '' },
      stickers,
    };
  }

  async listStickerPacks(): Promise<StickerPackInfo[]> {
    await this.delay();
    this.assertOnline();
    return MOCK_STICKER_PACKS.filter((p) => this.installedPacks.has(p.packId)).map((pack) => {
      const { installed: _installed, ...info } = this.packDetails(pack);
      return info;
    });
  }

  async getStickerPack(sticker: StickerContent): Promise<StickerPackDetails> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const pack = MOCK_STICKER_PACKS.find((p) => p.packId === sticker.packId);
    if (!pack) throw new MockBackendError('Sticker pack not found');
    return this.packDetails(pack);
  }

  async installStickerPack(sticker: StickerContent): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    if (!MOCK_STICKER_PACKS.some((p) => p.packId === sticker.packId))
      throw new MockBackendError('Sticker pack not found');
    this.installedPacks.add(sticker.packId);
  }

  async edit(input: EditInput): Promise<EditResult> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const editedAt = Math.max(this.clock.now(), this.lastSentAt + 1);
    this.lastSentAt = editedAt;
    const preview = input.preview
      ? await mockPreview(input.preview, `${editedAt.toString(36)}-preview`)
      : undefined;
    this.updateMessage(input.conversationId, this.world.self.id, input.targetSentAt, (m) =>
      applyEdit(m, {
        body: input.body,
        ranges: input.ranges,
        editedAt,
        ...(preview ? { previews: [preview] } : {}),
      }),
    );
    return { sentAt: editedAt, ...(preview ? { preview } : {}) };
  }

  async react(input: ReactInput): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const reaction = { emoji: input.emoji, authorId: this.world.self.id, at: this.clock.now() };
    this.updateMessage(input.conversationId, input.targetAuthorId, input.targetSentAt, (m) => ({
      ...m,
      reactions: applyReaction(m.reactions, reaction, input.remove),
    }));
  }

  async deleteForEveryone(conversationId: ConversationId, sentAt: number): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    this.updateMessage(conversationId, this.world.self.id, sentAt, applyDelete);
  }

  async adminDelete(conversationId: ConversationId, target: MessageRef): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const conv = this.requireConversation(conversationId);
    if (!conv.adminIds.includes(this.world.self.id))
      throw new MockBackendError('Not a group admin');
    this.updateMessage(conversationId, target.authorId, target.sentAt, (m) =>
      applyDelete(m, this.world.self.id),
    );
  }

  async pinMessage(input: PinInput): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    this.updateMessage(input.conversationId, input.targetAuthorId, input.targetSentAt, (m) => ({
      ...m,
      pinned: input.pin,
    }));
  }

  async votePoll(input: PollVoteInput): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const vote = {
      voterId: this.world.self.id,
      optionIndexes: input.optionIndexes,
      voteCount: input.voteCount,
      at: this.clock.now(),
    };
    this.updateMessage(input.conversationId, input.pollAuthorId, input.pollSentAt, (m) =>
      applyPollVote(m, vote),
    );
  }

  async terminatePoll(conversationId: ConversationId, pollSentAt: number): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    this.updateMessage(conversationId, this.world.self.id, pollSentAt, applyPollTerminate);
  }

  async setTyping(conversationId: ConversationId, typing: boolean): Promise<void> {
    await this.delay();
    this.typingSent.push({ conversationId, typing });
  }

  async markRead(
    conversationId: ConversationId,
    messages: { authorId: string; sentAt: number }[],
    options?: MarkReadOptions,
  ): Promise<ReadSummary | undefined> {
    await this.delay();
    if (options?.syncOnly && !this.capabilities.features.has('readSync')) return undefined;
    this.readReceiptsSent.push({
      conversationId,
      messages: structuredClone(messages),
      ...(options?.syncOnly ? { syncOnly: true as const } : {}),
    });
    const latest = Math.max(
      ...messages.map((m) => m.sentAt),
      this.world.readUpTo.get(conversationId) ?? 0,
    );
    this.world.readUpTo.set(conversationId, latest);
    return this.readSummary;
  }

  /**
   * Accepting shares the user's profile (the contact's `profileSharing`, as
   * signal-cli reports it); deleting drops the conversation, group or not.
   */
  async respondToMessageRequest(
    conversationId: ConversationId,
    response: MessageRequestResponse,
  ): Promise<void> {
    await this.delay();
    this.assertOnline();
    const conv = this.requireConversation(conversationId);
    this.requestResponses.push({ conversationId, response });
    if (response === 'delete') {
      this.world.conversations.delete(conversationId);
      this.world.histories.delete(conversationId);
      return;
    }
    const peer =
      conv.kind === 'direct' ? conv.memberIds.find((id) => id !== this.world.self.id) : undefined;
    this.updateContact(peer, { profileSharing: true });
  }

  // ─── Safety numbers ────────────────────────────────────────────────────

  async getSafetyNumber(contactId: string): Promise<SafetyNumber | null> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const contact = this.world.contacts.get(contactId);
    if (!contact || contact.isSelf) return null;
    const digits = demoSafetyDigits(
      this.world.self.id,
      contactId,
      this.keyGeneration.get(contactId) ?? 0,
    );
    return {
      digits,
      qr: Array.from(digits.replaceAll(' ', ''), (c) => c.charCodeAt(0)),
      trust: this.identityTrust.get(contactId) ?? 'default',
    };
  }

  async verifyIdentity(contactId: string, digits: string): Promise<void> {
    const current = await this.getSafetyNumber(contactId);
    if (!current || current.digits !== digits)
      throw new MockBackendError('The safety number does not match', 'user');
    this.identityTrust.set(contactId, 'verified');
  }

  async approveIdentity(contactId: string): Promise<void> {
    const current = await this.getSafetyNumber(contactId);
    if (!current) throw new MockBackendError('No key', 'user');
    this.identityTrust.set(contactId, 'default');
  }

  /** Test hook: the person's key changed and the user hasn't approved it. */
  changeIdentity(contactId: string): void {
    this.keyGeneration.set(contactId, (this.keyGeneration.get(contactId) ?? 0) + 1);
    this.identityTrust.set(contactId, 'untrusted');
  }

  async setBlocked(conversationId: ConversationId, blocked: boolean): Promise<void> {
    await this.delay();
    this.assertOnline();
    // A person can be (un)blocked without a chat with them, as with signal-cli.
    const parsed = parseConversationId(conversationId);
    const conv =
      parsed?.kind === 'direct' && !this.world.conversations.has(conversationId)
        ? undefined
        : this.requireConversation(conversationId);
    this.requestResponses.push({ conversationId, response: blocked ? 'block' : 'unblock' });
    if (conv?.kind === 'group') {
      const next: Conversation = { ...conv, blocked };
      if (!blocked) delete next.blocked;
      this.world.conversations.set(conversationId, next);
      this.emitter.emit('conversationUpdated', structuredClone(next));
      return;
    }
    const peer = conv ? conv.memberIds.find((id) => id !== this.world.self.id) : parsed?.target;
    // Unblocking is also accepting, like Signal's own clients.
    this.updateContact(peer, { blocked, ...(blocked ? {} : { profileSharing: true }) });
  }

  private updateContact(id: string | undefined, patch: Partial<Contact>): void {
    const contact = id === undefined ? undefined : this.world.contacts.get(id);
    if (!contact) return;
    const next: Contact = { ...contact, ...patch };
    if (next.blocked === false) delete next.blocked;
    this.world.contacts.set(contact.id, next);
    this.emitter.emit('contactUpdated', structuredClone(next));
  }

  /**
   * Simulates the phone's two-step answer (patches/signal-cli, "0014:
   * attachment backfill"): a `pending` event right away, then `ready` after
   * a short delay, through the same scheduler as everything else here — so
   * a test with a fake scheduler can advance straight through it, and a
   * real demo session shows the "Getting it from your phone…" state for a
   * moment before the attachment resolves.
   */
  async requestAttachmentBackfill(
    _conversationId: ConversationId,
    targetAuthorId: string,
    targetSentAt: number,
    attachmentIds: readonly string[],
  ): Promise<void> {
    await this.delay();
    this.emitter.emit('attachmentBackfill', {
      targetAuthorId,
      targetSentAt,
      status: 'pending',
      attachmentIds,
    });
    this.scheduler.setTimeout(() => {
      this.emitter.emit('attachmentBackfill', {
        targetAuthorId,
        targetSentAt,
        status: 'ready',
        attachmentIds,
      });
    }, 1_500);
  }

  /** The demo has no other device to tell: the call is recorded and resolves. */
  async syncDeleteForMe(
    conversationId: ConversationId,
    messages: readonly MessageRef[],
  ): Promise<void> {
    await this.delay();
    if (!this.capabilities.features.has('deleteSync') || messages.length === 0) return;
    const failure = this.deleteSyncFailures.shift();
    if (failure) throw failure;
    this.deleteSyncs.push({ conversationId, messages: messages.map((m) => ({ ...m })) });
  }

  /** The demo keeps no files of its own: the call is recorded and resolves. */
  async deleteAttachments(ids: readonly string[]): Promise<number> {
    await this.delay();
    if (!this.capabilities.features.has('attachmentDelete') || ids.length === 0) return 0;
    const failure = this.attachmentDeleteFailures.shift();
    if (failure) throw failure;
    this.attachmentDeletes.push([...ids]);
    return ids.length;
  }

  async updateProfile(update: ProfileUpdate): Promise<Contact> {
    await this.delay();
    this.assertOnline();
    const profileName = [update.givenName, update.familyName].filter(Boolean).join(' ');
    const next: Contact = {
      ...this.world.self,
      name: profileName,
      profileName,
      profileGivenName: update.givenName,
      isSelf: true,
    };
    if (update.familyName) next.profileFamilyName = update.familyName;
    else delete next.profileFamilyName;
    if (update.about) next.about = update.about;
    else delete next.about;
    if (update.aboutEmoji) next.aboutEmoji = update.aboutEmoji;
    else delete next.aboutEmoji;
    if (update.avatar) {
      next.avatarUrl = `data:${update.avatar.contentType};base64,${update.avatar.base64}`;
    } else if (update.avatar === null) delete next.avatarUrl;
    this.world.self = next;
    this.world.contacts.set(next.id, structuredClone(next));
    return structuredClone(next);
  }

  async updateConversation(
    conversationId: ConversationId,
    patch: ConversationPatch,
  ): Promise<void> {
    await this.delay();
    this.assertOnline();
    const conv = this.requireConversation(conversationId);
    const next: Conversation = { ...conv, ...patch };
    this.world.conversations.set(conversationId, next);
    this.emitter.emit('conversationUpdated', structuredClone(next));
    // Like signal-cli's adapter: nothing echoes our own change, so author the line here.
    const lines: string[] = [];
    if (patch.title !== undefined && patch.title !== conv.title)
      lines.push(`You changed the group name to "${patch.title}".`);
    if (patch.expireTimerSec !== undefined && patch.expireTimerSec !== conv.expireTimerSec)
      lines.push(
        patch.expireTimerSec > 0
          ? `You set disappearing messages to ${formatDuration(patch.expireTimerSec)}.`
          : 'You turned off disappearing messages.',
      );
    if (lines.length > 0) this.deliverOwnSystem(conversationId, lines.join(' '));
  }

  /** A local system line for a change we made (the transport never echoes it). */
  private deliverOwnSystem(conversationId: ConversationId, text: string): void {
    const sentAt = Math.max(this.clock.now(), this.lastSentAt + 1);
    this.lastSentAt = sentAt;
    const selfId = this.world.self.id;
    this.deliver({
      id: messageId(selfId, sentAt),
      conversationId,
      authorId: selfId,
      sentAt,
      receivedAt: sentAt,
      body: '',
      ranges: [],
      attachments: [],
      reactions: [],
      status: 'sent',
      kind: 'system',
      systemText: text,
    });
  }

  private requireGroup(id: ConversationId): Conversation {
    const conv = this.requireConversation(id);
    if (conv.kind !== 'group') throw new MockBackendError('Not a group');
    return conv;
  }

  private nameOf(id: string): string {
    return id === this.world.self.id ? 'You' : (this.world.contacts.get(id)?.name ?? id);
  }

  /**
   * Applies a group edit the way the server would: the rules (who may add,
   * edit details, manage) are checked against our role, and an edit that
   * breaks them rejects with nothing changed.
   */
  async updateGroup(conversationId: ConversationId, change: GroupChange): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const conv = this.requireGroup(conversationId);
    const selfId = this.world.self.id;
    const admin = isGroupAdmin(conv, selfId);
    const adminOnly =
      change.removeMemberIds?.length ||
      change.addAdminIds?.length ||
      change.removeAdminIds?.length ||
      change.link !== undefined ||
      change.resetLink ||
      change.permissions;
    const details =
      change.title !== undefined || change.description !== undefined || change.avatar !== undefined;
    if (
      (adminOnly && !admin) ||
      (details && !canEditGroupInfo(conv, selfId)) ||
      (change.addMemberIds?.length && !canAddMembers(conv, selfId))
    ) {
      throw new MockBackendError('Not allowed to do that in this group');
    }
    const next: Conversation = structuredClone(conv);
    if (change.title !== undefined) next.title = change.title;
    if (change.description !== undefined) {
      if (change.description) next.description = change.description;
      else delete next.description;
    }
    if (change.avatar !== undefined) next.avatarUrl = change.avatar;
    const pending = new Set(next.pendingMemberIds ?? []);
    const requesting = new Set(next.requestingMemberIds ?? []);
    const members = new Set(next.memberIds);
    const admins = new Set(next.adminIds);
    for (const id of change.addMemberIds ?? []) {
      // A request is approved; anyone else we know is simply added.
      requesting.delete(id);
      pending.delete(id);
      members.add(id);
    }
    for (const id of change.removeMemberIds ?? []) {
      pending.delete(id);
      requesting.delete(id);
      members.delete(id);
      admins.delete(id);
    }
    for (const id of change.addAdminIds ?? []) if (members.has(id)) admins.add(id);
    for (const id of change.removeAdminIds ?? []) admins.delete(id);
    next.memberIds = [...members];
    next.adminIds = [...admins];
    next.pendingMemberIds = [...pending];
    next.requestingMemberIds = [...requesting];
    if (change.link === 'off') delete next.inviteLink;
    else if (
      (change.link !== undefined && !next.inviteLink) ||
      (change.resetLink && next.inviteLink)
    ) {
      next.inviteLink = `https://signal.group/#demo-${this.rnd.base64(9)}`;
    }
    if (change.permissions) {
      next.permissions = {
        addMember: 'every-member',
        editDetails: 'every-member',
        sendMessages: 'every-member',
        ...conv.permissions,
        ...change.permissions,
      };
    }
    this.world.conversations.set(conversationId, next);
    this.emitter.emit('conversationUpdated', structuredClone(next));
    const lines = describeGroupChange(conv, next, 'You', (id) => this.nameOf(id), true);
    if (lines.length > 0) this.deliverOwnSystem(conversationId, lines.join(' '));
  }

  async createGroup(input: NewGroupInput): Promise<Conversation> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const selfId = this.world.self.id;
    const id = groupConversationId(this.rnd.base64(32));
    const conv: Conversation = {
      id,
      kind: 'group',
      title: input.title,
      memberIds: [selfId, ...input.memberIds.filter((m) => m !== selfId)],
      adminIds: [selfId],
      expireTimerSec: 0,
      lastActivityAt: this.clock.now(),
      permissions: {
        addMember: 'every-member',
        editDetails: 'every-member',
        sendMessages: 'every-member',
      },
      pendingMemberIds: [],
      requestingMemberIds: [],
      bannedIds: [],
    };
    if (input.avatar) conv.avatarUrl = input.avatar;
    this.world.conversations.set(id, conv);
    this.world.histories.set(id, []);
    this.emitter.emit('conversationUpdated', structuredClone(conv));
    this.deliverOwnSystem(id, 'You created the group.');
    return structuredClone(this.world.conversations.get(id) ?? conv);
  }

  async leaveGroup(
    conversationId: ConversationId,
    newAdminIds: readonly string[] = [],
  ): Promise<void> {
    await this.delay();
    this.assertOnline();
    this.takeFailure();
    const conv = this.requireGroup(conversationId);
    if (mustChooseNewAdmin(conv, this.world.self.id) && newAdminIds.length === 0) {
      throw new MockBackendError('Choose a new admin before leaving');
    }
    const selfId = this.world.self.id;
    // The chat and its history stay, read-only.
    const next: Conversation = {
      ...structuredClone(conv),
      memberIds: conv.memberIds.filter((m) => m !== selfId),
      adminIds: [
        ...new Set([
          ...conv.adminIds.filter((m) => m !== selfId),
          ...newAdminIds.filter((m) => conv.memberIds.includes(m) && m !== selfId),
        ]),
      ],
      left: true,
    };
    this.world.conversations.set(conversationId, next);
    this.emitter.emit('conversationUpdated', structuredClone(next));
    this.deliverOwnSystem(conversationId, 'You left the group.');
  }

  // ─── Test & demo hooks (not part of ChatBackend) ───────────────────────

  /** Makes the next command reject, to exercise failure/retry paths. */
  failNext(error: Error = new MockBackendError('Simulated network failure')): void {
    this.failures.push(error);
  }

  /** Injects a "delete for me" made on another of the user's devices, as if it arrived from the network. */
  deliverDeleteForMe(event: BackendEvents['deleteForMe']): void {
    this.emitter.emit('deleteForMe', event);
  }

  /** Injects a delete for everyone made by someone else, as if it arrived from the network. */
  deliverMessageDeleted(event: BackendEvents['messageDeleted']): void {
    this.emitter.emit('messageDeleted', event);
  }

  /**
   * Injects an incoming message as if it arrived from the network. Like signal-cli (its incoming
   * message handler ignores a message from a blocked contact, or in a blocked group, before
   * anything is stored or emitted), a message from someone blocked never arrives. The user's own
   * messages (another device, local system lines) are not "from" anyone blocked.
   */
  deliver(message: Message): void {
    const selfId = this.world.self.id;
    if (message.authorId !== selfId) {
      const conv = this.world.conversations.get(message.conversationId);
      if (this.world.contacts.get(message.authorId)?.blocked === true) return;
      if (conv?.kind === 'group' && conv.blocked === true) return;
    }
    this.append(message);
    this.emitter.emit('message', structuredClone(message));
  }

  /** Emits an arbitrary backend event (tests). */
  emit<E extends keyof BackendEvents>(event: E, payload: BackendEvents[E]): void {
    this.emitter.emit(event, this.remembered(event, payload));
  }

  // ─── Internals ─────────────────────────────────────────────────────────

  /** Like the real backend, which remembers a group we left: a later update of it that does not say so is still left. */
  private remembered<E extends keyof BackendEvents>(
    event: E,
    payload: BackendEvents[E],
  ): BackendEvents[E] {
    if (event !== 'conversationUpdated') return payload;
    const update = payload as BackendEvents['conversationUpdated'];
    if (update.kind !== 'group' || update.left === true) return payload;
    if (this.world.conversations.get(update.id)?.left !== true) return payload;
    const selfId = this.world.self.id;
    const left: Conversation = {
      ...update,
      memberIds: update.memberIds.filter((m) => m !== selfId),
      adminIds: update.adminIds.filter((m) => m !== selfId),
      left: true,
    };
    return left as BackendEvents[E];
  }

  private setStatus(status: ConnectionStatus): void {
    if (this.status === status) return;
    this.status = status;
    this.emitter.emit('status', status);
  }

  /**
   * Extra time every `fetchHistory` takes, on top of the latency (a slow real
   * backend; set only by the journey driver).
   */
  historyDelayMs = 0;

  private wait(ms: number): Promise<void> {
    return new Promise((resolve) => {
      this.scheduler.setTimeout(resolve, ms);
    });
  }

  /**
   * The simulated round trip. An abort ends it at once and the call's effect
   * never happens (the demo applies a command only after the wait).
   */
  private delay(signal?: AbortSignal): Promise<void> {
    if (signal?.aborted) return Promise.reject(abortedError('Request aborted', 'not-sent'));
    if (this.latencyMs <= 0) return Promise.resolve();
    return new Promise((resolve, reject) => {
      const cancel = this.scheduler.setTimeout(() => {
        signal?.removeEventListener('abort', onAbort);
        resolve();
      }, this.latencyMs);
      const onAbort = (): void => {
        cancel();
        reject(abortedError('Request aborted', 'not-sent'));
      };
      signal?.addEventListener('abort', onAbort, { once: true });
    });
  }

  private assertOnline(): void {
    if (this.status !== 'online') throw new MockBackendError('Not connected');
  }

  private takeFailure(): void {
    const failure = this.failures.shift();
    if (failure) throw failure;
  }

  /**
   * `openDirect`: a send to a person the user has no DM with yet (one found
   * through `lookupRecipient`, or a contact never written to) starts it, as
   * Signal does: the conversation exists once a message does.
   */
  private requireConversation(id: ConversationId, openDirect = false): Conversation {
    const existing = this.world.conversations.get(id);
    if (existing) return existing;
    const peer = openDirect ? parseConversationId(id) : null;
    if (peer?.kind === 'direct' && this.world.contacts.has(peer.target)) {
      const conv: Conversation = {
        id: directConversationId(peer.target),
        kind: 'direct',
        title: this.world.contacts.get(peer.target)?.name ?? peer.target,
        memberIds: [this.world.self.id, peer.target],
        adminIds: [],
        expireTimerSec: 0,
        lastActivityAt: this.clock.now(),
      };
      this.world.conversations.set(conv.id, conv);
      this.world.histories.set(conv.id, []);
      this.emitter.emit('conversationUpdated', structuredClone(conv));
      return conv;
    }
    throw new MockBackendError(`Unknown conversation ${id}`);
  }

  private append(message: Message): void {
    const history = this.world.histories.get(message.conversationId);
    if (!history) return;
    history.push(message);
    const conv = this.world.conversations.get(message.conversationId);
    if (conv) conv.lastActivityAt = Math.max(conv.lastActivityAt, message.sentAt);
  }

  private updateMessage(
    conversationId: ConversationId,
    authorId: string,
    sentAt: number,
    fn: (m: Message) => Message,
  ): void {
    const history = this.world.histories.get(conversationId);
    const index = history?.findIndex((m) => m.authorId === authorId && m.sentAt === sentAt) ?? -1;
    if (!history || index === -1) throw new MockBackendError('Message not found');
    history[index] = fn(history[index] as Message);
  }

  private scheduleReceipts(conv: Conversation, sentAt: number): void {
    const recipients = conv.memberIds.filter((id) => id !== this.world.self.id);
    const first = recipients[0];
    if (first === undefined) return;
    this.scheduler.setTimeout(() => {
      this.emitter.emit('receipt', { authorId: first, sentAts: [sentAt], type: 'delivered' });
    }, 600);
    this.scheduler.setTimeout(
      () => {
        this.emitter.emit('receipt', { authorId: first, sentAts: [sentAt], type: 'read' });
      },
      2_500 + this.rnd.int(0, 3_500),
    );
  }
}

/** Own attachments up to this size are kept inline (mirrors the signal-cli adapter). */
const INLINE_ATTACHMENT_MAX = 1_500_000;

async function toDataUrl(blob: Blob, contentType: string): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return `data:${contentType || 'application/octet-stream'};base64,${btoa(binary)}`;
}

/** The demo's copy of a sent link preview; its image is kept inline like an attachment's. */
async function mockPreview(input: OutgoingLinkPreview, imageId: string): Promise<LinkPreview> {
  const { image } = input;
  return {
    url: input.url,
    title: input.title,
    ...(input.description ? { description: input.description } : {}),
    ...(image
      ? {
          image: {
            id: imageId,
            contentType: image.contentType,
            size: image.data.size,
            ...(image.width !== undefined ? { width: image.width } : {}),
            ...(image.height !== undefined ? { height: image.height } : {}),
            ...(image.data.size <= INLINE_ATTACHMENT_MAX
              ? { url: await toDataUrl(image.data, image.contentType) }
              : {}),
          },
        }
      : {}),
  };
}
