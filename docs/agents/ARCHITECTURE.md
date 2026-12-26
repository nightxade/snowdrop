# Architecture

A single-page React app over a React-free core. The core owns the domain model, transport contract,
state, persistence and every rule about messages; the UI reads stores and calls services.
`createSnowdrop` (`src/app/createSnowdrop.ts`) wires it all together.

## Principles and guardrails

1. **UX first:** fast, predictable, keyboard-drivable; design empty, loading and error states.
2. **Honest to Signal:** borrow the rail / sidebar / chat / members layout, never invent what the
   protocol cannot back (no fake presence). Spaces and categories are local only.
3. **Privacy by default:** no telemetry, no CDNs, nothing fetched that the user did not ask for.
4. **Composable:** explicit contracts; extend through typed extension points, never monkey-patching.

- No Signal or Discord assets, fonts, sounds, copy, trade dress or trademarks in the UI. "Works with
  Signal via signal-cli" is fine; endorsement is not. No unread pill on the rail edge.
- Check for name collisions before adopting a name or logo.
- Dependencies must be MIT, ISC, Apache-2.0, BSD or OFL. Re-run `node scripts/gen-licences.mjs`, then
  Prettier, after changing them.
- signal-cli (GPL-3.0) stays a separate process; our changes to it live in `patches/`, under its licence.
- Prefer a maintained library for anything with hard a11y or interaction behaviour, wrapped in a thin
  `ui/primitives` component.

## Code conventions

- Named exports only; one component per file, named after it; components about 200 lines or less.
- No `any`: `unknown` plus narrowing at boundaries.
- Components read stores through selector hooks, never whole-store subscriptions.
- CSS Modules next to the component; tokens only, raw hex only in `tokens.css` and theme files.
- Tests colocated as `*.test.ts(x)`. Comments say why, not what.

## Commands

| Command                   | What it does                                           |
| ------------------------- | ------------------------------------------------------ |
| `npm run dev` / `preview` | Dev server / built app, both with the signal-cli proxy |
| `npm run build`           | Type-check and build to `dist/` (with CSP and notices) |
| `npm run typecheck`       | TypeScript only                                        |
| `npm run lint`            | ESLint, then `scripts/verify-boundaries.mjs`           |
| `npm test`                | All Vitest suites                                      |
| `npm run format:check`    | Prettier                                               |
| `npm run journeys`        | User journeys in real WebKitGTK (below)                |

The full gate is `typecheck`, `lint`, `format:check`, `test`, `build`. Desktop commands are in
[../DESKTOP.md](../DESKTOP.md); Rust gates are `cargo build`, `test` and `clippy` in `src-tauri/`.

## Source layout

```text
src/
  main.tsx    entry: safe mode, mounts <App>
  app/        composition root, backend registry, providers, plugin host
  core/       no React: domain lib backend persistence stores services commands plugins themes configTier
  ui/         primitives hooks features/* plugins styles
  platform/   Tauri-only code
  test/       helpers and app-level tests
src-tauri/    desktop shell (Rust)      devserver/  Vite plugins: CSP, proxy guard, notices
journeys/     WebKitGTK journeys        scripts/    build and check scripts
patches/      signal-cli patches
```

## Layers and dependency rules

```mermaid
flowchart TD
  main["src/main.tsx<br/>(entry)"] --> app
  app["app/<br/>composition root"] --> features
  app --> uiplugins
  app --> services
  app --> adapters
  features["ui/features/*<br/>product areas"] --> hooks
  features --> primitives
  features --> services
  uiplugins["ui/plugins<br/>built-ins with UI"] --> hooks
  uiplugins --> primitives
  uiplugins --> plugins
  hooks["ui/hooks<br/>React context + hooks"] --> services
  primitives["ui/primitives<br/>presentational only"]
  plugins["core/plugins<br/>runtime + registries"] --> services
  plugins --> commands
  services["core/services<br/>sync, send, history, notifications"] --> contract
  services --> persistence
  services --> stores
  adapters["core/backend/mock<br/>core/backend/signal-cli"] --> contract
  contract["core/backend/types.ts<br/>ChatBackend contract"] --> domain
  stores["core/stores<br/>zustand/vanilla"] --> persistence
  themes["core/themes"] --> stores
  commands["core/commands"] --> lib
  persistence["core/persistence"] --> domain
  domain["core/domain<br/>pure types + helpers"]
  lib["core/lib<br/>leaf utilities"]
```

An arrow means "may import". Arrows are transitive downwards (a feature may
also import `core/domain`, `core/stores`, `core/themes`…); the diagram shows
the main edges, not every one.

| Layer                     | Responsibility                                                                                                                                                                                  |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `core/lib`                | Typed `Emitter`, `Clock`/`Scheduler` (+ `ManualScheduler` for tests), `DisposableStore`, `ObservableList`, nonces.                                                                              |
| `core/domain`             | Pure types (`Message`, `Conversation`, `Contact`…) and pure helpers (markdown → ranges, grouping, fuzzy, ids).                                                                                  |
| `core/backend/types.ts`   | The `ChatBackend` contract, `BackendEvents`, and `BackendKind` (an open set of registered kinds).                                                                                               |
| `core/backend/mock`       | Seeded demo world with simulated activity.                                                                                                                                                      |
| `core/backend/signal-cli` | JSON-RPC over HTTP + SSE adapter for a local signal-cli daemon ([SIGNAL_CLI.md](SIGNAL_CLI.md)).                                                                                                |
| `core/persistence`        | `MessageRepository` (memory and IndexedDB), versioned key-value settings storage.                                                                                                               |
| `core/stores`             | zustand vanilla stores, one slice per file, plus memoised selectors.                                                                                                                            |
| `core/services`           | `SyncService`, `SendService`, `HistoryService`, `NotificationService`, `ReceiptBuffer`, history export.                                                                                         |
| `core/commands`           | `CommandRegistry`, keybind parsing/matching (`KeybindDispatcher`), key layers (`KeyLayerStack`), core command ids.                                                                              |
| `core/plugins`            | `PluginRuntime`, `Registries` (extension points), settings schemas, headless built-in plugins.                                                                                                  |
| `core/themes`             | Token names, built-in themes, the theme engine, the CSS sanitiser, theme import/export.                                                                                                         |
| `ui/primitives`           | Buttons, menus, dialogs, `Slot`/`PluginBoundary`… Thin wrappers over Radix, cmdk, frimousse, dnd-kit, sonner.                                                                                   |
| `ui/hooks`                | `useSnowdrop()` (`AppServices`), `useObservableList`, layout state, roving focus, focus targets, text surfaces.                                                                                 |
| `ui/features/*`           | One folder per product area: `rail`, `sidebar`, `chat`, `members`, `settings`, `switcher`, `onboarding`, `spaces`, `conversation`, `shell`, `search`, `newChat`, `groups`, `forward`, `safety`. |
| `ui/plugins`              | Built-in plugins that render UI (Relative Timestamps, Message Tools, Pronoun & Notes Badge, Vim Mode, Keyword Alerts' UI half).                                                                 |
| `ui/styles`               | `tokens.css` (the Dusk base theme), `global.css`, `reset.css`.                                                                                                                                  |
| `app`                     | `createSnowdrop`, the backend registry (`backends.ts`), the plugin host (`pluginHost.ts`), core commands, `deferredBackend`/`Repository`, `App`.                                                |

### The rules

These are enforced on every source file by `eslint.config.js`
(`import-x/no-restricted-paths` zones plus `no-restricted-imports`):

1. `core/**` must not import `ui/**` or `app/**`, nor `react`, `react-dom` or
   React-bound zustand entry points. Stores use `zustand/vanilla`, so services
   and plugins run headless (tests, workers).
2. `core/domain` and `core/lib` are leaves: they import nothing else from
   `core`.
3. `ui/primitives` must not import `ui/features`, `core/**` or `app/**`. They
   are pure presentational components.
4. A feature (`ui/features/<name>/**`) may import another feature only through
   that feature's `index.ts`.
5. `ui/hooks` must not import `ui/features` or `ui/plugins` (they build on
   it). `ui/plugins` may import `core`, `ui/primitives`, `ui/hooks` and a
   feature's `index.ts`, never a feature's internals or `app/`.
6. The adapters under `core/backend/mock` and `core/backend/signal-cli` may
   only be imported by `app/` (the composition root); not by `ui/`, the rest
   of `core/`, or top-level files such as `src/main.tsx`. Test files may
   import the mock directly.
7. Named exports only (`no-restricted-syntax` on `export default`), and no
   import cycles (`import-x/no-cycle`).
8. Inside `core`, the backend contract sits below stores and persistence:
   `core/backend` must not import `core/stores` or `core/persistence` (shared
   types such as `DesktopConnection` and `KeyValueStorage` live in
   `core/backend` or `core/lib`), and `core/stores` and `core/persistence` may
   import from `core/backend` with `import type` only
   (`@typescript-eslint/no-restricted-imports`). Test files are exempt.

`ui/features` and `ui/plugins` reach the composed app through
`AppServices` (declared in `ui/hooks/SnowdropContext.tsx`), which the concrete
`Snowdrop` satisfies structurally. That keeps features from importing `app/`.

### How lint proves the rules still fire

`scripts/verify-boundaries.mjs` writes fixture files into each layer, lints them with the real config and
fails unless each reports exactly the expected rules. Add a case to its `cases` table with every new layer
or rule.

## The composition root

`createSnowdrop(options)` (synchronous) builds one instance:

1. Loads persisted state with `loadVersioned` and creates the stores
   (`createStores`), then binds them back to storage with `bindPersistence`
   (the `local` store is debounced: drafts change per keystroke).
2. Picks the transport from `settings.connection.backend`, **once per
   instance**, by looking it up in the backend registry (`app/backends.ts`;
   the default, before the user has chosen, is `mock`). Switching transport
   means a new instance: `main.tsx` reloads the page (`App`'s
   `onBackendChange`). The registration says where history lives:
   - `mock`: in memory, because the demo world is regenerated relative to
     "now" on each launch.
   - `signal-cli`: IndexedDB (`snowdrop-signal-cli`), because the daemon keeps
     no history. Falls back to memory when IndexedDB is missing.

   The settings are parsed against the registry too
   (`createSettingsSchema({ isBackendKind })`): a stored kind this build
   doesn't register reads as "not chosen", so the welcome screen shows.

3. Creates `Registries`, `SendService`, `SyncService` and `HistoryService`
   with explicit dependencies (backend, repository, stores, clock, scheduler,
   a shared `ReceiptBuffer`, an error reporter).
4. Creates the `PluginRuntime` with `withUiPlugins(BUILTIN_PLUGINS)` and a
   `PluginHost` (`pluginHost.ts`: stores, a narrow backend facade, message
   actions, toasts, error reporting). `Registries`' error handler logs plugin
   failures and records them on the plugin (`reportRuntimeError`), so its card
   shows them with Retry.
5. Creates `NotificationService` (fed by `sync.on('messageArrived')`,
   `'pollActivity'`, `'reactionActivity'` and `'messageRemoved'`, boosted by
   `registries.boostReason`) and the `KeybindDispatcher`.
6. Registers the core commands that need no view state (`coreCommands.ts`:
   switcher, settings, shortcuts, member list, mark read, spaces, theme
   commands…). Commands that need view order are registered by the UI against
   the same ids (`useCoreCommands`, `useChatCommands`).
7. When given a `document`, applies appearance (`applyAppearance`) and
   re-applies it when appearance settings, Custom CSS, custom themes or plugin
   styles change. Safe mode passes empty Custom CSS and no imported themes, and the plugin runtime never starts a plugin.

`snowdrop.start()` then connects and runs the initial sync, restores the outbox,
runs the registration's `onStarted` (the demo seeds its spaces, once), starts
plugins and notifications, and wires the registration's `attach` (the demo's
liveliness switch). A
failed start (e.g. signal-cli has no account yet) can simply be retried.
`flush()` writes debounced state (called on `pagehide` and before reloads);
`dispose()` tears everything down.

### Lazy adapters: `deferredBackend` and `deferredRepository`

Each adapter is its own chunk, loaded by its registration's `load()`. Services are wired synchronously,
so `connectBackend` hands them a `deferredBackend`: a `ChatBackend` that forwards to the adapter once
loaded (the `FORWARDING` table in `deferredBackend.ts` says how for each member) and reports `connecting`
until then. A failed chunk load reports `error`, and the next `connect()` imports again.

Every `ChatBackend` method exists on every adapter. What works is in `capabilities`, a subscribable set of
`Feature`s (`core/backend/types.ts`, `features.ts`); version-dependent ones appear after `connect()`. A
registration declares the version-independent `features` up front, and `backends.test.ts` checks them
against the adapter's static `FEATURES`. Unsupported methods throw `UnsupportedError`.

`deferredRepository(ready)` does the same for `IdbMessageRepository.open()`:
a `Proxy` that awaits the real repository before forwarding each call.

## Data flow

```mermaid
flowchart LR
  subgraph transport["Transport"]
    be["ChatBackend<br/>(mock / signal-cli)"]
  end
  subgraph core["core"]
    sync["SyncService<br/>ordered queue"]
    send["SendService<br/>optimistic + outbox"]
    hist["HistoryService<br/>windows"]
    repo[("MessageRepository")]
    stores["stores"]
    notif["NotificationService"]
  end
  ui["UI<br/>selector hooks"]
  be -- "events" --> sync
  sync --> repo
  sync --> stores
  sync -- "message" --> notif
  ui -- "actions" --> send
  send -- "send / edit / react" --> be
  send --> repo
  send --> stores
  ui -- "open / page / jump" --> hist
  hist --> repo
  hist -- "fetchHistory" --> be
  hist --> stores
  stores --> ui
```

The UI never subscribes to the backend. It reads stores through selector hooks
and calls services (or runs commands).

### Incoming: backend events → SyncService → repository and stores

Adapters translate protocol quirks into the domain-level `BackendEvents`
(`message`, `messageEdited`, `messageDeleted`, `messagePinned`, `reaction`,
`receipt`, `typing`, `readSync`, `conversationUpdated`, `contactUpdated`,
`status`, `checkpoint`, `caughtUp`, `catchingUp`). `SyncService` subscribes once:

- **Ephemeral events apply immediately:** `status`, `typing` and
  `contactUpdated` go straight to their stores.
- **`caughtUp`**, **`catchingUp`** (and every `message`, once it has been
  processed) drive a `CatchUpTracker`, exposed as `stores.session.catchingUp`: true from
  `start()` (and again after a reconnect that followed being offline, or when
  signal-cli reports it reconnected to the server by itself) until the backend
  reports it caught up with the server's queue, a quiet period with no
  processed messages (measured where notifications are decided; it never ends
  while events are still waiting in the adapter's or the sync engine's queue), or a ceiling, whichever comes first. The sidebar freezes
  order/badges and shows "Loading…" previews while it's true
  (`useSidebarModel`, `useRowState`). The same tracker also sets
  `stores.session.notificationsHeld`, which `NotificationService` checks, so
  the two always end together; they were once separate trackers, and the
  sidebar's ending first brought back previews cycling through a backlog. The
  ceiling is ~20s, or 2 minutes with a backend that sends `catchingUp` (so
  `caughtUp` is reliable), so a long backlog after waking from sleep neither
  cycles the previews nor notifies. With a backend that also orders `catchingUp` before every
  message of the new connection (patch 0020, from build 23), a run started by it has no
  quiet period at all: it ends only on `caughtUp` or that ceiling (logged at
  warn), because silence right after a wake is not an end. A `caughtUp` that
  was already queued when a newer catch-up began is ignored. If our own stream
  drops and returns, a hold with no strict run in progress restarts with the
  quiet period (signal-cli may not have reconnected, so no `caughtUp` is
  promised); a `catchingUp` that follows upgrades it. signal-cli only sends
  `caughtUp` and `catchingUp` with the `receiveCaughtUp` and
  `receiveCatchingUp` patches (`patches/signal-cli/README.md`), and only on its JSON-RPC
  channel (the desktop app's); the HTTP daemon's event stream carries `receive` alone, so
  over HTTP the adapter drops the `catchingUpSignal`/`orderedCatchingUp` features and, like
  other backends, relies on the quiet-period/ceiling fallback.
- **Everything else goes through one ordered queue,** so an edit can never
  overtake the message it edits and a group refresh can't be overtaken by the
  next message. A handler that throws is reported and skipped; it never stalls
  the queue.
- **The queue is gated on the initial sync.** While `start()` loads self,
  contacts, conversations and read cursors (and, for the mock, seeds the newest
  history page per conversation), incoming events are parked in a backlog and
  replayed afterwards against real read cursors, so messages that arrived while
  the app was closed count as unread. The backlog survives a failed start.
- **A message** is upserted with `mergeDuplicate` (re-deliveries merge, never
  duplicate), appended to windows anchored to the present
  (`messages.appendLive`), bumps conversation activity and the sidebar preview
  (`conversations.noteLatest`), clears that author's typing state and, if new,
  updates unread/mention counts and emits `sync.on('message')` (feeds
  `NotificationService`) and `sync.on('messageArrived')` with `live: false`
  for messages parked behind the initial sync (feeds plugins'
  `ctx.backend.onMessage`). A re-delivery neither re-counts nor re-notifies.
- Edits older than the stored edit are ignored; deletes, pins and reactions
  update the stored row and the loaded window in place; receipts only ever
  advance status (`advanceStatus`); disappearing messages are purged on a timer
  and remembered as tombstones so a replay can't resurrect them.
- **A disappearing message's countdown starts when it is read**, as on Signal
  Desktop: the adapter stores someone else's message with only its duration
  (`expiresAfterReadMs`), and `SyncService` sets `expiresAt` when the read
  position passes it (the user reads the chat, a read sync from the phone, a
  message the user sent from another device) and schedules the purge. The
  user's own messages count down from the send (`expiresAt` set when sent or
  synced). Imported history keeps its own archive-driven start
  (`readHistoryMessages`).
- **Reactions and poll votes on the user's own messages** are news, as on
  Desktop: the send time of the target goes into `localStore.unreadActivity`
  (never the unread badge), and while the user is looking at the chat it is
  read at once. Reading a chat (`markReadLocally`) clears it and sends one
  sync-only read per target, authored by the user, so the phone drops its
  notification (only with a signal-cli that can sync alone, `supportsReadSync`;
  older builds send nothing, as before). `sync.on('reactionActivity')` and
  `sync.on('pollActivity')` feed `NotificationService`; `sync.on('messageRemoved')`
  (deleted for everyone, expired) withdraws what quoted the message.
- `NotificationService` keeps what each notification announces and takes it
  down when that no longer applies: the read position passes its message, the
  unread activity for its target is cleared (read here or on the phone), a
  reaction is taken back or replaced, or the message is removed.

### Event order: two queues, and what runs outside them

An event passes two serial queues in series, and each guarantees something the
next layer relies on:

1. **The adapter's queue** (`SignalCliBackend.enqueue`) applies decoded stream
   events in arrival order and emits them. `caughtUp` is one of those events: it
   is emitted only after everything that arrived before it, so the sync engine
   never ends a catch-up while an earlier message is still on its way. The
   `checkpoint` for a stream position follows every event of that position.
2. **`SyncService`'s queue** applies what the adapter emitted, in order (parked
   in a backlog until the initial sync is done), and acknowledges a checkpoint
   only once everything before it is stored.

Outside both queues, on purpose:

- `catchingUp` (it has to run before the backlog it announces), `status`,
  `typing`, `phonePrivacyChanged`, `attachmentBackfill` and `contactUpdated`
  (ephemeral, or replaced by a later refresh).
- Anything that waits on the network. The contact listing (signal-cli refreshes
  profiles from the server, up to minutes) runs in the background and arrives as
  `contactUpdated` / `conversationUpdated`; read receipts and read syncs go out
  one at a time, in order, behind the queue, so a slow `sendReceipt` delays only
  later receipts (receipts held while the phone's settings were unknown are
  released together once they are known, ones that failed are kept per chat and
  sent again when the connection is back, and `stop()` waits briefly for the
  one in flight). The initial queries (self, contacts, conversations) wait for
  the contact listing at most a few seconds, and an unreadable history archive
  degrades to "no imported history" rather than failing the listing.
- What stays inside a queue does so because order is the point: a group update
  waits on a local `listGroups` so its diff and system line land between the
  messages around it.

### Ordering: `seq`, not timestamps

`(authorId, sentAt)` is a Signal message's **identity**
(`MessageId = "<authorId>:<sentAt>"`), but sender clocks can be wrong. Every
stored message therefore gets `seq`, a local, monotonically increasing arrival
sequence assigned by the repository:

- `upsert` gives a new message the next seq; merged duplicates keep theirs.
- Backfilled (older) history gets seqs _below_ everything stored
  (`upsertMany(…, { backfill: true })`).
- Optimistic sends reserve a seq with `allocateSeq()` so they keep their
  place when acknowledged.

The timeline, the repository index, read cursors, unread counts, the "new
messages" divider and conversation activity all use local arrival, so a sender
with a skewed clock can't bury a new message.

### Checkpoints and acknowledgements

Transports that can resume emit `checkpoint { cursor }` after each unit of
work (signal-cli: after the events produced by each SSE event). `SyncService` queues the
checkpoint like any other event, so it runs only after every preceding
repository write, and then calls `backend.acknowledge(cursor)`. Only then does
the signal-cli adapter persist the transport's cursor
(`snowdrop.signal-cli.cursor.<resumeScope>.<account>`; the SSE event id in a
browser, a desktop session cursor in the Tauri app — see "The transport layer
and `src/platform`" below). A crash or reload therefore
re-delivers rather than skips; re-delivery is deduplicated by the merge. Events
dropped by `stop()` are never acknowledged. `deferredBackend` buffers
acknowledgements made before the adapter has loaded.

The signal-cli adapter checkpoints after it has applied an event (`apply`), not
after it has succeeded, because an event that cannot be applied would otherwise
block every one behind it: a poison event (one that does not decode or
normalise) still checkpoints. The one exception to "apply, then move on" is a
failed **side fetch**: when applying an event needs a daemon call of its own
(a group update re-lists that group; a contacts or groups sync re-lists the
groups), a transient failure of that call is retried once at once. If the retry
fails too, the groups are marked stale (the next access lists them again, which
announces what changed) and the event is applied without the fetch (a group
update says "The group was updated."), then checkpointed as usual. One retry,
never a loop, so a permanent failure costs one extra call per event.

### Listings and local changes (signal-cli adapter)

`Directory` re-lists contacts and groups, and a listing can take minutes
(`listContacts` refreshes profiles from the server), so its reply may predate
what events changed meanwhile. Every request takes a number from one counter
when it starts, and every local change to one conversation (a disappearing
timer set by an envelope, a group set, left or given a photo, a single group
fetch) records a later one; a listing that comes back keeps the local state of
anything changed after it started, and announces nothing stale. A reply that
belongs to an earlier connection (the directory was reset meanwhile) is
dropped, including a single-group fetch.

`force` on a listing means "ignore the freshness window", not "newer than now":
a forced listing during one in flight queues exactly one follow-up, started when
the current one ends and shared by every forced caller, and the ten-minute
window counts from the start of the request that filled it. A contact refresh
asked for by the same reason (the same unknown author, the same unhandled sync
type) runs at most once per window.

Known and left alone: `SelfIdentity.learnPair` has no "number moved" rule (the
one `DirectPeers` has), because no real case where our number pairs with
another account's id has been seen; and the peers alias map grows with every
group member who speaks (bounded by the real contacts, saved as one blob).

### Outgoing: the send pipeline

`SendService.send(draft)` takes an `OutgoingDraft` (raw composer text with a
U+FFFC per mention, the mention ids, quote, attachments, optional `format`):

1. **Transforms.** `registries.transform(draft)` runs plugin send transforms
   in registration order. A transform that throws, or returns something that
   isn't a valid draft for the same conversation (`isValidDraft`), is skipped.
2. **Compose.** Markdown (per `format`, else the user's setting) becomes
   Signal body + style ranges (`parseMarkdownToRanges`), and mention ids are
   attached to the placeholders (`attachMentions`).
3. **Optimistic row.** The message appears immediately as
   `pending:<nonce>` with a reserved seq, and is staged in the repository with
   an outbox entry (`stageOutgoing`). A reload restores outbox entries as
   _failed_ (`restoreOutbox`), so typed text is never lost.
4. **Transport.** `backend.send()` resolves with a `SendResult` (`sentAt`,
   optional resolved attachments, per-recipient failures). On error the row
   becomes `failed` (Retry / Delete in the UI; `send.retry`, `send.discard`).
5. **Reconcile.** The row is committed under its real id `<self>:<sentAt>`
   (`commitOutgoing`, merged with any sync echo that landed first). The
   `nonce` is kept so render keys stay stable across the id swap.
6. **Receipts that beat the ack.** Receipts can arrive before `send()`
   resolves. They are held in the shared `ReceiptBuffer` (60 s) and applied at
   reconcile.
7. **Queued operations.** Editing, reacting to or deleting a still-pending
   message shows the effect at once and replays the backend call against the
   real id after acknowledgement. On a failed (never sent) message an edit
   rewrites the outgoing input and a delete discards it.

`edit`, `react`/`toggleReaction`, `deleteForEveryone`, `adminDelete` and `pin`
follow the same optimistic shape (apply to the store, call the backend,
persist or revert); `deleteForMe` is local only. `setTyping` is best-effort:
it is sent at most every 10 s (`TYPING_REFRESH_MS`) and only when the user's
"Send typing indicators" setting and every plugin typing guard
(`registries.allowsTyping`) allow it. `send.capabilities` reports
`pin`, `adminDelete`, `updateConversation` and `polls`.

### Reading: HistoryService and conversation windows

The repository is the source of truth; the messages store holds **windows**
onto it, one per conversation (`ConversationWindow`: `ids`, `byId`,
`hasMoreBefore`, `hasMoreAfter`, `anchoredToPresent`, `loading`, `loaded`),
capped at `WINDOW_CAP` (400) with eviction on the side far from the reader.

- `open(id)` snapshots the read cursor into `ui.unreadMarkers` (so the "new"
  divider doesn't move while auto-mark-read runs) and loads the newest page.
- `loadOlder` / `loadNewer` page from the repository; when local history runs
  out and the backend has the `history` feature, older pages
  are backfilled from it.
- `jumpTo(id)`, `jumpToFirstUnread`, `jumpToPresent` replace the window with
  one around the target; a window that isn't anchored to the present is
  _detached_ and live messages don't append to it (the UI jumps to present
  before sending).
- Paging coalesces with an in-flight page; a jump bumps a generation token
  that discards results of whatever was in flight. A load that ends anchored to
  the present catches up on messages stored meanwhile.
- In-place updates keep `ids` identity, so `createRenderItemsSelector`
  recomputes layout (`groupMessages`: day dividers, new divider, author groups)
  only when ids or the marker change; rows subscribe per message id.

**Read state.** A conversation is marked read only when its window is
anchored, its bottom is visible (`ui.scrolledUp[id]` is unset) and the window is
focused (`useReadTracking` in the list). `SyncService` applies the same rule
when deciding whether a new message is unread.

## Persistence

| What                                                                            | Where                                                                                       |
| ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| Settings (`snowdrop.settings`, v5)                                              | `localStorage` via `loadVersioned` / `bindPersistence`                                      |
| Spaces, folders, categories (`snowdrop.spaces`)                                 | same                                                                                        |
| Pin / mute / archive / drafts, contact notes, reaction usage (`snowdrop.local`) | same, debounced                                                                             |
| Messages, read cursors, outbox                                                  | `MessageRepository`: memory for the demo, IndexedDB `snowdrop-signal-cli` for signal-cli    |
| signal-cli resume position and DM peers                                         | `snowdrop.signal-cli.cursor.<resumeScope>.<account>`, `snowdrop.signal-cli.peers.<account>` |

Versioned data is stored as `{ v, data }`. Loading runs step-wise migrations,
then parses **field by field** against defaults, so one corrupt field falls back
alone; unusable data is copied to `<key>.backup` before defaults take over.
Protocol state (`Conversation`) and device-local state
(`LocalConversationState` in the `local` store) are separate, so a backend
update can never clobber a pin or mute; `ConversationView` combines them in
memoised selectors (`stores/views.ts`).

## How to add a backend adapter

A new transport (say, `matrix-bridge`) is a folder under `core/backend/` that
implements `ChatBackend`, plus **one registration**. Nothing above the
contract changes: settings parsing, `deferredBackend`, Settings → Connection
and plugins' `ctx.backend.kind` all read the registry.

1. **Create the folder** `src/core/backend/<kind>/` with an `index.ts` that
   exports the adapter class. Import only `@/core/domain`, `@/core/lib` and the
   contract types from `@/core/backend`. Its `kind` is your kind string
   (`/^[a-z][a-z0-9-]{0,31}$/`).
2. **Register it** in `BUILTIN_BACKENDS` (`src/app/backends.ts`):

   ```ts
   const matrixBackend: BackendRegistration = {
     kind: 'matrix-bridge',
     label: 'Matrix bridge',
     description: 'Signal rooms through a Matrix bridge.',
     load: () =>
       import('@/core/backend/matrix-bridge').then(
         ({ MatrixBackend }) =>
           (env) =>
             new MatrixBackend({
               clock: env.clock,
               scheduler: env.scheduler,
               storage: env.storage,
             }),
       ),
     features: new Set<Feature>(['history']), // the adapter's static FEATURES
     history: { kind: 'memory' }, // or { kind: 'indexeddb', name: 'snowdrop-matrix' } if the transport keeps none
   };
   ```

   `env` (`BackendEnvironment`) carries the clock, scheduler, key-value storage, persisted connection
   settings and `updateConnection`. Optional hooks: `onStarted` (after the first successful start) and
   `attach` (returns its cleanup).

3. **Keep it behind the boundary:** add the folder name to the `adapterZones`
   list in `eslint.config.js` (currently `['mock', 'signal-cli']`) so only
   `app/` may import it.
4. **Test it** headless with a fake transport (`core/backend/signal-cli/testing.ts` is a scriptable fake
   daemon) and boot it through `createSnowdrop` (`createSnowdrop.signalCli.test.ts`, `backends.test.ts`).

Settings → Connection lists the registered kinds. Connection fields specific
to one transport (signal-cli's daemon address and account) and the welcome
screen's two buttons are still written for the built-in transports; a new
adapter with its own options adds them there.

### Contract checklist

- [ ] **Identity.** `Message.id` is `messageId(authorId, sentAt)`; every alias of
      the local account (number, UUID) maps to one self id; `Contact.id` is
      stable across sessions.
- [ ] **`send()`** resolves with the timestamp the network assigned
      (`SendResult.sentAt`); throws when nobody received the message; reports
      partial group failures in `recipientFailures` instead of throwing.
- [ ] **Own messages from other devices** arrive as `message` events with
      `authorId` = self (status `sent`); incoming messages have status `read`.
- [ ] **Edits** emit `messageEdited` with the _original_ `targetSentAt`;
      **deletes** emit `messageDeleted` (`deletedBy` for admin deletes).
- [ ] **Receipts** are for messages _we_ sent; `authorId` is the recipient.
- [ ] **Read on another device** emits `readSync` with message refs only (the
      sync engine resolves conversations).
- [ ] **A new conversation** is announced with `conversationUpdated` before its
      first message (the sync engine also synthesises unknown DMs).
- [ ] **Status** goes `connecting` → `online`, `offline` on retries, `error`
      when the connection is refused for good.
- [ ] **Ordering.** Emit events in protocol order; if one input produces several
      events (e.g. a group update → system line + `conversationUpdated`), emit
      them through one internal queue.
- [ ] **Resumable transports** emit `checkpoint` after each unit of work and
      persist the position only in `acknowledge()`; re-delivery must be safe.
- [ ] **Attachments** either carry a renderable `url`, or the adapter implements
      `resolveAttachmentUrl` and returns `blob:` URLs typed with their real type
      only for allow-listed raster image/audio/video types (never SVG or HTML).
- [ ] **Features:** declare in `capabilities` exactly what works; everything else throws
      `UnsupportedError`.
- [ ] **Errors** carry a string `kind` (duck-typed into `session.errorKind`), so
      the UI can show onboarding states like signal-cli's `no-account`.
- [ ] **`on()`** returns an unsubscribe; listener errors never break the
      adapter (use `Emitter` from `core/lib`).
- [ ] **No raw protocol objects** leave the adapter; validate untrusted input at
      the boundary (`unknown` + narrowing, see `signal-cli/validate.ts`).

### Future: opaque message ids

Identity is Signal's `(authorId, sentAt)` throughout the contract. A transport with opaque ids would
need a `MessageRef { id, authorId?, sentAt? }` at the boundary. Not done: it touches the contract,
`SyncService`, `SendService`, `HistoryService`, `ReceiptBuffer`, `Quote`, every adapter and most of
their tests. Migrate by adding `id` beside the Signal fields, switching services to it, then making
`authorId` / `sentAt` optional.

## Keys and Vim mode

`useKeyboard` runs `KeyLayerStack` in a capture-phase listener before any widget; with no layer the
bubble-phase `KeybindDispatcher` is all that runs. `describeFocus` (`ui/hooks/textSurfaces.ts`) builds
the layer's context; an overlay counts only if it holds focus, is controlled by the focused field or is
modal. `TextSurface` is the DOM-free contract for an editable field; the message scroller is marked
`data-message-scroller`. Message actions reach rows through `MessageCommand`s
(`list/useListNavigation.ts`, `RowState.registerActions`).

Vim (`ui/plugins/vim/`, loaded on first start): the engine in `engine/` is pure,
`feed(state, token) → { state, effects }` over grapheme clusters. Insert-mode keys stay native (IME,
spellcheck, undo); the engine diffs on Esc for its own undo and `.`. Writes use `insertText` on the
smallest changed span. A composition starting outside Insert enters Insert first. The block cursor
(`vim/caret/`) is an overlay measured with a hidden copy of the textarea. Unmapped letters are swallowed
on the list so they do not type into the composer.

## The transport layer and `src/platform`

`core/backend/signal-cli` talks to signal-cli through a small seam,
`SignalCliTransport` (`core/backend/signal-cli/transport.ts`): `check`,
`request`, `subscribe`, an optional `acknowledge`, a `resumeScope` (scopes
persisted resume cursors, below) and a `description` for error messages.
`JsonRpcClient` (`rpc.ts`) runs over any transport and enforces its own
timeouts, so a transport that can't cancel still times out. Two
implementations exist:

- **`HttpTransport`** (`httpTransport.ts`) — the browser build. `POST
/api/v1/rpc` and `GET /api/v1/events` (Server-Sent Events, resumable with
  `Last-Event-ID`) through the dev/preview proxy.
- **`TauriTransport`** (`src/platform/tauri/TauriTransport.ts`) — the desktop
  build. Requests become Tauri command invocations; incoming events and
  stream state arrive as Tauri events. The Rust side owns the signal-cli
  process (or a proxied external daemon) and holds forwarded events until
  acknowledged, since neither a child process nor Signal's own delivery gives
  it a daemon-style event id to resume from. Full detail, including the
  cursor format, is in [DESKTOP.md](DESKTOP.md).

`src/platform/` is where anything Tauri-specific lives, kept out of `core/`
and `ui/`:

- `platform/detect.ts` exports `isTauri()` and imports nothing from Tauri, so
  it's safe to call from anywhere.
- `platform/tauri/` holds `ipc.ts` (the only `@tauri-apps/api` import),
  `TauriTransport.ts`, `notifications.ts` (native notifications via
  `tauri-plugin-notification`), `links.ts` (external links via the
  `open_external` command) and `desktop.ts` (the `DesktopAdmin` used by
  Settings → Connection and About).
- `app/backends.ts` picks `TauriTransport` over `HttpTransport` when
  `isTauri()` is true, through a dynamic `import('@/platform/tauri')`.
  `app/platform.ts` wires lazy native notifications, the desktop admin, and
  link handling into `AppServices.desktop`.

**Lint boundary.** `eslint.config.js`'s `platformZones` (checked by
`import-x/no-restricted-paths`, with cases in `verify-boundaries.mjs`)
enforce two more rules alongside the layer rules in "The rules" above:
`src/platform` may only be imported by `src/app`, and `src/platform` must not
import `ui/` or `app/`. A separate `no-restricted-imports` group pins
`@tauri-apps/*` to `src/platform/tauri` specifically, so the browser bundle
never pulls in Tauri's JS APIs.

## Testing

Tests are colocated (`*.test.ts(x)`) and run with Vitest in happy-dom. Time is
injected everywhere (`Clock`, `Scheduler`), so time-dependent code is tested
with `ManualScheduler` instead of real timers.

| Level             | What and how                                                                                                                                                                                      |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Domain            | Pure helpers: markdown → ranges, segments, grouping, fuzzy, message ops (`core/domain/*.test.ts`).                                                                                                |
| Stores            | Reducers, selectors, persistence parsing and migrations (`core/stores/*.test.ts`, `core/persistence/keyValue.test.ts`).                                                                           |
| Repository        | One suite runs against both repositories; IndexedDB through `fake-indexeddb` (`core/persistence/MessageRepository.test.ts`).                                                                      |
| Services          | Sync/send/history against the mock backend, including races and checkpoints (`core/services/*.test.ts`).                                                                                          |
| Adapters          | Mock world and events; signal-cli normaliser against hand-written envelope fixtures (`signal-cli/fixtures/envelopes.ts`), RPC/SSE/backend against the fake daemon (`testing.ts`).                 |
| Plugins           | Lifecycle, isolation, settings coercion, built-ins (`core/plugins/*.test.ts`, `ui/plugins/*.test.ts`, `ui/plugins/vim/**`).                                                                       |
| Composition       | `createSnowdrop` on both transports, `deferredBackend` capabilities (`src/app/*.test.ts`).                                                                                                        |
| UI                | Testing Library on a real demo instance (`src/test/renderWithSnowdrop.tsx`, `src/test/bootDemo.tsx`); an axe smoke test (`vitest-axe`) in `src/test/shell.test.tsx`.                              |
| Design invariants | Text contrast ≥ 4.5:1 on every surface of every built-in theme (`src/test/contrast.test.ts`); `tokens.css` ↔ `tokens.ts` in sync (`src/test/tokens-sync.test.ts`); licence list ↔ `package.json`. |

Running them:

```sh
npm test                                   # all suites once
npm run test:watch                         # watch mode
npx vitest run src/core/services           # one folder
npx vitest run -t "checkpoint"             # tests whose name matches
npm run typecheck && npm run lint && npm test && npm run build   # the full gate
```

Happy-dom has no layout, so scrolling, virtualisation jumps, focus after a
scroll and anything that depends on real key or pointer input are covered by
the journeys below instead.

### Journeys

`npm run journeys` runs scripted user journeys (`journeys/test_*.py`) in real WebKitGTK with real key,
pointer and scroll events and a frozen `Object.prototype`, for what jsdom cannot see: layout, scrolling,
focus, timing, real input and events arriving mid-action. Run the fast tier before every commit (about
four minutes). `--full` adds journeys marked `@journey(slow=True)`. Naming journeys runs just those.

- Four run at a time (`--jobs N` / `JOURNEY_JOBS`; more is slower and flakier), each on a fresh page load
  with empty storage, which is checked. `--shuffle [--seed N]` shows order independence.
- The page clock starts at 10 June 2026 15:00 so the demo world is the same every run.
- Reduce motion is on unless `@journey(motion=True)`.
- Wait with `quiet(page)` or a condition, not `settle(page, ms)`, except to show nothing happens.
- Use `page.type_fast` / `send` unless keys are the subject.

```sh
npm run journeys                        # build the journey bundle, serve it, run the fast tier
npm run journeys -- --full              # the fast and the slow tier (also: npm run journeys:full)
npm run journeys -- esc_from_the_composer send_a_message   # only these
npm run journeys -- --no-build          # reuse dist-journey/
npm run journeys -- --jobs 1            # one at a time
npm run journeys -- --area composer     # only one journey file's journeys (repeatable: --area list --area scrolling)
npm run journeys -- --changed           # only what the files changed since HEAD can affect (working tree and untracked)
npm run journeys -- --changed main      # the same, against another git ref
npm run journeys -- --changed --paths src/ui/features/chat/composer/Composer.tsx   # a made-up changed-file list
npm run journeys -- --timing            # also print where the time went (per phase, per worker, the slowest 30)
```

**Subsets.** An area is a journey file (`test_composer.py` is `composer`). `--changed [ref]` picks areas
from changed files using `journeys/areas.json`: ordered `{match, run, why}` rules, first match wins; an
unmatched or shared file runs the whole fast tier; docs, `src-tauri/`, `patches/` and unit tests run
nothing. Logic and checks: `scripts/lib/journeyAreas.mjs` and its test.

**Requirements.** System PyGObject with WebKit2 4.1 and Gtk 3, and an X display (XWayland is fine).
`scripts/journeys.mjs` builds `vite build --mode journey` into `dist-journey/`, serves it, runs
`journeys/run.py` and stops what it started. Failure screenshots land in `journeys/shots/`.

**The journey build** adds `window.__journey` (`src/app/journeyDriver.ts`): live arrivals, catch-up,
receipts, typing, raw backend events, slow loads and sends, disconnect and restore. `?journeyCatchUp=held`
acts like a patched signal-cli. A unit test keeps the driver out of other builds.

**Writing one.** A function in `journeys/test_*.py` registered with `@journey()`, driving a `Page`
(`journeys/harness.py`). A journey fails on any uncaught error or `console.error`. Select by
`data-snowdrop` hooks ([../THEMING.md](../THEMING.md)) and ARIA roles. For missing behaviour use
`@journey(known_bug=..., fails_at=...)`: it passes only while that exact expectation fails.
`@journey(settings=..., notifications=True, microphone='denied')` sets up the starting state.
`@journey(onscreen=True)` is for journeys that play video, which WebKit does not load in the usual offscreen window: a
normal window on a private Broadway display (`broadwayd`, part of GTK 3) that nobody sees.

| `Page` method                      | What it does                                                                                                                                                 |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `key(name, mods=[])`, `type(text)` | Real GDK key events; `key_down` / `key_up` hold a key across steps (Shift).                                                                                  |
| `type_fast(text)`                  | The text into the focused field in one step (WebKit's `InsertText`: one `beforeinput` and `input`, no key events). For journeys whose subject is not typing. |
| `click(sel)`, `hover(sel)`         | Real pointer motion and button events at the element's centre; held modifiers ride along.                                                                    |
| `scroll(sel, dy)`                  | Real wheel events until the element's `scrollTop` has moved by `dy` px.                                                                                      |
| `eval(js)`, `expect(js)`           | Run an expression (or a body starting with `return`/`const`/...) in the page.                                                                                |
| `wait_for(js, timeout)`            | Poll until truthy (a throwing expression is retried). Use it instead of sleeping.                                                                            |
| `expect_stays(js, duration)`       | The condition must hold on every poll (about 50 ms) for `duration`: "never changes". A throw fails, with its message.                                        |
| `shot(path)`                       | A screenshot (a failed journey saves one by itself).                                                                                                         |
| `pixel(x, y)`                      | The painted colour at a page position, from a real snapshot.                                                                                                 |
| `window_focus(focused)`            | The GTK focus change a real window gets when the user switches apps (`focus`/`blur`, `document.hasFocus()`).                                                 |
| `click_notification(i)`            | Runs the click handler of a shown notification (with `notifications=True`).                                                                                  |
