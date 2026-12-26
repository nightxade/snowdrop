# Desktop app

The desktop app is Snowdrop in a [Tauri](https://v2.tauri.app/) window that runs signal-cli for you.
There is no daemon to set up.

## Build and run

You need Node.js 20+, Rust, `cargo-about` (for licence notices), and the GTK 3, WebKitGTK 4.1 and
librsvg development packages.

```sh
npm ci
cargo install cargo-about --locked --features cli   # once
npm run tauri:dev      # development, hot reload
npm run tauri:build    # AppImage and .deb in src-tauri/target/release/bundle/
```

The AppImage includes GStreamer plugins so audio and video play. The `.deb` depends on your system's.

## signal-cli

Snowdrop does not include signal-cli. On first launch it offers to download the pinned release (about
123 MB) from [signal-cli's GitHub releases](https://github.com/AsamK/signal-cli/releases), checks its
checksum and installs it under the app's data folder. That request to github.com sends nothing else
about you.

It uses the first of these it finds:

1. The path set in Settings → Connection (the file must be named `signal-cli`).
2. A Snowdrop-patched build you installed yourself (see below).
3. The downloaded copy.
4. A bundled copy, in a bundled build.
5. `signal-cli` on your `PATH`.

Its data lives in `~/.local/share/local.snowdrop.desktop/`, separate from any signal-cli you run
yourself. Set `SNOWDROP_SIGNAL_CLI_DATA` to use another folder (**not encrypted**).

## Updating a local install

```sh
npm run desktop:update              # rebuild and install only what changed
npm run desktop:update -- --dry-run # show what it would do
```

Other flags: `--force`, `--skip-appimage`, `--skip-signal-cli`.

This also builds the [patched signal-cli](../patches/signal-cli/README.md), which adds phone history
transfer, custom emoji delivery and more. It needs a JDK 25; set it once:

```sh
echo 'SNOWDROP_JDK=/path/to/jdk-25' > .snowdrop.local.env
```

Close Snowdrop first: it will not install over a running app.

### Native build and the Java fallback

Optional, x86_64 Linux only. Add `SNOWDROP_GRAALVM=/path/to/graalvm-jdk-25` to
`.snowdrop.local.env` to also build a native signal-cli that starts much faster and uses less memory.
The build takes about 6 minutes and 5 GiB of RAM. It is experimental and can hang on some account
operations, so it only runs if you start Snowdrop with `SNOWDROP_SIGNAL_CLI_NATIVE=1`. If it fails to
start, Snowdrop uses the Java build.

## Other platforms

- **Linux x86_64** is the supported platform.
- **Linux ARM64** (build on an ARM64 machine):

  ```sh
  npm run tauri:build:arm64          # AppImage and .deb
  npm run tauri:build:arm64:rpm      # .rpm
  npm run tauri:build:arm64:binary   # executable only
  ```

  There is no signal-cli download for ARM64: install a Java-based one (Java 25 or newer) and set its
  path, or build the patched one.

- **macOS and Windows:** the built-in signal-cli does not work yet, because there is nowhere in memory
  to decrypt its files. Run your own daemon and connect to it
  ([SIGNAL_CLI.md](SIGNAL_CLI.md)).

## Tray, window and startup

- Closing the window keeps Snowdrop in the tray (Settings → Behaviour → Keep running in the tray).
  Quit from the tray menu. With no system tray, closing quits.
- The tray icon shows the unread count. On Linux, clicking the icon does nothing; use the menu.
- `--start-in-tray` starts hidden, for autostart. Launching again shows the window.
- `--safe` starts without imported themes, Custom CSS and plugins. Quit a running Snowdrop first.

## Settings files

`~/.config/snowdrop/` holds `config.json`, `themes/*.json` and `custom.css`. Edit them by hand or with
dotfile tools; changes apply at once, and a broken file keeps the last good values and shows a notice.
Symlinks are followed. These files are [not encrypted](ENCRYPTION.md#what-is-not-encrypted).

## Privacy

Apart from the one signal-cli download, the app talks only to Signal (through signal-cli) and, with
link previews on (the default), to the sites you link: writing a message with a link fetches that page
from your computer, showing the site your IP address. `HTTPS_PROXY` is honoured. Turn previews off in
Settings → Behaviour.

## When something goes wrong

- **Log:** About shows the path and can open the folder. Phone numbers, ids and keys are redacted and
  message text is not logged, but look through it before sharing. Set `SNOWDROP_LOG=debug` for more.
- A GraalVM "InterruptedException" dump in the log when signal-cli stops is harmless.
- **No sound recording:** check PipeWire or PulseAudio, and install `gst-plugins-good` (and
  `pipewire-gstreamer` on PipeWire-only systems).
- **Failed download:** try again; a partial download resumes.
- **A crash can lose a message:** one that arrives in the instant before Snowdrop saves it is not sent
  again by Signal. While the app window is reloading, more than 5,000 pending events drops the oldest.

## The bundled build and the GPL

`npm run tauri:build:bundled` (x86_64 Linux) puts signal-cli inside the package. signal-cli is GPL-3.0:
if you distribute that build, you must make its source available too. The build records the licence and
source links and shows them on the About page. The normal build distributes no signal-cli.

Working on the desktop code: [agents/DESKTOP.md](agents/DESKTOP.md).
