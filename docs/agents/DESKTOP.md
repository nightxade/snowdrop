# Desktop shell: internals

User and build instructions are in [../DESKTOP.md](../DESKTOP.md).

Tauri v2, identifier `local.snowdrop.desktop`, window 1280×800 (minimum 360×560). The Rust side owns the
signal-cli process.

## GStreamer in the AppImage

`bundle.linux.appimage.bundleMediaFramework` bundles the plugins, since the bundled WebKitGTK cannot see
the host's (about 100 MB without, 168 MB with). `.deb` declares them as dependencies instead.

The AppImage mounts at a fresh random path (`$APPDIR`) on every launch, so
the first `gst_init()` of the session — made by WebKit's web process, on
its main thread, the first time a page touches media (e.g. opening
Settings) — has to rescan every bundled plugin from scratch, stalling the
UI for several seconds. The AppImage's own GStreamer hook
(`apprun-hooks/linuxdeploy-plugin-gstreamer.sh`) also points the registry
at the host's shared `~/.cache/gstreamer-1.0/registry.*.bin`, clobbering it
for the user's other GStreamer apps too. `src-tauri/src/appimage.rs` fixes
both, running before the webview (and any other threads) exist:

- `fix_gstreamer_scanner` points `GST_PLUGIN_SCANNER_1_0` at the scanner
  the bundler actually ships (the hook's own Debian-style path isn't
  populated, so every scan otherwise falls back to scanning in-process).
- `fix_gstreamer_registry` points `GST_REGISTRY_1_0`/`GST_REGISTRY` at a
  Snowdrop-owned file instead,
  `${XDG_CACHE_HOME:-$HOME/.cache}/local.snowdrop.desktop/gstreamer-1.0/registry.<arch>.bin`,
  unless the user has already set `GST_REGISTRY_1_0` themselves.
- `warm_registry_in_background` spawns a low-priority child copy of
  Snowdrop itself (a private `--snowdrop-warm-gstreamer` flag, handled at
  the very top of `main()` before Tauri starts) that `dlopen`s
  `$APPDIR/usr/lib/libgstreamer-1.0.so.0` and calls `gst_init(NULL, NULL)`
  — the same scan WebKit would otherwise do synchronously — so the
  registry is already warm by the time the UI needs it. Any failure here
  is logged (one `log::info!` line with the duration and exit status) and
  otherwise ignored; it can never stop or delay the app starting.

## Downloading signal-cli

`src-tauri/signal-cli.json` is the one pinned source (version, asset name, SHA-256), read by the Rust
downloader (`signal_cli_install.rs`) and by `scripts/fetch-signal-cli.mjs` (bundled build). To bump, change
version, asset name and hash together.

Everything installs under `<app data>/bin/`, never under `<app data>/signal-cli/`, which is signal-cli's
data ([ENCRYPTION.md](ENCRYPTION.md), "Migration"). The download is HTTPS over rustls, resumable and
cancellable; the hash is checked before extraction; absolute paths, `..`, links, devices and FIFOs are
rejected; the result is renamed into place atomically. `migrate_old_installs` moves installs from the old
location.

### Resolution order

At connect time (`src-tauri/src/config.rs`, `resolve_binary`), signal-cli is
located in this order:

1. **Configured** — an absolute path from Settings → Connection
   (`DesktopConnection.binaryPath`). It must point to a file literally named
   `signal-cli` (or `.exe`/`.bat`), including through a symlink, and be
   executable; anything else is rejected before it's ever spawned.
2. **Patched, native** — the history-enabled build compiled with GraalVM, at
   `<app_data_dir>/bin/signal-cli-history-native/signal-cli`
   (`native_build::native_binary`), if it was installed (see "Native build"
   below). It is preferred over the Java build; if it can't run here, the app
   uses the Java build by itself.
3. **Patched, Java** — the history-enabled build at `<app_data_dir>/bin/signal-cli-
history/bin/signal-cli` (`config::patched_binary`), if an operator has run
   `npm run signal-cli:install` (see `patches/signal-cli/README.md`). Nothing
   puts a binary there automatically — this step only ever matches after that
   explicit, manual install. The binary there is a small shell launcher
   around a jlinked JVM, not an ELF executable, which resolves fine: Rust's
   `is_executable` only checks the file's permission bits, and spawning it
   execs the launcher through its `#!` shebang like any other script.
4. **Downloaded** — the pinned version Snowdrop downloaded into
   `<app_data_dir>/bin/signal-cli/<version>/` (above), if present.
5. **Bundled** — a sidecar Tauri installed next to the app's own executable,
   only in a build made with `npm run tauri:build:bundled` (the
   `bundled-sidecar` Cargo feature; see below). The default build has no
   such sidecar at all — this step never matches.
6. **PATH** — the first `signal-cli`/`signal-cli.exe`/`signal-cli.bat` found
   on `PATH`.

`bin/signal-cli-history/` and `bin/signal-cli-history-native/` are siblings of
`bin/signal-cli/<version>/` and `bin/.install-tmp/`: `signal_cli_install.rs`'s `migrate_old_installs` only
ever lists the pre-fix `<app_data_dir>/signal-cli/` location (not `bin/`
itself), so it can't see, move, or delete it, and nothing else in that
module scans `bin/` generically either.

If none resolve, the UI shows a screen in onboarding: the first-run download
screen (`DownloadSignalCli.tsx`) when nothing is configured and nothing was
found at all, or `MissingSignalCli.tsx` (asks for a path) when a _configured_
path turned out bad. Settings → Connection can also just **locate** a binary
(`signal_cli_locate` → `ResolvedBinary { path, source }`) without connecting,
to show which one would be used (`patchedNative` reads "the history-enabled
native build", `patched` "the history-enabled Java build"), and has its own "Installed signal-cli" row
with a "Re-download" action.

### Native build and the Java fallback

Installed beside the Java build (`bin/signal-cli-history/` and `bin/signal-cli-history-native/`, each with
a `.previous` rollback). A Java install without a matching native one retires the old native one.

Snowdrop runs the Java build by default. The native one is opt-in for now,
because some account-bound paths still hang on it: start Snowdrop with
`SNOWDROP_SIGNAL_CLI_NATIVE=1` (anything but empty or `0`) to run it. When
asked for and installed, it **falls back to the Java build on its own** if
the native one fails in a way that points at the build and not the data:

- it can't be started, or exits before its first reply (a missing
  `libsignal_jni.so`, an older glibc);
- it doesn't answer its first request within the usual start-up timeout;
- it dies after printing a native-image runtime error (an unregistered
  reflection, JNI or resource access, a library that can't load, a runtime
  abort).

The switch is immediate and needs no action; the connection resumes on the
Java build. Once the Java build has answered, the failure is remembered for
that exact native build (`<app data dir>/bin/signal-cli-history-native.failed`,
keyed on the hash of its `PROVENANCE.txt`), so later launches go straight to
the Java build; installing a new native build tries native again. A native
process that had been answering and then restarts (after a wake, a lost
connection) is an ordinary restart and never counts. It is logged at WARN by
reason category only ("exited before its first reply", "didn't answer",
"couldn't start", "native-image runtime error"), never any content. The
`history.N` capability in the version string is the same from both builds, so
nothing in the UI depends on which one runs; Settings → Connection says which
one it will use.

A Custom signal-cli path still wins over both, as always.

## `desktop:update`

`scripts/desktop-update.mjs` rebuilds the patched signal-cli when the hashes of the patches or
`build-signal-cli.sh` differ from `PROVENANCE.txt`, and installs when the installed `PROVENANCE.txt`
differs. The AppImage is rebuilt when the stamp (`.snowdrop-appimage-stamp.json`: git tree hash of the
app's sources plus uncommitted changes) differs. `SNOWDROP_JDK` and `SNOWDROP_GRAALVM` come from the
environment or `.snowdrop.local.env`. It refuses to install while Snowdrop runs and never kills anything.

### Fixed arguments

Snowdrop decides every argument; nothing from the UI reaches the command line
except an account that already passed validation (`config::spawn_args`):

```
--config <data-dir> [-a <account>] jsonRpc --receive-mode=manual --ignore-stories
```

`-a <account>` is added only for an explicit desktop account setting
(`connection.desktop.account`, E.164 phone number or ACI) — separate from
`connection.account`, which belongs to browser mode and is auto-remembered.
Leaving it unset runs signal-cli in multi-account mode.
`--receive-mode=manual` means signal-cli won't pull anything from Signal's
servers until the UI's first `subscribeReceive`, so nothing arrives before
anyone is listening. `--ignore-stories` (an upstream option) tells the server
not to deliver story messages: Snowdrop shows none, and signal-cli would
otherwise download their attachments and keep them with nothing to delete them.

### Environment

The spawned child otherwise inherits our environment as-is; the one addition
is `MALLOC_ARENA_MAX=2` (`config::spawn_env`), Linux only, and only when the
user doesn't already have that variable set. glibc gives each thread its own
malloc arena (up to 8x the core count) to cut lock contention, and each one
reserves address space up front whether or not it's ever filled — libsignal's
JNI bridge and the rest of the JVM's native (non-heap) allocations go through
glibc malloc, so this is separate from, and not fixed by, any `-Xmx`/G1 tuning
(see patches/signal-cli/README.md's "0015"). Capped at 2 rather than 1 (which
would serialize every malloc onto a single arena) to avoid trading memory for
contention under concurrent native calls.

### Data directory

Signal-cli's `--config` directory defaults to
`<Tauri app_data_dir>/signal-cli` (on Linux, under
`~/.local/share/local.snowdrop.desktop/`), kept apart from any signal-cli you
run yourself from a terminal — and, just as deliberately, apart from
`<app_data_dir>/bin/`, where a _downloaded_ signal-cli binary lives (above).
The two used to share one folder, which is exactly what let an installed
binary be mistaken for signal-cli's own plaintext data (see
ENCRYPTION.md's "Migration"). Override the data directory with the
`SNOWDROP_SIGNAL_CLI_DATA` environment variable (useful for tests or running
more than one profile).

## snowdrop-daemon (off by default)

snowdrop-daemon (its own repository) can run in signal-cli's place on the same vault. No setting and no UI; a person puts the binary at `<app data>/bin/snowdrop-daemon/snowdrop-daemon` and starts Snowdrop once with `--switch-to-daemon`.

- **Which runs** (`daemon_switch::backend`): the daemon exactly when `data/daemon/accounts.json` in the signal-cli directory has an account whose import finished. Then signal-cli is never started; a missing daemon binary is an error. Same arguments for both. `binaryPath` is ignored.
- **`--switch-to-daemon`**: after unlocking and before anything starts, `snowdrop-daemon import`, then an all-or-nothing vault sync, then the daemon. On any failure (including the daemon not starting) the import is undone and signal-cli starts as before; a notification says why.
- **`--switch-back`**: `import --undo`. The daemon refuses once it has connected as the account, which is as soon as the UI subscribes while online.
- Quit Snowdrop first: a second launch with either option only says so.
- **Acknowledgement**: the shell subscribes with `acknowledge`, and passes each `acknowledgeId` back (`acknowledgeReceive`) once the UI has acknowledged the event. A message not acknowledged is told again, so applying an event twice must change nothing (`redelivery.test.ts`).
- Tests: `src-tauri/tests/daemon_switch.rs` (fakes), `src-tauri/examples/shell_driver.rs` (driven by the daemon repository's gated tests).

## Linking again

When the phone removes this computer, the banner offers "Link again" (`src-tauri/src/relink.rs`; only for the signal-cli or daemon Snowdrop runs itself, never an external one).

- **Refused** is only ever said on evidence: signal-cli wrote `registered: false` in the account's file, or the daemon answers "User … is not registered.". A network failure or an account that has not loaded is not a refusal. Checked at a failed connect and every 30 s while connected.
- signal-cli links in `<config>/relink`, which the vault never saves. Only if the new link is the same account (by ACI) does its `data/` take the old one's place, in one rename exchange followed by an all-or-nothing vault sync. Another account's files are deleted.
- **signal-cli account**: linked over a copy of `data/`, so contacts and verification marks stay.
- **Daemon account**: signal-cli runs it from then on. It links into an empty directory, so verification marks are gone; the old folders are kept in `data/before-relink/<time>/` until sign-out.
- Chats and contacts are also saved in the app's encrypted storage (`accountSnapshot.ts`), because a start with a refused account can list nothing.
- History from the time in between is placed among the stored messages by send time (`placeBackfill.ts`), read or unread as the phone says.
- Tests: `src-tauri/tests/relink.rs`, `journeys/test_relink.py`, and end to end in the daemon repository's gated tests (`snowdrop_switch.rs`).

## Transport layer

`core/backend/signal-cli/transport.ts` defines `SignalCliTransport` — the
seam between the signal-cli JSON-RPC client/normaliser (transport-agnostic)
and however bytes actually move:

- **Browser:** `httpTransport.ts`'s `HttpTransport` — `POST /api/v1/rpc` and
  `GET /api/v1/events` (Server-Sent Events, resumable with `Last-Event-ID`)
  through the dev/preview proxy.
- **Desktop:** `src/platform/tauri/TauriTransport.ts`'s `TauriTransport` —
  requests become Tauri command invocations (`signal_cli_connect`,
  `signal_cli_request`, `signal_cli_cancel`, `signal_cli_subscribe`,
  `signal_cli_unsubscribe`, `signal_cli_ack`); a request
  carries a short `cancelId`, and aborting it calls `signal_cli_cancel` so the
  Rust side stops waiting too (signal-cli itself isn't touched); incoming
  messages and stream state arrive as the Tauri events `signal-cli://event`
  and `signal-cli://state`, emitted by `src-tauri/src/lib.rs`.

`app/backends.ts` picks `TauriTransport` when `platform/detect.ts`'s
`isTauri()` is true, loaded through a dynamic `import('@/platform/tauri')` —
`core/` stays Tauri-free and the browser bundle never pulls in
`@tauri-apps/*`. That boundary is enforced by lint, not just convention: see
[ARCHITECTURE.md](ARCHITECTURE.md#the-transport-layer-and-srcplatform).

## Cursor / held-event semantics

An HTTP daemon numbers its SSE events and can replay by id; a `jsonRpc` child
on stdin/stdout has nothing like that, and signal-cli acknowledges a message
to Signal's own servers the moment it receives it — not when Snowdrop has
stored it. So in spawn mode the Rust side (`src-tauri/src/events.rs`,
`EventLog`) holds every event it forwards, numbered `"<run>:<seq>"` per
process run, until the UI acknowledges it:

- Acknowledging a cursor releases only the events of the account that cursor's
  event belongs to, up to it. Stopping a subscription (`signal_cli_unsubscribe`)
  ends it in signal-cli, so nothing more is received for a listener that is
  gone. What is held stays for a later subscribe, and so does a message already
  in flight when it was stopped (signal-cli has acknowledged it to the server).
  `signal_cli_subscribe` returns a token that the stop passes back; a stop for
  an older subscription than the account's current one is ignored.
- `SyncService` acknowledges a cursor only after the event's repository write
  completes (`signal_cli_ack`, the same checkpoint → acknowledge pattern the
  HTTP transport uses) — see ["Checkpoints and
  acknowledgements"](ARCHITECTURE.md#checkpoints-and-acknowledgements).
- A webview reload resubscribes with its last-acknowledged cursor; events
  held after it are replayed, so nothing is lost.
- A cursor from a previous app run matches nothing and is ignored — the
  fresh subscription instead gets everything still held for that account,
  including what earlier runs left (next point).
- Held events are capped at 5000; past that the oldest are dropped.
- What is held also lies in a file, `data/.snowdrop-unstored` in signal-cli's
  folder (`event_journal.rs`), so a crash of the app or a quit in the middle of
  a backlog loses nothing: the next run takes it over. The folder is in RAM and
  sealed into the vault, so nothing readable reaches a disk; with
  `SNOWDROP_SIGNAL_CLI_DATA` the folder is on a disk, so there is no file. Only
  `receive` and `attachmentBackfill` events are kept, and none of
  snowdrop-daemon's, which tells them again itself.
- Still lost: a message signal-cli had received and Snowdrop had not yet read
  from it when the app died, and after a power cut or reboot whatever came
  after the vault's last sync.

The persisted resume key is `snowdrop.signal-cli.cursor.<resumeScope>.<self>`
— `desktop` for a spawned signal-cli, `desktop-external` for an external
daemon reached from the desktop app, versus the browser transport's own
scope. Cursors from one scope are meaningless to another and are treated as
unknown (replay everything currently held/available).

## Security model

- **Encrypted local storage.** [ENCRYPTION.md](ENCRYPTION.md) covers the full
  model: the key hierarchy (OS keyring, recovery key, passphrase), the
  signal-cli vault, web cache encryption, and Settings → Privacy & security
  (create/replace/remove a recovery key, add/change/remove a passphrase,
  re-enrol a keyring, erase all local data). `app_restart` (`AppHandle::request_restart`)
  is the one command there beyond the `storage_*` ones: erasing needs a fresh
  process, since the vault bridge and `snowdrop.lock` are one-shot per
  process.
- **Capabilities.** `src-tauri/capabilities/main.json` lists exactly what the window may do: event
  listen and unlisten, notifications and the app's own commands. No shell or filesystem APIs.
  `build.rs` declares the command manifest, so nothing else is callable.
- **CSP.** `tauri.conf.json`'s `app.security.csp` is Snowdrop's normal
  production policy (`default-src 'self'`, no remote fetches, WebAssembly
  allowed for the voice-note encoder) plus Tauri's own IPC origins (`connect-src ... ipc: http://ipc.localhost`); `devCsp` is
  `null` and `freezePrototype` is on. `devserver/csp.ts` exports the same
  policy as `TAURI_CSP` and a test keeps the two in sync, but a Tauri build
  injects no `<meta>` CSP tag — Tauri applies the one from `tauri.conf.json`
  itself.
- **Path validation.** A configured signal-cli path must be absolute, named
  `signal-cli` (or `.exe`/`.bat`) — including whatever a symlink resolves
  to — and executable (`config::validate_binary_path`). Accounts must be
  E.164 or a UUID-shaped ACI (`validate_account`). Nothing else from the UI
  reaches a command line.
- **Download integrity.** The signal-cli download is HTTPS over `rustls`
  (no OpenSSL anywhere in this app), checked against a pinned SHA-256 before
  extraction, and the `.tar.gz` extractor rejects any entry with an absolute
  path or a `..` component, as well as symlink, hard-link, device and FIFO
  entries (`signal_cli_install::extract_tar_gz`) — a corrupted or tampered
  archive can't write outside the install directory.
- **External daemon, loopback only.** `validate_daemon_url` accepts only
  `http://` (no TLS, matching signal-cli's own daemon) on `localhost`,
  `127.0.0.1`, `::1`, or another loopback address, with no embedded
  credentials — the same restriction browser mode documents in
  [SIGNAL_CLI.md](../SIGNAL_CLI.md).
- **No shell/opener exposed to JS.** External links go through the
  `open_external` command, which only accepts `http://`, `https://` and
  `mailto:` (`commands::is_external_url`); the `@tauri-apps/plugin-opener`
  _npm_ package isn't a dependency at all (only the Rust crate, called from
  this one command), so the webview has no generic "open anything" API.
- **Devtools off in release.** `src-tauri/Cargo.toml` depends on
  `tauri = { version = "2", features = [] }` — the `devtools` feature isn't
  enabled, so devtools are compiled out of release builds.
- **One instance.** `tauri-plugin-single-instance` focuses the existing
  window instead of starting a second signal-cli process. Window size comes
  from `tauri.conf.json`'s default; Snowdrop deliberately carries no
  window-position/state plugin at all — `tauri-plugin-window-state` was
  removed because on tiling compositors it restored a "maximized" flag the
  compositor itself had set for tiling purposes, which made the window come
  back maximized and cover other tiles. `lib.rs`'s `setup()` also
  best-effort deletes any `.window-state.json` left in the app config dir
  by a previous build that still had the plugin.

## Logs

One logger (`applog.rs`) for Rust, frontend (`ui:<scope>`) and signal-cli stderr, to
`<app log dir>/snowdrop.log`, 1 MB with one rotation. `redact.rs` scrubs numbers, ids, link URIs and long
base64 before writing; never log message bodies, names or raw JSON-RPC. Default level Warn
(`SNOWDROP_LOG`, or the verbose toggle). `log_recent` returns up to 256 KiB.

## System tray and badges

`src-tauri/src/tray.rs` adds a system tray icon with an unread-count badge
(Tauri v2's built-in `tray-icon` feature): StatusNotifierItem/AppIndicator on
Linux, `Shell_NotifyIcon` on Windows, `NSStatusItem` on macOS.

- **Left click** shows + focuses the window, or hides it again if it's
  already the focused, visible window. **Linux never delivers this event at
  all** (Tauri's own doc on `TrayIconEvent`) — the menu's "Show Snowdrop" is
  the one affordance guaranteed on every host.
- **Menu**: "Show Snowdrop", "Mark all as read", a separator, "Quit Snowdrop" (always runs the
  real close handshake — `EVENT_FLUSH_BEFORE_CLOSE`/`CloseGate` in `lib.rs`
  — regardless of "Keep running in the tray", below). "Mark all as read" emits
  `snowdrop://mark-all-read`; `src/app/markAllRead.ts` reads every chat with something
  unread, muted and archived ones too, as a space's own item does. While the storage is
  locked nothing listens, so it does nothing.
- **Badge**: the tray icon is re-rendered (and cached per label) with a red
  circle and a white digit, or "9+" for ten or more — capped at one glyph
  rather than two exact digits, since a single big glyph stays legible where
  two small ones would just blur at the ~22–24px most tray hosts actually
  show it at. The count is `totalUnread(...).count` from
  `src/core/stores/views.ts`, the same the TUI shell's own status line uses
  (muted chats excluded). Zero unread is the plain icon. The tooltip/title
  reads "Snowdrop" or "Snowdrop — 3 unread".
- **Taskbar/dock badge and window title** (best effort): the real, uncapped
  count via `WebviewWindow::set_badge_count` (Unity LauncherEntry over
  D-Bus on Linux — which KDE's task manager and GNOME docks both honour —
  and the dock badge on macOS) or `set_overlay_icon` on Windows (where
  `set_badge_count` is unsupported), plus a "Snowdrop (3)" window-title
  fallback many window managers show regardless.
- **Linux without an AppIndicator-capable library, or no tray host at all**
  (plain GNOME without the extension, a minimal WM, most containers): the
  app runs with no tray rather than crashing. `tray-icon`'s default Linux
  backend (`libappindicator`) `dlopen`s `libayatana-appindicator3.so.1` or
  `libappindicator3.so.1` the first time a tray icon is built, and
  **panics** if neither exists — with this binary's release profile at
  `panic = "abort"` (`Cargo.toml`), nothing downstream, not even
  `catch_unwind`, could rescue that. `appindicator_available` probes for the
  same two library names first, with a bare, non-panicking
  `dlopen`/`dlclose` (`libc`, already a dependency), and the tray is simply
  never built when neither loads. `desktop_info` reports this to the
  frontend as `trayAvailable`, which Settings → Behaviour uses to hide "Keep
  running in the tray" (`behaviour.closeToTray`) when there's nothing to
  close to.
- **Close to tray** (`behaviour.closeToTray`, default on): when a tray
  exists and the setting is on, the main window's `CloseRequested` hides it
  instead of running the quit handshake (`tray::close_decision`, a pure
  function of the two). On Linux the desktop is asked at that moment whether
  a tray is running (`tray::is_shown`: `IsStatusNotifierHostRegistered` on
  the session bus); without one the app quits instead of hiding behind an
  icon nobody sees. On X11 without an answer a tray of the older kind is
  assumed, since those can't be asked. A single-instance relaunch
  (`focus_main`) re-shows a hidden window the same as any other, and
  notifications and the tray badge keep updating while hidden. Rust mirrors
  the setting itself via the `app_set_close_to_tray` command (the frontend
  settings store is otherwise invisible to Rust) — see the debounced,
  change-only `app_set_unread` wiring in `src/app/unreadSync.ts`/
  `src/app/createSnowdrop.ts` for the matching unread-count path.
- **Start in the tray** (`--start-in-tray`, Signal Desktop's flag name): the
  main window is created hidden (`"visible": false` in `tauri.conf.json`)
  and `setup()` shows it unless the flag is present. With the flag it waits up
  to 5 s for a tray (`tray::appears`: at login the bar can start after us); if
  none comes the window is shown, with a warning in the log. The app connects and keeps the badge and notifications going
  while hidden. A relaunch without the flag shows the window
  (single-instance → `focus_main`); a relaunch _with_ it does nothing, so an
  autostart entry firing while Snowdrop already runs doesn't pop it up.
- **Rendering**: the badge is drawn at runtime onto the bundle's own
  128×128 icon (`icons/128x128.png`, supersampled relative to the actual
  tray size so the host's own downscale stays crisp on HiDPI), decoded with the `png` crate (already a transitive dependency
  at this version via `tauri-codegen`/`muda`, so this adds no new crate —
  `Cargo.toml` has the full reasoning) rather than `tauri`'s own
  `image-png` feature, which would pull in the much larger `image` crate
  for a single decode. The digits themselves are a tiny embedded 3×5 pixel
  font, not a real font library.
- **Linux packaging**: the deb's `depends` includes
  `libayatana-appindicator3-1` (`tauri.conf.json`). The AppImage target
  stays in `bundle.targets` for local testing, but isn't published. Tauri's
  bundler copies `libayatana-appindicator3.so.1` into it, and the binary's
  run path (`$ORIGIN/../lib`) finds it there. Checked on 2026-12-26 by running
  the bundled binary (not its `AppRun`) in a sandbox: with the system's
  libraries hidden the tray and its menu appear; with the bundled one hidden
  too, the app runs without a tray.

Unit tests (`cargo test tray::`) cover the badge label mapping, the pixel
painter (zero unread leaves the icon untouched; a nonzero one paints red),
the render cache (keyed by label, not raw count), and `close_decision`'s
four combinations. TS tests (`unreadSync.test.ts`, `settings.test.ts`)
cover the debounce/change-only subscriber and the `closeToTray` setting.

## GPL compliance

`fetch-signal-cli.mjs` writes `src-tauri/licenses/signal-cli/{COPYING,SOURCE.txt}`, shipped as resources
of the bundled build, added to its notices (`devserver/notices.ts`, `SNOWDROP_BUNDLED=1`) and shown on
About.

## Rust crate notices

`src-tauri/THIRD_PARTY_NOTICES-rust.txt` is the attribution file for every
Rust crate actually compiled into the desktop binary (`src-tauri/Cargo.lock`
minus build- and dev-only dependencies) — licence texts, deduplicated by
exact text, each followed by the crate(s) that use it. It's generated with
[`cargo-about`](https://github.com/EmbarkStudios/cargo-about), not checked
in, and regenerated with:

```sh
cargo install cargo-about --locked --features cli   # once
npm run notices:rust                                 # scripts/gen-rust-notices.mjs
```

`src-tauri/about.toml` is the config: the accepted licence list, which
build/dev dependencies to ignore, and a `[ring]` clarification. ring ships
three separate licence files (`LICENSE`, `LICENSE-BoringSSL`,
`LICENSE-other-bits` — its own `LICENSE` explains why), which cargo-about's
default file-system scan would otherwise either miss or, worse, match
against fragments of unrelated vendored source files; the clarification
pins the three real files by checksum instead. `src-tauri/about.hbs` is the
output template.

At build time, `devserver/notices.ts`'s `rustCrateNotices()` Vite plugin
copies the generated file into `dist/THIRD_PARTY_NOTICES-rust.txt`, next to
the web notices (`dist/THIRD_PARTY_NOTICES.txt`) — same mechanism, so both
are just static files the webview (or a browser) can fetch. A build without
having run `npm run notices:rust` first still succeeds, with a Vite warning;
the About page's link to it only renders for the desktop build (checked for
in CI before a release, not enforced by the web build).

## Native backend

A Rust replacement for signal-cli would register in `app/backends.ts`. Linking an AGPL library (such as
`presage`) would put the desktop binary under AGPL: a licensing decision first.

## Conversation notification replacement (Linux)

`notifications.rs` uses `org.freedesktop.Notifications` through the existing
zbus dependency, over one connection that is opened on first use and again
after a failure. It retains the returned notification id per conversation tag
and supplies that id as `replaces_id` on the next message; `notification_close`
by tag closes it, which the frontend does when what it announced no longer
applies (the chat was read here or on the phone, the message was deleted, a
reaction was taken back). A listener thread forgets the id of a notification
the user dismissed, so the next show is a new one and a later close is a
no-op. The frontend queues show/close calls and ignores obsolete handles, so
bursts and slow IPC cannot withdraw a newer notification. The service's
capabilities are read once and bodies are escaped only when it renders markup
(`body-markup`; assumed when it won't say). Other operating systems retain the
Tauri notification plugin fallback, which cannot close a notification.

The id bookkeeping has plain unit tests. The bridge test uses a fake
notification service on a private bus:

```sh
cd src-tauri
dbus-run-session -- cargo test notification_service -- --ignored
```

The test verifies replacement ids, separate conversations, withdrawal, the
single connection and capability query, a dismissal by the user, and
plain-text handling with and without markup. Do not run this ignored test
against a real desktop bus. Notification clicks remain unsupported by this
adapter.

## Native clipboard paste (Linux)

The composer first uses files exposed by the browser's paste event. When the
webview omits native image or copied-file formats, it calls `clipboard_read_files`.
The GTK bridge reads image data, local `text/uri-list` selections, and GNOME's
`x-special/gnome-copied-files` format, then stages them
in the attachment tray, and leaves sending to the user. Ordinary text does not
invoke the bridge. Pasted file batches are limited to 16 files and 32 MiB; copied
folders and remote file URLs are rejected. No clipboard polling runs in the
background. GTK is already part of Tauri's Linux runtime.
GNOME copy and cut selections both attach a copy; the source files stay in place.

`clipboard::tests::native_clipboard_roundtrip` is ignored by default because it
sets the clipboard. Run it only on an isolated display, for example a private
Broadway server with `GDK_BACKEND=broadway` and a separate `BROADWAY_DISPLAY`.
It checks native image retrieval, file URIs (including escaped spaces), and
ordinary text. The non-display tests cover file bytes, directories and size
limits.

## Voice notes and the microphone (Linux)

Recording a voice message needs the webview's `getUserMedia`. Two things make
it work on WebKitGTK:

- `webview_privacy.rs` turns on the engine's `enable-media-stream` setting
  (off by default; wry doesn't set it).
- WebKitGTK raises a permission request for the microphone that nothing
  answers unless the app does. `lib.rs` registers Tauri's
  `on_permission_request` handler, and `mic_gate.rs` decides: the microphone is
  allowed **once**, only within five seconds of a native click or key press on
  the webview (GTK events, which page script can't forge), and every other
  permission (camera, screen capture, location, …) is always refused. A page
  that was merely loaded can't open the microphone on its own.

The recorder (`src/ui/features/chat/voice/`) turns the microphone off the
moment recording stops, is cancelled, fails or the conversation changes. The
MP3 encoder is LAME compiled to WebAssembly (`wasm-media-encoders`, bundled);
compiling it needs `'wasm-unsafe-eval'` in the CSP, which is the only addition
(`script-src 'self' 'wasm-unsafe-eval'`).

If recording is refused on your system, check that PipeWire or PulseAudio is
running and that WebKitGTK's GStreamer has a source for it
(`gst-plugins-good`, and `pipewire-gstreamer` on PipeWire-only systems).
