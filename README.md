# Snowdrop

An unofficial desktop app for Signal, laid out like a community chat app: spaces, a sidebar, the chat and a member
list. It connects through [signal-cli](https://github.com/AsamK/signal-cli).

![Snowdrop in the Dusk theme: a group conversation inside a space](docs/images/group-dusk.png)

- **Spaces, folders and categories** to organise chats. They exist only on your computer.
- **Keyboard first:** quick switcher, rebindable shortcuts, optional Vim mode.
- **Themes and plugins:** 23 themes built in, your own CSS, or colours that
  [follow your wallpaper](docs/THEMING.md#match-your-wallpaper).
- **Private:** no telemetry and no server of its own. The desktop app encrypts your data on disk.

## Install

Linux x86_64. Build the app, then link it to your Signal account ([guide](docs/DESKTOP.md)):

```sh
npm ci
npm run tauri:build
```

Set up a recovery key: without one (or a passphrase), losing your system keyring loses your history ([details](docs/ENCRYPTION.md)).

To try the demo in a browser, with no account, run `npm ci && npm run dev` and choose **Try the demo**. Browser mode
does not encrypt what it stores.

## Documentation

[Desktop app](docs/DESKTOP.md) · [Encryption](docs/ENCRYPTION.md) · [Keyboard](docs/KEYBOARD.md) ·
[Themes](docs/THEMING.md) · [Plugins](docs/PLUGINS.md) · [Your own signal-cli](docs/SIGNAL_CLI.md) ·
[Working on the code](docs/agents/README.md)

## Licence

[MIT](LICENSE), except the changes to signal-cli and its library in [patches/](patches/), which are GPL-3.0 and
AGPL-3.0 ([details](patches/signal-cli/README.md)). signal-cli itself is GPL-3.0 and runs as a separate program.

Not affiliated with or endorsed by Signal Messenger, LLC or Discord Inc. Their names are their trademarks.
