# Open items

Product principles and conventions are in [ARCHITECTURE.md](ARCHITECTURE.md); behaviour rules in
[../DECISIONS.md](../DECISIONS.md). The old build plan and its history are in git. Delete an item when done.

- **Security review** of encrypted storage (crypto and vault; flows and UI): not recorded as done.
- **Native signal-cli** is opt-in because some account-bound paths still hang on it
  ([DESKTOP.md](DESKTOP.md)).
- **Tray in the AppImage:** the AppIndicator library is loaded at runtime and not bundled; not verified.
- **Vault:** an attachment already evicted from RAM keeps its encrypted blob after deletion; a vault call
  that forgets a media entry does not exist ([ENCRYPTION.md](ENCRYPTION.md), "Attachment budget").
- **Spawn mode:** a crash between forwarding an event and storing it loses it.
- **Other platforms:** no RAM-backed directory on macOS or Windows, so no built-in signal-cli there.
- **Tray menu** has no "Mark all as read" (no such command).
- **Opaque message ids** for non-Signal transports: designed only ([ARCHITECTURE.md](ARCHITECTURE.md)).
