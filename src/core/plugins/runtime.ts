/**
 * Plugin lifecycle: start/stop, per-plugin contexts with automatic disposal,
 * enable state persisted in settings, and error isolation (a plugin that
 * throws while starting is marked failed and cleaned up; others carry on).
 */
import { resolveKeybinds, serializeKeybind, type Command } from '@/core/commands';
import { parseConversationId } from '@/core/domain';
import {
  createLogger,
  DisposableStore,
  ignored,
  type Disposer,
  type Unsubscribe,
} from '@/core/lib';
import type { Registries } from './registries';
import {
  coerceSetting,
  resolveSettings,
  type SettingsSchema,
  type SettingsValues,
} from './settings';
import { createPluginState } from './state';
import type {
  PluginContext,
  PluginDefinition,
  PluginHost,
  PluginLogger,
  PluginMessageActions,
} from './types';

/** How long a plugin's `start` or `stop` hook may take before it counts as hung. */
export const PLUGIN_HOOK_TIMEOUT_MS = 3000;

export type PluginStatus = 'stopped' | 'starting' | 'running' | 'failed';

/** A failure while the plugin was running (a hover action, a command, a transform…). */
export interface PluginRuntimeError {
  error: unknown;
  /** What failed, e.g. `hover action "remind"`. */
  where: string;
}

export interface PluginInfo {
  definition: PluginDefinition;
  enabled: boolean;
  status: PluginStatus;
  /** Why `start` failed (status 'failed'). */
  error?: unknown;
  /** The latest error from a running plugin; cleared by `retry` (a restart) or stop. */
  runtimeError?: PluginRuntimeError;
}

interface Slot {
  definition: PluginDefinition;
  status: PluginStatus;
  error?: unknown;
  runtimeError?: PluginRuntimeError;
  disposables?: DisposableStore;
  ctx?: PluginContext;
  /** Serialises start/stop per plugin. */
  chain: Promise<void>;
  /** Start and stop hooks that ran past their bound and have not settled yet (they keep running). */
  pendingHooks: Set<Promise<void>>;
}

export class PluginHookTimeoutError extends Error {
  override name = 'PluginHookTimeoutError';
}

export class DuplicatePluginError extends Error {
  override name = 'DuplicatePluginError';
}

export class PluginRuntime {
  private readonly slots = new Map<string, Slot>();
  private readonly listeners = new Set<() => void>();
  private snapshot: readonly PluginInfo[] = [];
  private settingsUnsub: Unsubscribe | null = null;
  /** Set by stopAll (the instance is being disposed): startAll never subscribes or starts after it. */
  private stopped = false;
  private readonly hookTimeoutMs: number;
  /**
   * Safe mode: no plugin ever starts (the required and on-by-default ones
   * included), so one that breaks start-up can always be escaped. The stored
   * on/off choices still change and are kept for the next normal start.
   */
  readonly safeMode: boolean;

  constructor(
    private readonly host: PluginHost,
    private readonly registries: Registries,
    plugins: readonly PluginDefinition[],
    options: { safeMode?: boolean; hookTimeoutMs?: number } = {},
  ) {
    this.safeMode = options.safeMode ?? false;
    this.hookTimeoutMs = options.hookTimeoutMs ?? PLUGIN_HOOK_TIMEOUT_MS;
    for (const definition of plugins) {
      if (this.slots.has(definition.id))
        throw new DuplicatePluginError(`Duplicate plugin id "${definition.id}"`);
      this.slots.set(definition.id, {
        definition,
        status: 'stopped',
        chain: Promise.resolve(),
        pendingHooks: new Set(),
      });
    }
    this.rebuildSnapshot();
  }

  // ─── Queries ──────────────────────────────────────────────────────────

  /** Stable snapshot for UIs (same array until something changes). */
  list(): readonly PluginInfo[] {
    return this.snapshot;
  }

  get(id: string): PluginInfo | undefined {
    return this.snapshot.find((p) => p.definition.id === id);
  }

  subscribe(fn: () => void): Unsubscribe {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  }

  isEnabled(id: string): boolean {
    const slot = this.slots.get(id);
    if (!slot) return false;
    if (slot.definition.required) return true;
    const entry = this.host.stores.settings.getState().plugins[id];
    return entry?.enabled ?? slot.definition.enabledByDefault ?? false;
  }

  // ─── Lifecycle ────────────────────────────────────────────────────────

  /**
   * Starts every enabled plugin and then follows the settings store, so
   * enabling/disabling from anywhere (settings UI, reset, import) takes
   * effect without a reload.
   */
  async startAll(): Promise<void> {
    if (this.stopped) return;
    await this.reconcile();
    // stopAll ran while plugins were starting: follow nothing on a stopped runtime.
    if (this.hasStopped()) return;
    this.settingsUnsub ??= this.host.stores.settings.subscribe((state, prev) => {
      // Only enablement changes matter here: changing a plugin's *settings*
      // must not restart it (or retry one that failed to start).
      if (state.plugins === prev.plugins) return;
      // Apply exactly the plugins whose flag changed: toggling A must never
      // restart B (or retry B if it failed).
      for (const id of this.slots.keys()) {
        if (state.plugins[id]?.enabled !== prev.plugins[id]?.enabled) void this.apply(id);
      }
    });
  }

  /**
   * Waits for the start and stop hooks that timed out earlier to settle, for no more than one more
   * hook bound. False when some are still running: a second instance must not run beside them.
   */
  private async settleHooks(slot: Slot): Promise<boolean> {
    if (slot.pendingHooks.size === 0) return true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const gaveUp = new Promise<'timeout'>((resolve) => {
      timer = setTimeout(() => {
        resolve('timeout');
      }, this.hookTimeoutMs);
    });
    try {
      // A hook started meanwhile joins the set, so look again after each round.
      while (slot.pendingHooks.size > 0) {
        const outcome = await Promise.race([Promise.all([...slot.pendingHooks]), gaveUp]);
        if (outcome === 'timeout') return false;
      }
      return true;
    } finally {
      clearTimeout(timer);
    }
  }

  private hookStillRunning(slot: Slot): PluginHookTimeoutError {
    return new PluginHookTimeoutError(
      `${slot.definition.name}'s previous start or stop has not finished yet`,
    );
  }

  /** A method, so the check after an await isn't narrowed away by the one before it. */
  private hasStopped(): boolean {
    return this.stopped;
  }

  async stopAll(): Promise<void> {
    this.stopped = true;
    this.settingsUnsub?.();
    this.settingsUnsub = null;
    await Promise.all([...this.slots.keys()].map((id) => this.stop(id)));
  }

  /**
   * Persists the choice. Once running, the settings subscription applies it
   * (once); before startAll there's no subscription, so it's applied here.
   * Resolves when the plugin has started/stopped.
   */
  async setEnabled(id: string, enabled: boolean): Promise<void> {
    const slot = this.slots.get(id);
    if (!slot || (slot.definition.required && !enabled)) return;
    this.host.stores.settings.getState().setPluginEnabled(id, enabled);
    if (!this.settingsUnsub) await this.apply(id);
    else await slot.chain;
  }

  /**
   * The card's Retry button: starts a failed (enabled) plugin again, or
   * restarts a running one that has reported a runtime error.
   */
  async retry(id: string): Promise<void> {
    // A start or stop that timed out is still running: a second instance would run beside it, so
    // Retry waits for it to settle (outside the queue, which a disable must still be able to use),
    // but for no more than one more hook bound. After that it starts nothing and the card says why.
    // (Every other start waits the same way, in `startSlot`.)
    const waiting = this.slots.get(id);
    if (waiting && !(await this.settleHooks(waiting))) {
      const error = this.hookStillRunning(waiting);
      if (waiting.status === 'failed') waiting.error = error;
      this.report(error, id, 'retry');
      this.changed();
      return;
    }
    await this.enqueue(id, async (slot) => {
      if (!this.isEnabled(id)) return;
      if (slot.status === 'running') await this.stopSlot(slot);
      // A disable queued meanwhile has already flipped the flag: it wins.
      if (!this.isEnabled(id)) return;
      await this.startSlot(slot);
    });
  }

  /**
   * Records an error a running plugin caused outside start/stop (Registries'
   * `onError` routes here in the app), so its card can show it with Retry.
   * Ids that aren't plugins (`core`) are ignored.
   */
  reportRuntimeError(id: string, error: unknown, where: string): void {
    const slot = this.slots.get(id);
    if (!slot || (slot.status !== 'running' && slot.status !== 'starting')) return;
    slot.runtimeError = { error, where };
    this.changed();
  }

  private apply(id: string): Promise<void> {
    if (this.safeMode) {
      // Nothing starts; only the card's stored on/off needs to show.
      this.changed();
      return Promise.resolve();
    }
    return this.isEnabled(id) ? this.start(id) : this.stop(id);
  }

  /** Brings every plugin in line with its flag; failed ones wait for retry(). */
  private async reconcile(): Promise<void> {
    await Promise.all(
      [...this.slots.values()].map((slot) => {
        const id = slot.definition.id;
        if (!this.isEnabled(id)) return this.stop(id);
        return slot.status === 'failed' ? Promise.resolve() : this.start(id);
      }),
    );
  }

  start(id: string): Promise<void> {
    return this.enqueue(id, (slot) => this.startSlot(slot));
  }

  stop(id: string): Promise<void> {
    return this.enqueue(id, (slot) => this.stopSlot(slot));
  }

  private async startSlot(slot: Slot): Promise<void> {
    const id = slot.definition.id;
    // Start/stop are serialised per plugin, so 'starting' is never observed here.
    if (this.safeMode || this.stopped || slot.status === 'running') return;
    const enabledBefore = this.isEnabled(id);
    // Whatever the way in (enable, Retry, reload), no second instance beside a hung hook.
    if (!(await this.settleHooks(slot))) {
      const error = this.hookStillRunning(slot);
      slot.status = 'failed';
      slot.error = error;
      this.report(error, id, 'start');
      this.changed();
      return;
    }
    // The wait above can be long, and a stopAll or a disable may have come meanwhile (safe mode
    // is fixed for the runtime's life, and was checked on the way in).
    if (this.hasStopped() || (enabledBefore && !this.isEnabled(id))) {
      this.changed();
      return;
    }
    const disposables = new DisposableStore((error) => {
      this.report(error, id, 'dispose');
    });
    const ctx = this.createContext(slot.definition, disposables);
    slot.disposables = disposables;
    slot.ctx = ctx;
    slot.status = 'starting';
    delete slot.error;
    delete slot.runtimeError;
    this.changed();
    try {
      await this.bounded(
        slot,
        () => slot.definition.start(ctx),
        `${slot.definition.name} didn't start in time`,
      );
      slot.status = 'running';
    } catch (error) {
      // Undo whatever it registered before failing.
      disposables.dispose();
      slot.status = 'failed';
      slot.error = error;
      delete slot.disposables;
      delete slot.ctx;
      this.report(error, id, 'start');
    }
    this.changed();
  }

  private async stopSlot(slot: Slot): Promise<void> {
    const id = slot.definition.id;
    if (slot.status !== 'running') {
      if (slot.status === 'failed' && !this.isEnabled(id)) {
        slot.status = 'stopped';
        delete slot.error;
        this.changed();
      }
      return;
    }
    let hung: unknown;
    try {
      const { ctx } = slot;
      if (ctx)
        await this.bounded(
          slot,
          () => slot.definition.stop?.(ctx),
          `${slot.definition.name} didn't stop in time`,
        );
    } catch (error) {
      this.report(error, id, 'stop');
      if (error instanceof PluginHookTimeoutError) hung = error;
    }
    slot.disposables?.dispose();
    delete slot.disposables;
    delete slot.ctx;
    delete slot.runtimeError;
    if (hung) {
      slot.status = 'failed';
      slot.error = hung;
    } else {
      slot.status = 'stopped';
    }
    this.changed();
  }

  /** Runs a plugin hook, giving up (rejecting) when it hasn't settled within the bound. */
  private async bounded(slot: Slot, run: () => unknown, message: string): Promise<void> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<never>((_, reject) => {
      timer = setTimeout(() => {
        reject(new PluginHookTimeoutError(message));
      }, this.hookTimeoutMs);
    });
    try {
      const hook = new Promise<unknown>((resolve) => {
        resolve(run());
      });
      // Remembered while it has not settled, so a Retry after the bound does not start another
      // instance beside it.
      const settled = hook.then(
        () => undefined,
        ignored('a plugin hook that ran past its bound; the bound already reported it'),
      );
      slot.pendingHooks.add(settled);
      void settled.then(() => {
        slot.pendingHooks.delete(settled);
      });
      await Promise.race([hook, timeout]);
    } finally {
      clearTimeout(timer);
    }
  }

  private enqueue(id: string, fn: (slot: Slot) => Promise<void>): Promise<void> {
    const slot = this.slots.get(id);
    if (!slot) return Promise.resolve();
    slot.chain = slot.chain.then(() => fn(slot));
    return slot.chain;
  }

  private changed(): void {
    this.rebuildSnapshot();
    for (const fn of [...this.listeners]) {
      try {
        fn();
      } catch (error) {
        createLogger('plugins').error('plugin runtime listener failed', error);
      }
    }
  }

  private rebuildSnapshot(): void {
    this.snapshot = [...this.slots.values()].map((slot) => {
      const info: PluginInfo = {
        definition: slot.definition,
        enabled: this.isEnabled(slot.definition.id),
        status: slot.status,
      };
      if (slot.error !== undefined) info.error = slot.error;
      if (slot.runtimeError) info.runtimeError = slot.runtimeError;
      return info;
    });
  }

  private report(error: unknown, id: string, where: string): void {
    if (this.host.onError) this.host.onError(error, id, where);
    else createLogger(`plugins:${id}`).error(`failed during ${where}`, error);
  }

  // ─── Context ──────────────────────────────────────────────────────────

  private createContext(definition: PluginDefinition, disposables: DisposableStore): PluginContext {
    const id = definition.id;
    const r = this.registries;
    const settingsStore = this.host.stores.settings;
    const schema: SettingsSchema = definition.settings ?? {};
    const track = (disposer: Disposer): Disposer => disposables.add(disposer);
    const read = (): SettingsValues<SettingsSchema> =>
      resolveSettings(schema, settingsStore.getState().plugins[id]?.settings ?? {});

    const pluginLog = createLogger(`plugins:${id}`);
    const log: PluginLogger = {
      info: (...args) => {
        pluginLog.info(joinLogArgs(args));
      },
      warn: (...args) => {
        pluginLog.warn(joinLogArgs(args));
      },
      error: (...args) => {
        pluginLog.error(joinLogArgs(args));
      },
    };

    const unavailable = (): never => {
      throw new Error('Message actions are not available in this host');
    };
    const actions: PluginMessageActions = this.host.messages ?? {
      reply: unavailable,
      react: unavailable,
      copy: unavailable,
    };
    const stores = this.host.stores;

    // Like commands and slash commands, every other registry rejects a second entry with the same
    // id from one plugin (React keys derive from the id), so the plugin's start fails loudly.
    const unique = (
      list: { list(): readonly { owner: string; id: string }[] },
      kind: string,
      entryId: string,
    ): void => {
      if (list.list().some((e) => e.owner === id && e.id === entryId))
        throw new Error(`${kind} "${entryId}" is already registered`);
    };

    // A plugin keybind that a core command already holds never fires (core wins). Said once per
    // start in the plugin's card, and each collision in the log, so a dead key is never silent.
    let keybindReported = false;
    const noteKeybindConflict = (command: Command): void => {
      if (!command.keybind) return;
      const commands = r.commands.all();
      const bindings = resolveKeybinds(commands, settingsStore.getState().keybinds);
      const mine = bindings.get(command.id);
      if (!mine) return;
      const combo = serializeKeybind(mine);
      const core = commands.find((c) => {
        const kb = bindings.get(c.id);
        return c.owner === 'core' && c.id !== command.id && kb && serializeKeybind(kb) === combo;
      });
      if (!core) return;
      const message = `Keybind ${command.keybind} of "${command.id}" is already used by core command "${core.id}", so it does nothing`;
      pluginLog.warn(message);
      if (keybindReported) return;
      keybindReported = true;
      const error = new Error(message);
      const where = `command "${command.id}" keybind`;
      this.report(error, id, where);
      this.reportRuntimeError(id, error, where);
    };

    let styleCounter = 0;
    return {
      pluginId: id,
      settings: {
        get: (key) => read()[key] as never,
        set: (key, value) => {
          const def = schema[key];
          if (!def) return;
          settingsStore.getState().setPluginSetting(id, key, coerceSetting(def, value));
        },
        all: read,
        subscribe: (fn) =>
          track(
            settingsStore.subscribe((state, prev) => {
              if (state.plugins[id]?.settings !== prev.plugins[id]?.settings) fn(read());
            }),
          ),
      },
      commands: {
        register: (command) => {
          const off = track(r.commands.register(command, id));
          noteKeybindConflict(command);
          return off;
        },
        execute: (commandId) => r.commands.execute(commandId),
      },
      keys: {
        addLayer: (layer) => {
          if (r.keyLayers.layers().some((e) => e.owner === id && e.layer.id === layer.id))
            throw new Error(`Key layer "${layer.id}" is already registered`);
          return track(r.keyLayers.add(layer, id));
        },
      },
      composer: {
        addAccessory: (entryId, component) => {
          unique(r.composerAccessories, 'Composer accessory', entryId);
          return track(r.composerAccessories.add({ id: entryId, component, owner: id }));
        },
      },
      statusBar: {
        addItem: (entryId, component) => {
          unique(r.statusItems, 'Status item', entryId);
          return track(r.statusItems.add({ id: entryId, component, owner: id }));
        },
      },
      slash: {
        register: (command) => {
          if (r.findSlash(command.name))
            throw new Error(`Slash command "/${command.name}" already exists`);
          return track(r.slash.add({ ...command, name: command.name.toLowerCase(), owner: id }));
        },
      },
      send: {
        addTransform: (transform) => track(r.sendTransforms.add({ transform, owner: id })),
        addTypingGuard: (guard) => track(r.typingGuards.add({ guard, owner: id })),
      },
      messages: {
        reply: (message) => {
          actions.reply(message);
        },
        react: (message, emoji) => actions.react(message, emoji),
        copy: (message) => actions.copy(message),
        addAccessory: (entryId, component) => {
          unique(r.messageAccessories, 'Message accessory', entryId);
          return track(r.messageAccessories.add({ id: entryId, component, owner: id }));
        },
        addDecoration: (entryId, component) => {
          unique(r.messageDecorations, 'Message decoration', entryId);
          return track(r.messageDecorations.add({ id: entryId, component, owner: id }));
        },
        addHoverAction: (action) => {
          unique(r.hoverActions, 'Hover action', action.id);
          return track(r.hoverActions.add({ ...action, owner: id }));
        },
      },
      menus: {
        add: (location, item) => {
          unique(r.menus[location], 'Menu item', item.id);
          return track(r.menus[location].add({ ...item, owner: id }));
        },
      },
      headerBar: {
        addButton: (button) => {
          unique(r.headerButtons, 'Header button', button.id);
          return track(r.headerButtons.add({ ...button, owner: id }));
        },
      },
      settingsPanels: {
        add: (panel) => {
          unique(r.settingsPanels, 'Settings panel', panel.id);
          return track(r.settingsPanels.add({ ...panel, owner: id }));
        },
      },
      styles: {
        inject: (css, styleId) => {
          const entryId = styleId ?? `style-${++styleCounter}`;
          unique(r.styles, 'Style', entryId);
          return track(r.styles.add({ id: entryId, css, owner: id }));
        },
      },
      notifications: {
        addBooster: (boost) => track(r.notificationBoosters.add({ boost, owner: id })),
      },
      conversations: {
        get: (conversationId) => stores.conversations.getState().byId[conversationId],
        isDirect: (conversationId) =>
          (stores.conversations.getState().byId[conversationId]?.kind ??
            parseConversationId(conversationId)?.kind) === 'direct',
      },
      stores,
      state: (initial) => {
        const state = createPluginState(initial, (error) => {
          this.report(error, id, 'state listener');
        });
        track(() => {
          state.clear();
        });
        return state;
      },
      backend: {
        kind: this.host.backend.kind,
        status: () => this.host.backend.status(),
        sendText: (conversationId, text) => this.host.backend.sendText(conversationId, text),
        onMessage: (fn) => track(this.host.backend.onMessage(fn)),
      },
      toast: (message, kind = 'info') => {
        this.host.toast(message, kind, id);
      },
      log,
      onDispose: (fn) => track(fn),
    };
  }
}

/** Plugin `log.*(...args)` calls joined into one line for the scoped logger. */
function joinLogArgs(args: readonly unknown[]): string {
  return args
    .map((a) => {
      if (typeof a === 'string') return a;
      if (a instanceof Error) return a.stack ?? `${a.name}: ${a.message}`;
      try {
        return JSON.stringify(a);
      } catch {
        return String(a);
      }
    })
    .join(' ');
}
