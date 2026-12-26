# Encrypted storage

The desktop app encrypts what it stores on this computer: Signal keys and sessions, contacts and
groups, message history, drafts and attachments. Unlocking is normally automatic, through your
keyring. The browser build encrypts nothing.

No independent security review of this is on record.

## What is protected

| Threat                                                             | Protected?                                                                                 |
| ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------ |
| Stolen laptop or copied disk/backup, keyring locked or machine off | **Yes.** Stored data is ciphertext (see "What is not encrypted").                          |
| Another user account on this computer                              | **Yes.** Encrypted, in folders only you can open.                                          |
| Malware running as you while you are logged in                     | **No.** It can ask the keyring for the secret or read memory. Signal Desktop is the same.  |
| Memory swapped to an unencrypted swap partition                    | **No.** Use encrypted swap or zram.                                                        |
| Memory saved to disk when the app crashes (a core dump)            | **Yes, on Linux.** Snowdrop turns these off for itself and signal-cli.                     |
| Code injected into the app window (a bug, a malicious plugin)      | **No** for your messages: it can read and send anything the app can, and erase local data. |

Injected code still cannot make signal-cli read arbitrary files from your disk, and can read the
clipboard only just after you paste.

If you think your keys were exposed, remove this computer on your phone (Signal → Settings →
Linked devices). That invalidates the stolen copy.

Someone who can write to your home folder could put back an older copy of the encrypted data. This is
not defended against.

## What is not encrypted

- **Settings files** in `~/.config/snowdrop/` (or `$XDG_CONFIG_HOME/snowdrop/`): appearance,
  notification and behaviour toggles, keybinds, which plugins are on, themes and Custom CSS. Nothing
  that names a person, chat or message goes there.
- **Message times** in the message cache. Content and who it was with are hidden.
- **The theme and layout choice**, so the unlock screen looks right.
- **An external signal-cli daemon's data**, or a folder set with `SNOWDROP_SIGNAL_CLI_DATA`. Snowdrop
  shows a notice that these are yours to protect.
- **Exports** you choose to save unencrypted (Settings → Data & storage).

## Unlocking

- **Keyring (default).** Any Secret Service keyring: KWallet, GNOME Keyring, KeePassXC and others.
- **Passphrase.** Optional, instead of a keyring; asked at every launch. At least 8 characters.
- **Recovery key.** Optional but recommended. It is shown once; you confirm by typing its last group,
  and only then is it saved. Create, replace or remove it in Settings → Privacy & security. Replacing
  it keeps the old one working until you confirm the new one.

If you switch or lose your keyring, enter the recovery key or passphrase and tick "Remember on this
device". Nothing is re-encrypted.

The built-in signal-cli needs Linux with `XDG_RUNTIME_DIR` on a RAM filesystem (normal with systemd
or elogind), because its files are only ever decrypted into memory. Elsewhere, Snowdrop says so and
does not fall back to disk.

## Losing data

**If you lose the keyring secret and have no recovery key or passphrase, nobody can decrypt the data.**
The only option is "Start fresh", which erases it, and you link again.

- Comes back: a new linked device, with contacts and groups synced from your phone.
- Gone for good: this computer's message history (Signal does not resend old messages), settings,
  theme, spaces and folders, drafts, keyword alerts, contact notes and pronouns.

After a crash, the next launch keeps what was in memory. After a power cut or reboot without a clean
exit, the last few seconds can be lost, and a few messages from then may fail to decrypt.

## Sign out, erase, delete

- **Sign out** (Settings → Connection, the user menu, or the command palette) removes Signal keys,
  contacts, message history and that account's notes, pins, mutes, drafts and message-request
  decisions. It keeps your settings, themes, spaces and unlock setup.
- **Erase all local data** (Settings → Privacy & security; type `ERASE`) removes all of the encrypted
  data, the recovery key, passphrase, keyring entry, app log, settings files and the downloaded
  signal-cli. A symlinked config folder is only unlinked.
- Neither one unlinks the device from your account. Do that on your phone.
- If something cannot be deleted, both name it before Snowdrop restarts.
- **Deleting an attachment** removes it here. Its encrypted copy goes shortly after, with the next
  changes Snowdrop saves; after a crash in those few seconds it can stay until you sign out or erase.
  Group avatars, sticker packs and view-once media that signal-cli holds are not removed.

## Encrypted export

Settings → Data & storage → Export history can write an encrypted file (passphrase of at least 8
characters) or a plain one. A plain export is readable by anyone who gets the file. Snowdrop cannot
import either: an export is a copy, not a backup you can restore. The file is saved like a download,
so check where it went and who can read it.

How it works inside: [agents/ENCRYPTION.md](agents/ENCRYPTION.md).
