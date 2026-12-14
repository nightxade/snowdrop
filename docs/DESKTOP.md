# Desktop app

Snowdrop's desktop app is the same React UI running inside a [Tauri
v2](https://v2.tauri.app/) shell (app identifier `local.snowdrop.desktop`,
window "Snowdrop", 1280×800, minimum 360×560). The Rust side owns the
signal-cli process. Snowdrop itself ships with **no signal-cli binary at
all** — the app stays around 10 MB, and nobody has to trust _us_ with a
redistributed copy of someone else's GPL program. Instead, the first time it
needs signal-cli and doesn't already have one, the app downloads the pinned
release straight from [AsamK/signal-cli's own GitHub
releases](https://github.com/AsamK/signal-cli/releases) over HTTPS,
checksum-verifies it, and installs it under its own `bin/` directory — kept
apart from signal-cli's own _data_ directory (see "Data directory" below),
so an installed binary can never be mistaken for signal-cli's plaintext
account data. Browser
mode (talking to a signal-cli daemon you run yourself — see
[SIGNAL_CLI.md](SIGNAL_CLI.md)) remains available and is what `npm run dev`
gives you.

A separate, **optional** build (`npm run tauri:build:bundled`) instead
bundles signal-cli inside the app package at build time, the old way — see
"The optional bundled build" below. It exists for anyone who'd rather ship a
single self-contained artefact and is willing to take on signal-cli's GPL-3.0
obligations (shipping its source) themselves; it is not what `tauri:build`
produces by default.

**Privacy note:** the first run that needs signal-cli contacts
`github.com` exactly once, to download it. Nothing else about your use of
Snowdrop is sent anywhere by this download (no telemetry, no analytics) —
it's the same HTTPS GET your browser would make visiting the release page
yourself. After that first download, the only network traffic is signal-cli
talking to Signal's servers, plus link previews: with them on (the default),
composing a message with a link fetches that page from this device, which
reveals your IP address to that site (or goes through `HTTPS_PROXY` if set).
Turn them off in Settings → Behaviour.

## Dev and build

```sh
npm run tauri:dev     # `tauri dev` (hot-reloads the UI at localhost:5173)
npm run tauri:build   # `tauri build` (produces an AppImage and a .deb; no bundled signal-cli)
```

Dev loads `http://localhost:5173` (`beforeDevCommand: npm run dev -- --port
5173 --strictPort`); a build runs `npm run build` into `dist/`
(`frontendDist`). Bundle targets are `appimage` and `deb`
(`src-tauri/tauri.conf.json`, `bundle.targets`). `tauri` itself (the Tauri
CLI, `@tauri-apps/cli`) is also exposed as `npm run tauri -- <args>` for
anything else (`tauri icon`, `tauri info`, …).

Neither command downloads signal-cli: that only happens inside the running
app (`signal_cli_install` below), on first launch or when Settings →
Connection asks it to. There's nothing a `cargo build` in `src-tauri/`
needs that isn't already in the repo.

Build cache locations can be customized with `CARGO_HOME`, `CARGO_TARGET_DIR`,
`XDG_CACHE_HOME`, and npm's cache setting. Plain `npm run tauri:dev` and
`npm run tauri:build` use the tools' default locations.

### Linux ARM64 (aarch64)

Build on an ARM64 Linux machine with Node.js 20+, Rust/Cargo, a C/C++ toolchain,
`pkg-config`, and the GTK 3, WebKitGTK 4.1, and librsvg development packages
installed. Packaging the AppImage also needs the GStreamer plugins described
below. The commands target `aarch64-unknown-linux-gnu` (64-bit ARM with glibc).
They do not configure cross-compilation from an x86_64 machine.

```sh
npm ci
cargo install cargo-about --locked --features cli  # once, for Rust licence notices

npm run tauri:build:arm64          # AppImage + .deb
npm run tauri:build:arm64:rpm      # .rpm, for RPM-based distributions
npm run tauri:build:arm64:binary   # executable only
```

If Rust is managed by rustup, install the target once with
`rustup target add aarch64-unknown-linux-gnu`. A native distribution-provided
ARM64 Rust toolchain already targets this architecture.

The executable is `src-tauri/target/aarch64-unknown-linux-gnu/release/snowdrop`;
packages are under that directory's `bundle/` subdirectories (`appimage`,
`deb`, or `rpm`). If `CARGO_TARGET_DIR` is set, replace `src-tauri/target` with
that directory. Additional Tauri options pass through, for example:

```sh
npm run tauri:build:arm64 -- --bundles deb
```

These commands use the normal build, including Rust notices and the AppImage
GL-library exclusions. ARM64 has no pinned signal-cli download in this repo:
configure a compatible Java-based signal-cli in Settings → Connection. The
[history-patched CLI](../patches/signal-cli/README.md) includes ARM64 JNI build
instructions and requires Java 25. The optional `tauri:build:bundled` command
currently supports only the pinned Linux x86_64 sidecar.

## Media playback (GStreamer)

The AppImage bundles its own copy of WebKitGTK, which can't see GStreamer
plugins installed on the host system — even when they're present (e.g.
`gst-plugins-base`/`good`/`libav`), the sandboxed WebKitGTK looks in its own
bundled plugin path first and doesn't find `appsink` and friends, so playing
an audio/video attachment logged `GStreamer element appsink not found` at
launch and attachments didn't play.

Fix: `bundle.linux.appimage.bundleMediaFramework: true`
(`src-tauri/tauri.conf.json`) tells `tauri build` to bundle GStreamer's own
base/good/bad/ugly plugins and libav _inside_ the AppImage, next to the
bundled WebKitGTK, so playback works regardless of what's on the host. This
is why the AppImage is noticeably bigger — about **100 MB without it, ~168
MB with it** (0.1.0, x86_64) — the GStreamer plugin set and its codec
libraries dominate the difference. `tauri.bundled.conf.json` (the
`tauri:build:bundled` overlay) doesn't touch `bundle.linux`, so it inherits
the same setting.

The `.deb` doesn't bundle anything (it links the _system_ WebKitGTK and
GStreamer), so it instead declares the plugin packages as dependencies —
`gstreamer1.0-plugins-base`, `gstreamer1.0-plugins-good`,
`gstreamer1.0-libav` — in `bundle.linux.deb.depends`, alongside the
WebKitGTK/GTK dependencies `cargo tauri build` already adds automatically.

Verified on 0.1.0: running the new AppImage for ~10 s (fresh
`XDG_DATA_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME`) produces no
`appsink`/`appimagesink` warning on stderr, where the pre-fix build logged
it at launch.

### Registry rescans and the first-media-touch stall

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

## Downloading signal-cli (the default)

`src-tauri/signal-cli.json` is the **one pinned source of truth**, read by
both the Rust downloader and (for the optional bundled build only)
`scripts/fetch-signal-cli.mjs`:

```json
{
  "version": "0.14.8",
  "repo": "https://github.com/AsamK/signal-cli",
  "assets": {
    "x86_64-unknown-linux-gnu": {
      "name": "signal-cli-0.14.8-Linux-native.tar.gz",
      "sha256": "36569af20c709e0c5e6e677b74f50f147b21f3740620b8a7affde70f6027f82a"
    }
  },
  "licenseSha256": "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903",
  "downloadSizeBytes": 114000000
}
```

**To bump the version:** update `version`, the asset `name` and its `sha256`
together (the GitHub release page gives you the asset's checksum), then
delete any previous install under `<app data dir>/bin/signal-cli/` and
relaunch (or, for the bundled build, run `node scripts/fetch-signal-cli.mjs
--force`). Both sides refuse to install anything whose hash doesn't match.

### How it works (`src-tauri/src/signal_cli_install.rs`)

Everything this module installs or stages lives under `<app_data_dir>/bin/`
— deliberately a sibling of, not inside, `<app_data_dir>/signal-cli/`, which
is reserved for signal-cli's own _data_ (see "Data directory" below and
docs/ENCRYPTION.md's "Migration"). Before this separation existed, an
installed binary and signal-cli's plaintext data dir shared one folder,
which made every install look exactly like a legacy plaintext data dir to
the encrypted-storage migration — and get synced into the vault, then
deleted, on every unlock.

1. The UI calls `signal_cli_install_status` to check whether the pinned
   version is already at `<app_data_dir>/bin/signal-cli/<version>/signal-cli`.
2. If not, onboarding's first-run screen
   (`ui/features/onboarding/DownloadSignalCli.tsx`) names the version, size
   (≈114 MB) and source, and a "Download and continue" button calls
   `signal_cli_install`.
3. The Rust side streams the asset over HTTPS with `reqwest` (`rustls-tls` —
   no OpenSSL anywhere in this app) into a `.part` file under
   `<app_data_dir>/bin/.install-tmp/`, emitting
   `signal-cli-install-progress` events (`{ received, total }`) as bytes
   arrive. A partial download can be resumed with an HTTP `Range` request on
   a later attempt, and `signal_cli_install_cancel` stops it mid-flight.
4. Once complete, its SHA-256 is checked against the pinned value — a
   mismatch deletes the file and fails the install; nothing unverified is
   ever extracted.
5. The verified `.tar.gz` is extracted with `flate2` + `tar`, rejecting any
   entry with an absolute path or a `..` component, and any entry that isn't
   a plain file or directory — symlinks, hard links, devices and FIFOs are
   all rejected too (path-traversal protection for a hostile or corrupted
   archive).
6. The `signal-cli` binary is marked executable and the whole result is
   built in a staged sibling directory, then **atomically** `rename`d into
   `<app_data_dir>/bin/signal-cli/<version>/` — that directory is either
   absent or complete, never half-written, even if Snowdrop crashes or is
   killed mid-install.

At startup, `lib.rs`'s `setup()` also calls `migrate_old_installs`: a
one-time, best-effort move of any install still sitting at the pre-fix
location (`<app_data_dir>/signal-cli/<version>/signal-cli`) into its new
home under `bin/`, so an existing download survives an upgrade past this
fix without being re-fetched.

A verified run installs:

- `<app_data_dir>/bin/signal-cli/<version>/signal-cli` — on Linux, under
  `~/.local/share/local.snowdrop.desktop/bin/signal-cli/0.14.8/signal-cli`
  (≈371 MB uncompressed; the download itself is ≈114 MB).

Only `linux`/`x64` has a pinned native (GraalVM, no JRE) asset today — see
"Other platforms".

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

The patched signal-cli also builds as one GraalVM native executable. Against
the Java build it answers its first JSON-RPC request in about 30 ms instead of
about 1.4 s, and idles in about 53 MiB instead of about 138 MiB (no account,
same machine). It is
optional, needs a GraalVM CE JDK 25 (with `native-image`), and is built and
installed beside the Java build, never instead of it:

```sh
echo 'SNOWDROP_GRAALVM=/path/to/graalvm-community-jdk-25' >> .snowdrop.local.env
npm run desktop:update               # builds and installs both; or
scripts/build-signal-cli.sh --native # builds both into patches/signal-cli/dist{,-native}
```

Plan for about 6 minutes and about 5 GiB of free RAM for the native compile
(the Java build comes first, then the compile reuses its classes). Without
`SNOWDROP_GRAALVM` (read like `SNOWDROP_JDK`: the environment, then
`.snowdrop.local.env`) both the script and `desktop:update` build and install
only the Java build and print a one-line hint. The install layout is
`<app data dir>/bin/signal-cli-history/` (Java, `bin/signal-cli`) and
`bin/signal-cli-history-native/` (`signal-cli` at its top level, with the
`libsignal_jni.so` and AWT libraries it needs beside it), each with a
`.previous` rollback copy. A Java build installed without a matching native
build retires the old native one, so the two can never be different patch
levels. It is Linux x86-64 only.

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

## Updating your local install

`scripts/desktop-update.mjs` (`npm run desktop:update`) is the one command
for bringing a local checkout's desktop install up to date, doing only the
work that's actually needed:

```sh
npm run desktop:update                 # rebuild/install only what changed
npm run desktop:update -- --dry-run    # report what it would do; changes nothing
npm run desktop:update -- --force      # rebuild signal-cli and the AppImage regardless
npm run desktop:update -- --skip-appimage
npm run desktop:update -- --skip-signal-cli
```

**Patched signal-cli.** It rebuilds (`scripts/build-signal-cli.sh`) only if
`patches/signal-cli/*.patch`, `patches/signal-service-java/*` (the patches and
its publish script), or the build script itself changed since the last build,
by comparing their current SHA-256s against the ones recorded in
`patches/signal-cli/dist/signal-cli/PROVENANCE.txt`. It then installs (`--install`) only if the installed
copy's `PROVENANCE.txt` (under `<app data dir>/bin/signal-cli-history/`)
differs from dist's — an exact text match means nothing changed since the
last install. With a GraalVM configured it does the same for the native build
(`dist-native/signal-cli/PROVENANCE.txt` and the installed
`signal-cli-history-native/PROVENANCE.txt`), which is rebuilt whenever the Java
build is. The Java build is built and installed first and on its own: if the
native build fails, `desktop:update` prints a warning and still installs the
Java build. If Snowdrop looks like it's running (an exact process-name
match, e.g. the `snowdrop` binary inside the AppImage — nothing is ever
killed), it refuses to install and tells you to close it first; rerunning
`npm run desktop:update` afterwards finishes the install.

**AppImage.** It rebuilds (`npm run tauri:build`) only if the app's own
sources changed since the last successful build. "Changed" is a stamp
(`.snowdrop-appimage-stamp.json`, gitignored, written next to the repo root)
covering a git tree hash of `src/`, `src-tauri/` (its gitignored `target/`
is naturally excluded), `index.html`, `package.json`, `package-lock.json`,
`vite.config.ts`, `public/`, `devserver/` (what `vite.config.ts` imports: the
production CSP, notices, emoji assets), `scripts/tauri-build.mjs`,
`scripts/gen-rust-notices.mjs`, the `tsconfig*.json` files and
`eslint.config.js`, plus a hash of whatever's uncommitted under
those paths — so local edits count even before a commit. A stamp file that
can't be read (empty, truncated) counts as no stamp, so the AppImage is rebuilt.

**JDK.** Same `SNOWDROP_JDK` requirement as `scripts/build-signal-cli.sh`
(a JDK 25 home), read from the `SNOWDROP_JDK` environment variable, else
from a gitignored `.snowdrop.local.env` file in the repo root:

```sh
echo 'SNOWDROP_JDK=/path/to/your/jdk-25' > .snowdrop.local.env
```

If neither is set, the command prints that one-time setup message instead
of guessing — it's never hard-coded into a tracked file. `SNOWDROP_GRAALVM`
is optional and read the same way ("Native build and the Java fallback").

It finishes with a short summary: whether signal-cli was built and/or
installed (with its version, e.g. `0.14.8-snowdrop-history.12`), whether the
AppImage was rebuilt (and its path), and anything you need to do next (close
Snowdrop, or relaunch it from a freshly built AppImage). It exits non-zero
with a clear message on failure (a build error, a missing `SNOWDROP_JDK`,
and so on).

## The optional bundled build

```sh
npm run tauri:build:bundled   # fetch the sidecar, then `tauri build` with it bundled in
```

This runs `scripts/fetch-signal-cli.mjs` (downloads and checksum-verifies the
same pinned release into `src-tauri/binaries/`), then `tauri build --config
tauri.bundled.conf.json --features bundled-sidecar`. The config overlay adds
`bundle.externalBin` (the sidecar) and `bundle.resources` (the licence files)
on top of the default `tauri.conf.json`; the Cargo feature compiles in
`config::bundled_sidecar()`'s real implementation (the default build's
version always returns `None`). `src-tauri/.gitignore` excludes
`binaries/` and `licenses/signal-cli/`; every bundled build re-fetches them.

**This build carries GPL-3.0 obligations Snowdrop itself doesn't otherwise
have**: because it redistributes signal-cli's binary inside the app package,
whoever ships it needs to make the corresponding source available alongside
it (see "GPL compliance" below) — `fetch-signal-cli.mjs` writes
`src-tauri/licenses/signal-cli/{COPYING,SOURCE.txt}` for exactly this reason,
and they're bundled as Tauri resources and listed on the About page only in
this build.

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
docs/ENCRYPTION.md's "Migration"). Override the data directory with the
`SNOWDROP_SIGNAL_CLI_DATA` environment variable (useful for tests or running
more than one profile).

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
  fresh subscription instead gets everything still held for that account.
- Held events are capped at 5000; past that the oldest are dropped.
- An app crash between forwarding an event and storing it loses that event —
  a known limit, not a bug to chase (there's no daemon-side buffer to fall
  back on in spawn mode).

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
- **Capabilities.** `src-tauri/capabilities/main.json` grants the main
  window exactly: `core:event:allow-listen`/`allow-unlisten`, three
  notification permissions, and the app's own 12 commands
  (`signal_cli_connect`, `signal_cli_request`, `signal_cli_subscribe`,
  `signal_cli_ack`, `signal_cli_probe`, `signal_cli_locate`,
  `signal_cli_pinned_release`, `signal_cli_install_status`,
  `signal_cli_install`, `signal_cli_install_cancel`, `desktop_info`,
  `open_external`). `build.rs` declares the app's command manifest, so no
  other command is callable at all, capability or not.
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
  [SIGNAL_CLI.md](SIGNAL_CLI.md#privacy).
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

## Config folder

Plain settings files live in `$XDG_CONFIG_HOME/snowdrop/` (falling back to `~/.config/snowdrop/`
when `XDG_CONFIG_HOME` is unset or not absolute): `config.json` (versioned; unknown keys are kept,
stale ones ignored), `themes/*.json` (the theme import format) and `custom.css`. Snowdrop writes
them atomically and watches them, so edits from your editor or dotfiles tools apply live. A file
that fails to parse keeps the last good values and shows a notice. If the folder or a file is a
symlink (dotfiles), writes go to the target and "Erase all local data" only removes the link. See
[ENCRYPTION.md](ENCRYPTION.md#two-tiers) for what is stored there and why.

## Logs and troubleshooting

- Everything Snowdrop logs — its own Rust code (`log::warn!`/`info!`/…),
  the frontend (`frontend_log`, target `ui:<scope>`) and signal-cli's
  stderr (target `signal-cli`) — goes through one app-wide logger
  (`src-tauri/src/applog.rs`) to a single file, `<app log dir>/snowdrop.log`
  (`src-tauri/src/logfile.rs`), capped at 1 MB with one rotation
  (`snowdrop.log.1`). The exact path is shown on the About page and from
  `desktop_info`, and a "Open log folder" action (`log_open_folder`) opens
  it directly.
  - **Redaction guarantee.** Every message is scrubbed
    (`src-tauri/src/redact.rs`) before it's written anywhere, stderr
    included: phone numbers, UUIDs/ACIs, `sgnl://` link URIs and long
    base64 runs (group ids, keys) are replaced with placeholders, control
    characters and embedded newlines are stripped, and each line is capped
    at 2000 characters. Message bodies, contact names and raw JSON-RPC
    payloads are never logged in the first place (lengths and types
    instead) — redaction is a second line of defence, not the only one.
  - **Level.** Default is Warn. `SNOWDROP_LOG=error|warn|info|debug|trace`
    overrides that at startup; a runtime "verbose logging" toggle
    (`log_set_verbose`) raises the floor to Debug without restarting
    (noisy dependencies — tao, wry, zbus, hyper, reqwest, … — stay at Warn
    either way). `log_recent` returns the tail of the current log (plus
    `.1` if needed) for in-app display, capped at 256 KiB.
- A harmless GraalVM "Fatal error: InterruptedException" dump (exit code 99)
  lands in that log whenever Snowdrop stops signal-cli (it closes stdin,
  waits 5 s, then kills) — see "Known issues" in the handoff notes; it does
  not indicate a real crash. A JVM native crash dump's register/stack-frame
  lines (`  |0x...`) are collapsed into one summary line rather than logged
  one by one.
- Settings → Connection can **locate** or **probe** a configuration
  (`signal_cli_locate` / `signal_cli_probe`) without connecting, to check
  which binary resolves, its version, and (if a matching child is already
  running) its account count. Its "Installed signal-cli" row
  (`DesktopConnectionRows.tsx`) shows the downloaded version and path, with
  a "Re-download" action (`signal_cli_install_status` / `signal_cli_install`).
- `SNOWDROP_SIGNAL_CLI_DATA` overrides signal-cli's own `--config` data
  directory (its linked account and keys), which is useful for isolating a
  test run. It does not move the download: that always lives under the real
  `<app_data_dir>/bin/signal-cli/<version>/`, which `SNOWDROP_SIGNAL_CLI_DATA`
  doesn't affect.
- A failed or cancelled download leaves no partial install directory (only,
  possibly, a resumable `.part` file under `bin/.install-tmp/` — safe to
  delete by hand if you want a completely fresh attempt).

## Other platforms

The pinned, self-contained (GraalVM, no JRE) signal-cli build only exists for
Linux x86_64. Both the Rust downloader and `fetch-signal-cli.mjs` refuse to
install anything on any other host (no pinned asset to fetch). A desktop
build for macOS, Windows, or other Linux architectures therefore has
**nothing to download**: install the regular Java-based signal-cli build
yourself (a JRE, 25 or newer for current releases — see
[SIGNAL_CLI.md](SIGNAL_CLI.md#1-install-signal-cli)) and either put it on
`PATH` or point Settings → Connection at its absolute path.
External-daemon mode (`signal-cli daemon --http ...`, loopback only) works
the same way on any platform.

## System tray and badges

`src-tauri/src/tray.rs` adds a system tray icon with an unread-count badge
(Tauri v2's built-in `tray-icon` feature): StatusNotifierItem/AppIndicator on
Linux, `Shell_NotifyIcon` on Windows, `NSStatusItem` on macOS.

- **Left click** shows + focuses the window, or hides it again if it's
  already the focused, visible window. **Linux never delivers this event at
  all** (Tauri's own doc on `TrayIconEvent`) — the menu's "Show Snowdrop" is
  the one affordance guaranteed on every host.
- **Menu**: "Show Snowdrop", a separator, "Quit Snowdrop" (always runs the
  real close handshake — `EVENT_FLUSH_BEFORE_CLOSE`/`CloseGate` in `lib.rs`
  — regardless of "Keep running in the tray", below). No "Mark all as read":
  there's no command for marking _every_ conversation read today, only
  per-space/per-folder and per-conversation ones, so nothing to wire up yet.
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
  function of `tray_available × closeToTray`); single-instance relaunch
  (`focus_main`) re-shows a hidden window the same as any other, and
  notifications and the tray badge keep updating while hidden. Rust mirrors
  the setting itself via the `app_set_close_to_tray` command (the frontend
  settings store is otherwise invisible to Rust) — see the debounced,
  change-only `app_set_unread` wiring in `src/app/unreadSync.ts`/
  `src/app/createSnowdrop.ts` for the matching unread-count path.
- **Start in the tray** (`--start-in-tray`, Signal Desktop's flag name): the
  main window is created hidden (`"visible": false` in `tauri.conf.json`)
  and `setup()` shows it unless the flag is present _and_ a tray exists
  (`tray::show_at_launch`); with no tray the flag is ignored, with a warning
  in the log. The app connects and keeps the badge and notifications going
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
  stays in `bundle.targets` for local testing, but isn't published — the
  AppIndicator library above is `dlopen`'d at runtime, not linked, so the
  AppImage bundler's usual automatic dependency scan (which only follows
  normal ELF `NEEDED` entries) won't pick it up, and this hasn't been
  verified end-to-end yet.

Unit tests (`cargo test tray::`) cover the badge label mapping, the pixel
painter (zero unread leaves the icon untouched; a nonzero one paints red),
the render cache (keyed by label, not raw count), and `close_decision`'s
four combinations. TS tests (`unreadSync.test.ts`, `settings.test.ts`)
cover the debounce/change-only subscriber and the `closeToTray` setting.

## GPL compliance

signal-cli is GPL-3.0, written by AsamK and contributors. In the **default**
build, Snowdrop never redistributes it at all: the app downloads it directly
from AsamK/signal-cli's own GitHub release, onto the user's own computer,
the same as if they'd done it themselves with a browser — so Snowdrop itself
takes on no GPL distribution obligations for it. It still runs unmodified as
a separate program Snowdrop starts and talks to over stdin/stdout, never
linked into Snowdrop, and the About page says so and links to its release
page.

The **optional bundled build** (`npm run tauri:build:bundled`) is different:
it _does_ redistribute signal-cli's binary, inside the app package, so
whoever ships that build takes on the obligation to make the corresponding
source available alongside it. `fetch-signal-cli.mjs` downloads and
checksum-verifies the exact tag's `LICENSE` file into
`src-tauri/licenses/signal-cli/COPYING`, and writes `SOURCE.txt` recording
the release tag, the exact source tree and archive URLs, and the installed
asset's checksum. Both files are declared as Tauri `resources` in
`tauri.bundled.conf.json` (so they ship inside that app package) and are:

- appended to `dist/THIRD_PARTY_NOTICES.txt` on a bundled build
  (`devserver/notices.ts`, `SNOWDROP_BUNDLED=1`), which refuses to build
  without them;
- shown on the About page, along with the GPL text and the exact-source
  link, instead of the default build's release-page link
  (`ui/features/settings/about/AboutPage.tsx`).

signal-cli's data/log paths are shown on the About page in both builds.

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

## Future: a native backend

The backend registry (`app/backends.ts`, see
[ARCHITECTURE.md](ARCHITECTURE.md#how-to-add-a-backend-adapter)) could in
principle host a native Rust backend built on
[`presage`](https://github.com/whisperfish/presage) instead of spawning
signal-cli, removing the sidecar and its GPL process boundary entirely.
`presage` is **AGPL-3.0**, though: compiling it into Snowdrop's desktop
binary would place that binary's own source under AGPL-3.0 obligations,
unlike the current arm's-length signal-cli subprocess. That's a licensing
decision for whoever picks this up, not just an engineering one, and nothing
here should be read as having made it.

### Conversation notification replacement (Linux)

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

### Native clipboard paste (Linux)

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

### Voice notes and the microphone (Linux)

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
