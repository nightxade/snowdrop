/** Plays a story on the whole app over the demo, and notes after every step what changed. */
import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { vi } from 'vitest';
import { createSnowdrop, type Snowdrop } from '@/app/createSnowdrop';
import { toAppError, ManualScheduler, type ErrorKind, type KeyValueStorage } from '@/core/lib';
import type { BackendEvents, GroupChange, ProfileUpdate, SafetyNumber } from '@/core/backend';
import { type MockBackend, MockBackendError } from '@/core/backend/mock';
import type { ConversationId, Message, MessageId } from '@/core/domain';
import { uiSelectors } from '@/core/stores';

export const NOW = Date.UTC(2026, 8, 30, 15, 30);

type Chat = ConversationId;
interface Target {
  chat: Chat;
  id: MessageId;
}

/** One thing that happens. The Rust side does the same (`crates/app/tests/scenarios.rs`). */
export type Act =
  // Reading
  | { do: 'open' | 'older' | 'newer' | 'present' | 'read' | 'select'; chat: Chat }
  | ({ do: 'jump' } & Target)
  // Writing
  | { do: 'send'; chat: Chat; text: string; mentions?: string[]; reply?: MessageId }
  | { do: 'retry' | 'discard'; chat: Chat; nonce: string }
  | ({ do: 'edit'; text: string } & Target)
  | ({ do: 'react'; emoji: string } & Target)
  | ({ do: 'unsend' | 'adminDelete' | 'deleteForMe' | 'endPoll' } & Target)
  | ({ do: 'pin'; on: boolean } & Target)
  | ({ do: 'vote'; options: number[] } & Target)
  | { do: 'poll'; chat: Chat; question: string; options: string[]; multiple: boolean }
  | { do: 'timer'; chat: Chat; seconds: number }
  | { do: 'typing'; chat: Chat; on: boolean }
  // People and groups
  | { do: 'accept' | 'remove' | 'block' | 'unblock'; chat: Chat }
  | { do: 'group'; chat: Chat; change: GroupChange }
  | { do: 'makeGroup'; title: string; members: string[] }
  | { do: 'leave'; chat: Chat; admins: string[] }
  | { do: 'profile'; profile: ProfileUpdate }
  | { do: 'safety' | 'verify' | 'unverify' | 'approve'; who: string }
  // Arranging
  | { do: 'pinChat' | 'mute' | 'archive' | 'markUnread'; chat: Chat; on: boolean }
  | { do: 'draft'; chat: Chat; text: string }
  | { do: 'note'; who: string; text: string }
  | { do: 'command'; id: string }
  // The world outside
  | { do: 'deliver'; message: Message }
  | { do: 'event'; name: keyof BackendEvents; payload: unknown }
  | { do: 'fail'; kind: ErrorKind }
  | { do: 'newKey'; who: string }
  | { do: 'refuse' | 'stop' | 'start' }
  | { do: 'lively'; on: boolean }
  | { do: 'wait'; ms: number };

const sha = (text: string): string => createHash('sha256').update(text).digest('hex').slice(0, 16);

/** With the keys of every object in order, and long `data:` addresses as their digests. */
function plain(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(plain);
  if (typeof value === 'string' && value.startsWith('data:')) {
    // Sines differ in their last digits from one maths library to the next.
    return `sha:${sha(value.replaceAll(/\d+\.\d{7,}/gu, (n) => Number(n).toFixed(6)))}`;
  }
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(
    Object.entries(value)
      .filter(([, v]) => v !== undefined)
      .sort(([a], [b]) => (a < b ? -1 : 1))
      .map(([k, v]) => [k, plain(v)]),
  );
}

/** Lets everything run that does not wait for the clock. */
async function settle(): Promise<void> {
  for (let i = 0; i < 4; i++) await new Promise((done) => setImmediate(done));
}

export class Player {
  private readonly steps: string[] = [];
  private known = new Map<string, string>();
  private readonly nonces = new Map<string, string>();
  private readonly answers: Record<string, unknown> = {};
  private readonly numbers = new Map<string, SafetyNumber>();
  private readonly disk = new Map<string, string>();
  private readonly clock = new ManualScheduler(NOW);
  readonly app: Snowdrop;
  private acts = 0;

  constructor(private readonly latency: number) {
    const storage: KeyValueStorage = {
      getItem: (key) => this.disk.get(key) ?? null,
      setItem: (key, value) => void this.disk.set(key, value),
      removeItem: (key) => void this.disk.delete(key),
      keys: () => [...this.disk.keys()],
    };
    this.app = createSnowdrop({
      storage,
      clock: this.clock,
      scheduler: this.clock,
      mockLatencyMs: latency,
      notificationApi: {
        permission: () => 'granted',
        requestPermission: () => Promise.resolve('granted'),
        show: () => ({ close: () => undefined }),
      } as never,
    });
  }

  get demo(): MockBackend {
    return this.ready;
  }

  private ready!: MockBackend;

  /** Starts the app with nobody else doing anything, and notes how it looks then. */
  async begin(): Promise<void> {
    this.app.stores.settings.getState().update('connection', { mockLiveliness: false });
    const started = this.app.start();
    this.ready = (await this.app.backendReady) as MockBackend;
    const state = { started: false };
    void started.then(() => (state.started = true));
    await settle();
    while (!state.started) await this.advance(this.latency);
    this.note([]);
  }

  chat(key: string): Chat {
    return this.demo.world.conversationIds.get(key)!;
  }

  person(key: string): string {
    return this.demo.world.personIds.get(key)!;
  }

  loaded(chat: Chat): Message[] {
    const window = this.app.stores.messages.getState().windows[chat];
    return window ? window.ids.map((id) => window.byId[id]!) : [];
  }

  /** The newest loaded message that `accept` takes. */
  last(key: string, accept: (m: Message) => boolean = () => true): Target {
    const chat = this.chat(key);
    const found = this.loaded(chat).findLast(accept);
    if (!found) throw new Error(`nothing like that in ${key}`);
    return { chat, id: found.id };
  }

  /** A message as it comes in now. */
  incoming(key: string, from: string, body: string, more: Partial<Message> = {}): Act {
    const at = this.clock.now();
    const authorId = this.person(from);
    const message: Message = {
      id: `${authorId}:${String(more.sentAt ?? at)}` as MessageId,
      conversationId: this.chat(key),
      authorId,
      sentAt: at,
      receivedAt: at,
      body,
      ranges: [],
      attachments: [],
      reactions: [],
      status: 'read',
      kind: 'normal',
      ...more,
    };
    return { do: 'deliver', message };
  }

  now(): number {
    return this.clock.now();
  }

  /** Does all of these at once, lets them run, and notes what changed. */
  async step(...acts: Act[]): Promise<void> {
    const said = acts.map((act) => this.written(act));
    for (const act of acts) {
      const at = String(this.acts++);
      if (act.do === 'wait') {
        await this.advance(act.ms);
        continue;
      }
      const run = async (): Promise<unknown> => this.perform(act);
      void run().then(
        (answer) => (this.answers[at] = answer ?? null),
        (error: unknown) => (this.answers[at] = `error: ${toAppError(error).kind}`),
      );
    }
    await settle();
    this.note(said);
  }

  /** One timer at a time, each with all that follows from it. */
  private async advance(ms: number): Promise<void> {
    const end = this.clock.now() + ms;
    await settle();
    for (let turns = 0; ; turns++) {
      if (turns > 100_000) throw new Error('the clock never gets there');
      const { tasks } = this.clock as unknown as { tasks: { at: number }[] };
      const next = Math.min(...tasks.map((t) => t.at));
      if (next > end) break;
      // Only the first of those due at the same moment: the rest follow in their turn.
      const due = tasks.filter((t) => t.at === next) as { at: number; seq: number }[];
      const first = due.reduce((a, b) => (a.seq < b.seq ? a : b));
      const rest = due.filter((t) => t !== first);
      for (const task of rest) task.at = next + 0.5;
      this.clock.advance(next - this.clock.now());
      for (const task of rest) task.at = next;
      await settle();
    }
    this.clock.advance(end - this.clock.now());
  }

  private message({ chat, id }: Target): Message {
    const found = this.app.stores.messages.getState().windows[chat]?.byId[id];
    if (!found) throw new Error('that message is not loaded');
    return found;
  }

  private real(nonce: string): string {
    return [...this.nonces].find(([, name]) => name === nonce)![0];
  }

  private async perform(act: Act): Promise<unknown> {
    const { app, demo } = this;
    const { history, send, requests, groups, identity } = app;
    const local = app.stores.local.getState();
    switch (act.do) {
      case 'open':
        return history.open(act.chat);
      case 'older':
        return history.loadOlder(act.chat);
      case 'newer':
        return history.loadNewer(act.chat);
      case 'present':
        return history.jumpToPresent(act.chat);
      case 'read':
        return app.sync.markConversationRead(act.chat);
      case 'select':
        app.stores.ui.getState().selectConversation(act.chat);
        return null;
      case 'jump':
        return history.jumpTo(act.chat, act.id);
      case 'send': {
        const to = act.reply && this.message({ chat: act.chat, id: act.reply });
        const nonce = await send.send({
          conversationId: act.chat,
          text: act.text,
          mentionIds: act.mentions ?? [],
          attachments: [],
          ...(to ? { quote: { authorId: to.authorId, sentAt: to.sentAt, text: to.body } } : {}),
        });
        return nonce !== null;
      }
      case 'retry':
        return send.retry(act.chat, this.real(act.nonce));
      case 'discard':
        return send.discard(act.chat, this.real(act.nonce));
      case 'edit':
        return send.edit(act.chat, act.id, act.text);
      case 'react':
        return send.toggleReaction(act.chat, this.message(act), act.emoji);
      case 'unsend':
        return send.deleteForEveryone(act.chat, this.message(act));
      case 'adminDelete':
        return send.adminDelete(act.chat, this.message(act));
      case 'deleteForMe':
        return send.deleteForMe(act.chat, this.message(act));
      case 'endPoll':
        return send.endPoll(act.chat, this.message(act));
      case 'pin':
        return send.pin(act.chat, this.message(act), act.on);
      case 'vote':
        return send.votePoll(act.chat, this.message(act), act.options);
      case 'poll': {
        const { question, options, multiple: allowMultiple } = act;
        const poll = { question, options, allowMultiple };
        return (await send.sendPoll({ conversationId: act.chat, poll })) !== null;
      }
      case 'timer':
        return send.updateConversation(act.chat, { expireTimerSec: act.seconds });
      case 'typing':
        return void send.setTyping(act.chat, act.on);
      case 'accept':
        return requests.accept(act.chat);
      case 'remove':
        return requests.remove(act.chat);
      case 'block':
        return requests.block(act.chat);
      case 'unblock':
        return requests.unblock(act.chat);
      case 'group':
        return groups.update(act.chat, act.change);
      case 'makeGroup': {
        const made = await groups.create({ title: act.title, memberIds: act.members });
        return made.ok ? made.id : made.message;
      }
      case 'leave':
        return groups.leave(act.chat, act.admins);
      case 'profile':
        return app.profile.update(act.profile);
      case 'safety': {
        const found = await identity.load(act.who);
        if (found.status === 'ready') this.numbers.set(act.who, found.number);
        return found.status;
      }
      case 'verify':
        return identity.verify(act.who, this.numbers.get(act.who)?.digits ?? '');
      case 'unverify':
        return identity.clearVerification(act.who);
      case 'approve':
        return identity.approveAll([act.who]);
      case 'pinChat':
        local.setPinned(act.chat, act.on);
        return null;
      case 'mute':
        local.setMuted(act.chat, act.on);
        return null;
      case 'archive':
        local.setArchived(act.chat, act.on);
        return null;
      case 'markUnread':
        local.setMarkedUnread(act.chat, act.on);
        return null;
      case 'draft':
        local.setDraft(act.chat, act.text);
        return null;
      case 'note':
        local.setNote(act.who, act.text);
        return null;
      case 'command':
        // A page with nothing focused: moving between spaces asks where the focus is.
        vi.stubGlobal('document', { activeElement: null, querySelector: () => null });
        vi.stubGlobal('HTMLElement', Object);
        vi.stubGlobal('requestAnimationFrame', () => 0);
        void app.commands.execute(act.id);
        vi.unstubAllGlobals();
        return null;
      case 'deliver':
        demo.deliver(structuredClone(act.message));
        return null;
      case 'event':
        demo.emit(act.name, structuredClone(act.payload) as never);
        return null;
      case 'fail':
        demo.failNext(new MockBackendError('made up', act.kind));
        return null;
      case 'newKey':
        demo.changeIdentity(act.who);
        return null;
      case 'refuse':
        demo.refuseAccount();
        return null;
      case 'stop':
        return app.sync.stop();
      case 'start':
        return app.sync.start();
      case 'lively':
        app.stores.settings.getState().update('connection', { mockLiveliness: act.on });
        return null;
      case 'wait':
        return null;
    }
  }

  /** What is made up at random goes by a name that says when it was first seen. */
  private named(text: string): string {
    let out = text;
    for (const [nonce, name] of this.nonces) out = out.replaceAll(nonce, name);
    return out;
  }

  /** Sorted by the names, not by what they stand for. */
  private written(value: unknown): string {
    return JSON.stringify(plain(JSON.parse(this.named(JSON.stringify(value)))));
  }

  private findNames(): void {
    const name = (id: string | undefined, as: () => string): void => {
      if (id && !this.nonces.has(id)) this.nonces.set(id, as());
    };
    const spaces = this.app.stores.spaces.getState();
    const inRail = spaces.rail.flatMap((e) => (e.type === 'space' ? [e.id] : e.spaceIds));
    for (const id of inRail) {
      const named = [...this.nonces.values()];
      name(id, () => `space-${String(named.filter((n) => /^space-\d+$/u.test(n)).length + 1)}`);
      const space = this.nonces.get(id)!;
      spaces.spaces[id]?.categories.forEach((c, i) => {
        name(c.id, () => `${space}.${String(i + 1)}`);
      });
    }
    const { windows } = this.app.stores.messages.getState();
    const { lastMessage } = this.app.stores.conversations.getState();
    const chats = [...new Set([...Object.keys(windows), ...Object.keys(lastMessage)])].sort();
    for (const chat of chats as Chat[]) {
      const messages = [...this.loaded(chat), ...(lastMessage[chat] ? [lastMessage[chat]] : [])];
      for (const { nonce } of messages) {
        const sent = [...this.nonces.values()].filter((n) => n.startsWith('nonce-')).length;
        name(nonce, () => `nonce-${String(sent + 1)}`);
      }
    }
  }

  private state(): Map<string, unknown> {
    const { stores } = this.app;
    const out = new Map<string, unknown>();
    const session = stores.session.getState();
    out.set('session', {
      phase: session.phase,
      link: session.link,
      error: session.error?.kind ?? null,
      retrying: session.retrying,
      catchingUp: session.catchingUp,
      released: session.heldReleased,
      me: session.self,
    });
    const { byId, unread, readCursors, lastMessage } = stores.conversations.getState();
    for (const [id, chat] of Object.entries(byId)) out.set(`chat/${id}`, chat);
    for (const [id, { count, mentions }] of Object.entries(unread)) {
      if (count > 0 || mentions > 0) out.set(`unread/${id}`, [count, mentions]);
    }
    for (const [id, seq] of Object.entries(readCursors)) out.set(`cursor/${id}`, seq);
    for (const [id, message] of Object.entries(lastMessage)) out.set(`preview/${id}`, message);
    for (const [id, contact] of Object.entries(stores.contacts.getState().byId)) {
      out.set(`contact/${id}`, contact);
    }
    const { windows, gone } = stores.messages.getState();
    for (const [chat, w] of Object.entries(windows)) {
      out.set(`window/${chat}`, {
        ids: w.ids,
        flags: [w.hasMoreBefore, w.hasMoreAfter, w.anchoredToPresent, w.loading, w.loaded],
      });
      for (const [id, message] of Object.entries(w.byId)) out.set(`message/${id}`, message);
    }
    out.set('gone', Object.keys(gone).sort());
    for (const [chat, who] of Object.entries(stores.typing.getState().byConversation)) {
      if (Object.keys(who).length > 0) out.set(`typing/${chat}`, Object.keys(who).sort());
    }
    for (const [who, trust] of Object.entries(stores.identities.getState().trustById)) {
      out.set(`trust/${who}`, trust);
    }
    const ui = stores.ui.getState();
    out.set('selected', uiSelectors.selectedConversation(ui) ?? null);
    out.set('place', ui.selectedSpace);
    out.set('memberList', ui.memberListOpen);
    const { type, props } = ui.modal ?? {};
    out.set('modal', type === undefined ? null : [type, props?.page ?? props?.query ?? null]);
    const { appearance, notifications } = stores.settings.getState();
    const { themeId, shell, zoom } = appearance;
    out.set('look', {
      themeId,
      shell,
      zoom: (zoom * 100).toFixed(0),
      notifications: notifications.enabled,
    });
    for (const command of this.app.commands.all()) {
      if (command.owner !== 'core') continue;
      out.set(`command/${command.id}`, {
        title: command.title,
        category: command.category ?? null,
        keybind: command.keybind ?? null,
        aliases: command.aliases ?? [],
        inInputs: command.allowInInputs ?? false,
        global: command.global ?? false,
        hidden: command.hidden ?? false,
        enabled: this.app.commands.isEnabled(command),
      });
    }
    out.set(
      'toasts',
      ui.toasts.map((t) => [t.kind, t.message]),
    );
    for (const [key, text] of this.disk) {
      // A copy of the look for the time before unlocking: the native app needs none.
      if (key === 'snowdrop.appearance.boot' || key === 'snowdrop.settings') continue;
      const { data } = JSON.parse(text) as { data?: Record<string, unknown> };
      if (!data) {
        out.set(`disk/${key}`, JSON.parse(text));
        continue;
      }
      for (const [field, value] of Object.entries(data)) out.set(`disk/${key}/${field}`, value);
    }
    return out;
  }

  private note(acts: string[]): void {
    this.findNames();
    const isFirst = this.steps.length === 0;
    const now = new Map<string, string>();
    for (const [key, value] of this.state()) {
      if (value !== undefined) now.set(this.named(key), this.written(value));
    }
    const changed: string[] = [];
    for (const key of [...new Set([...this.known.keys(), ...now.keys()])].sort()) {
      const value = now.get(key);
      if (value === this.known.get(key)) continue;
      // All of the world at the start would be most of the file.
      const written = isFirst && value ? JSON.stringify(`sha:${sha(value)}`) : (value ?? 'null');
      changed.push(`${JSON.stringify(key)}:${written}`);
    }
    this.known = now;
    const answers = this.written(this.answers);
    for (const key of Object.keys(this.answers)) delete this.answers[key];
    this.steps.push(
      `{"acts":[${acts.join(',')}],"answers":${answers},"changed":{${changed.join(',')}}}`,
    );
  }

  write(name: string): void {
    const folder = fileURLToPath(new URL('../crates/app/tests/golden/', import.meta.url));
    mkdirSync(folder, { recursive: true });
    const steps = this.steps.join(',\n');
    writeFileSync(
      `${folder}${name}.json`,
      `{"latency":${String(this.latency)},"steps":[\n${steps}\n]}\n`,
    );
  }
}
