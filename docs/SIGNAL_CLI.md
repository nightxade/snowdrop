# Using your own signal-cli daemon

For **browser mode**, or the desktop app's external-daemon mode (Settings → Connection). The desktop
app's normal mode needs none of this: see [DESKTOP.md](DESKTOP.md).

> **The daemon has no password.** Anyone who can reach its port can read and send your messages. Keep it
> on `127.0.0.1`. Its data is not encrypted by Snowdrop.

## 1. Install signal-cli

Follow the [upstream guide](https://github.com/AsamK/signal-cli#installation). It needs Java 25 or
newer unless you use the native Linux build. Keep it up to date: releases more than a few months old
may stop working with Signal.

## 2. Start the daemon

```sh
signal-cli daemon --http 127.0.0.1:8080 --receive-mode on-connection
curl -i http://127.0.0.1:8080/api/v1/check        # expect 200 OK
```

- Start it **without** `-a` so Snowdrop can list accounts and link a new one. With `-a`, you must type
  the account's number in Snowdrop and link from a terminal.
- `--receive-mode on-connection` leaves messages on Signal's servers until Snowdrop connects. With the
  default, messages received before the first connection never reach Snowdrop.

## 3. Start Snowdrop

```sh
npm install
npm run dev
```

Choose **Connect to signal-cli** and keep the URL `/signal-cli`: the dev server forwards it to the
daemon. For a daemon elsewhere, set `SNOWDROP_SIGNAL_CLI_URL` (shell or `.env.local`).
`npm run preview` works the same way.

Do not expose the dev server (`--host`) or run it on a shared machine: it is as powerful as the daemon.

## 4. Link this device

With no account yet, Snowdrop shows a QR code. On your phone: **Signal → Settings → Linked devices → +**.

From a terminal instead (with the daemon stopped):

```sh
signal-cli link -n "Snowdrop"    # prints an sgnl:// URI; show it as a QR code, e.g. with qrencode
```

With several accounts, Snowdrop uses the one in its settings, else the first.

## What to expect

- **History starts when you connect.** signal-cli keeps no history. Snowdrop stores what it receives in
  the browser (not encrypted); clear it in Settings → Data & storage.
- The daemon buffers the last 1,000 events. If more arrive while Snowdrop is away, the oldest are lost.
- View-once media, payments and shared contacts appear as a short note. Calls and stories are ignored.
- Messages from someone whose safety number changed wait until you trust the new key. Compare and
  verify numbers from their profile.
- Files over 100 MB cannot be sent or opened.
- Chats from strangers are message requests: accept, delete or block them.
- Changing a one-to-one disappearing timer also un-hides a hidden contact.
- Polls work in groups only.
- Read receipts, typing indicators and link previews follow your phone's settings on a patched
  signal-cli; otherwise Snowdrop's own apply.
- Custom emoji reach other people only as `:name:` text, unless both sides use Snowdrop with a
  [patched signal-cli](../patches/signal-cli/README.md).
- Link previews are made by the desktop app only.
- In browser mode nothing stops the page asking the daemon to read local files (the desktop app blocks
  this). Do not run untrusted plugins or code against your daemon.
- The patched signal-cli can also transfer history from your phone when you link (experimental; the
  phone decides).

## Troubleshooting

| Symptom                              | Fix                                                                                     |
| ------------------------------------ | --------------------------------------------------------------------------------------- |
| "Cannot reach signal-cli"            | Check the daemon is running and the port; restart `npm run dev` after changing the URL. |
| "Daemon rejected the Host header"    | Use the default `/signal-cli` URL.                                                      |
| "no account yet"                     | Link a device (step 4).                                                                 |
| "serves a single account"            | Enter the number, or restart the daemon without `-a`.                                   |
| HTTP 403 from `/signal-cli`          | Open Snowdrop at `http://localhost:5173`, not a network address.                        |
| Error right after connecting         | The configured account is not on this daemon: fix it in Settings → Connection.          |
| Messages before opening are missing  | Use `--receive-mode on-connection`. Messages from before linking are never available.   |
| "untrusted identity"                 | A safety number changed. Review it in the dialog, then send anyway.                     |
| "rate limited"                       | Wait, or solve the captcha with signal-cli's `submitRateLimitChallenge`.                |
| Images never load                    | Do not start the daemon with `--ignore-attachments`.                                    |
| A burst of old messages on reconnect | Normal after a daemon restart; duplicates are merged.                                   |

How the adapter works: [agents/SIGNAL_CLI.md](agents/SIGNAL_CLI.md).
