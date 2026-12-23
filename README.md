# Snowdrop

Snowdrop is an unofficial, independent desktop chat client that works with the Signal network through
[signal-cli](https://github.com/AsamK/signal-cli). It lays conversations out like a community chat app (a
rail of spaces, a sidebar, the chat, a member list). Spaces, folders and categories exist only on your
computer, and it does not show things Signal cannot tell it, such as who is online.

![Snowdrop in the Dusk theme: a group conversation inside a space](docs/images/group-dusk.png)

## Highlights

- **Spaces, folders and categories** to organise chats, by drag and drop or keyboard.
- **Signal formatting** from Markdown, plus `@mentions`, `:emoji:` and `/commands`.
- **Keyboard first:** quick switcher (Ctrl/Cmd+K), rebindable shortcuts, optional
  [Vim mode](docs/KEYBOARD.md).
- **[Themes](docs/THEMING.md):** 23 built in, any accent colour, Custom CSS.
- **[Plugins](docs/PLUGINS.md)** you can switch on and off.

| Linen                                                 | Settings → Plugins                                                |
| ----------------------------------------------------- | ----------------------------------------------------------------- |
| ![The Linen light theme](docs/images/group-linen.png) | ![The plugins page in settings](docs/images/settings-plugins.png) |

The screenshots show the built-in demo world; all people and messages in it
are fictional.

## Quick start

**Desktop app (recommended).** Runs signal-cli for you, downloading it on first launch (Linux x86_64).
Build it, start it and link your Signal account: [docs/DESKTOP.md](docs/DESKTOP.md).

```sh
npm ci
npm run tauri:build
```

**Browser mode.** For trying the demo, developing, or using your own signal-cli daemon
([docs/SIGNAL_CLI.md](docs/SIGNAL_CLI.md)). Needs Node.js 20 or newer.

```sh
npm install
npm run dev
```

Open the address Vite prints and choose **Try the demo**: a made-up world, no account needed.

## Privacy

- No server of its own and no telemetry. It talks to Signal through signal-cli.
- The desktop app downloads signal-cli from GitHub once. With link previews on (the default), it also
  fetches the pages you link, which shows those sites your IP address.
- The desktop app encrypts your keys and messages on disk. This does not protect against malware
  running as you, and **without a recovery key, losing your keyring loses your history**:
  [docs/ENCRYPTION.md](docs/ENCRYPTION.md).
- Browser mode stores data in the browser, unencrypted.
- If a device or key is compromised, remove it on your phone (Signal → Settings → Linked devices).
  Signing out or erasing does not unlink it.

## Documentation

- [Desktop app](docs/DESKTOP.md): building, updating, troubleshooting
- [Encrypted storage](docs/ENCRYPTION.md): what is protected, recovery, erasing
- [Keyboard](docs/KEYBOARD.md): all shortcuts and Vim mode
- [Theming](docs/THEMING.md) and [writing plugins](docs/PLUGINS.md)
- [Your own signal-cli daemon](docs/SIGNAL_CLI.md)

Working on the code: [docs/agents/](docs/agents/README.md).

## Development

```sh
npm run typecheck && npm run lint && npm run format:check && npm test && npm run build
```

## Legal

Snowdrop is an independent project. It is not affiliated with, endorsed by,
or sponsored by Signal Messenger, LLC or Discord Inc. Signal is a trademark
of Signal Messenger, LLC; Discord is a trademark of Discord Inc. The
interface layout is inspired by community chat apps such as Discord; no
Discord code, assets or branding are used.

## Licence

[MIT](LICENSE) © 2026 nightxade. The desktop app downloads
[signal-cli](https://github.com/AsamK/signal-cli) (GPL-3.0) directly from its
own releases on first run and talks to it as a separate program; an optional
build (`npm run tauri:build:bundled`) bundles it instead, with the GPL
obligations that carries. See [docs/DESKTOP.md](docs/DESKTOP.md) and the About page.
