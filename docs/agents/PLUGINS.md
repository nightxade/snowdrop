# Plugin runtime: internals

The author guide is [../PLUGINS.md](../PLUGINS.md); keep it in step with `src/core/plugins/types.ts`.

Code: `core/plugins/` (`runtime.ts`, `registries.ts`, `settings.ts`). Slot props are typed
(`ComponentLike<P>`), so core stays React-free and `ui/` renders them inside per-plugin error boundaries.
The host side (`ctx.messages`, `ctx.backend`, toasts, error reporting) is `app/pluginHost.ts`.

## Lifecycle and auto-disposal

- The `PluginRuntime` starts every enabled plugin after the initial sync
  (`snowdrop.start()`), then follows the settings store: toggling a plugin
  anywhere (its card, a settings reset, an import) starts or stops exactly
  that plugin, with no reload.
- Each start gets a fresh `PluginContext`. **Every registration returns a
  disposer and is tracked**; when the plugin stops, all of them are undone in
  one go (commands, slash commands, transforms, UI contributions, styles, key
  layers, store subscriptions made through `ctx.settings.subscribe` or
  `ctx.backend.onMessage`).
- For anything else — timers, DOM listeners, your own store subscriptions —
  use `ctx.onDispose(fn)`:

  ```ts
  const off = ctx.stores.conversations.subscribe((state, previous) => {
    if (state.byId !== previous.byId) ctx.log.info('conversations changed');
  });
  ctx.onDispose(off);
  ```

- You may call a disposer yourself to remove one registration early (e.g. a
  style that follows a setting, see Relative Timestamps); calling it again on
  stop is harmless.
- Start and stop are serialised per plugin, so a fast on/off/on can't
  interleave. `start` may be async; the plugin counts as running when it
  resolves.
- `start` and `stop` each get 3 seconds (`PLUGIN_HOOK_TIMEOUT_MS`). A hook that
  hasn't settled by then marks the plugin **failed** ("didn't start in time" /
  "didn't stop in time"), its registrations are undone, and shutdown carries
  on without it; it can still be switched off. A plugin whose `stop` hangs
  therefore shows as failed even while it is switched off, until it is toggled
  again. Don't leave a hook waiting on something that may never happen.
- A hook that timed out keeps running in the background. No start path
  (switching the plugin off and on, **Retry**, a reload) runs a second instance
  beside it: each waits for every such hook to settle, for at most one more
  hook bound, and then starts the plugin again. If a hook is
  still pending after that, nothing starts: the plugin stays failed and
  its card says the previous start or stop has not finished yet (switching the
  plugin off still works). Timers or network a plugin
  made itself are not undone by the timeout.
- After the app shuts the runtime down nothing starts again, and a plugin
  that was switched off while a Retry was queued stays off. A start that waited
  for a hung hook checks again afterwards: a shutdown, safe mode or a disable
  that came meanwhile means it starts nothing.

## Settings and errors

- Stored values are untrusted: every read and write goes through `coerceSetting`.
- Callbacks the UI calls go through `Registries.invoke` / `isVisible`; their errors, and command and
  transform errors, reach `PluginRuntime.reportRuntimeError` and show on the plugin's card with Retry.
- `onMessage` is fed by `SyncService`'s `messageArrived`; re-deliveries do not fire it.
