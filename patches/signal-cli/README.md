# signal-cli patches

Base: upstream tag `v0.14.11`, commit `b948ee6656eeaffc2227e0d1c8a21a71d9e58e61`. The patched program is
a separate GPL-3.0-or-later process, not compiled into Snowdrop's frontend or shell.

## Licences

New Java files are GPL-3.0-or-later (SPDX headers). 0002 includes Signal's AGPL-3.0-only backup schema
and synthetic test fixture, with upstream attribution, pinned source commits and licence text.
Some patches need `patches/signal-service-java` (see its README).

## Build, install, verify

```sh
npm run signal-cli:build              # patches/signal-cli/dist/signal-cli/{bin,lib,runtime}
npm run signal-cli:build -- --test    # same, running the whole Java test suites first
npm run signal-cli:install            # build (unless dist/ is current) and install
npm run signal-cli:build -- --native  # also the GraalVM build (see "The native build")
```

`npm run desktop:update` ([docs/DESKTOP.md](../../docs/DESKTOP.md)) rebuilds and installs only when
needed; prefer it unless you are debugging the build.

- Needs JDK 25: set `SNOWDROP_JDK` to its home. `SIGNAL_CLI_SRC` overrides the clone source.
- `scripts/build-signal-cli.sh` clones, patches, runs `installDist` and jlinks a minimal Java runtime
  (fixed module list: `jdeps` cannot resolve this jar set), so the output needs no system Java.
  `bin/signal-cli` is a launcher for `bin/signal-cli.gradle` with that runtime.
- Manual equivalent: `git apply patches/signal-cli/*.patch && ./gradlew installDist` on a clean checkout
  of the base commit (signal-service-java must be published first).
- `--test` runs signal-service-java's tests, then `./gradlew :libsignal-cli:test :test`, unfiltered.
  A new build is smoke-tested before it replaces `dist/`.
- Install is atomic, into `<app data>/bin/signal-cli-history/` (Linux:
  `${XDG_DATA_HOME:-~/.local/share}/local.snowdrop.desktop/...`), keeping `signal-cli-history.previous/`.
  `SNOWDROP_APP_DATA` installs into a scratch directory. The app prefers this copy
  ([resolution order](../../docs/agents/DESKTOP.md#resolution-order)).
- `dist/signal-cli/PROVENANCE.txt` records the upstream commit, version, every patch's and script's
  SHA-256, JDK and date; `--install` reuses `dist/` only if all still match.
- Upstream bundles only a Linux x86-64 libsignal JNI library. For ARM64, build `libsignal-jni` from the
  matching libsignal tag (**v0.108.8**) with `cargo build --release --locked -p libsignal-jni` (needs
  `protoc` and its includes), then pass `-Djava.library.path=.../target/release` in `JAVA_OPTS` or add it
  to `libsignal-client-0.108.8.jar` as `libsignal_jni_aarch64.so`. Never mix JNI and Java versions.

## Version and feature gates

The build version is `0.14.11-snowdrop-history.N` (now `.32`), set by one `build.gradle.kts` hunk and
recorded in PROVENANCE. Raise `N` whenever installs must pick up a change. Snowdrop gates features on it
(`src/core/backend/signal-cli/capabilities.ts`):

| N   | Feature                                          | Patch |
| --- | ------------------------------------------------ | ----- |
| 11  | custom emoji delivery                            | 0011  |
| 14  | attachment backfill                              | 0014  |
| 15  | history sticker packs (`.16` re-reads)           | 0016  |
| 17  | install a known sticker pack                     | 0017  |
| 18  | phone privacy settings                           | 0018  |
| 19  | sync-only read receipts                          | 0019  |
| 21  | catching-up signal                               | 0020  |
| 23  | ordered catching-up signal                       | 0020  |
| 27  | delete for me, synced                            | 0027  |
| 28  | `deleteAttachments`                              | 0028  |
| 30  | requests over 14,000,000 bytes (`largeRequests`) | 0030  |

No patch bumps `AccountDatabase.DATABASE_VERSION` (it would break rollback to upstream and collide with
upstream's next schema); new tables are `CREATE TABLE IF NOT EXISTS` on first use.

Upstream 0.14.11 itself moves the account database from version 31 (0.14.8) to 33 on first start. That is one-way: an
older signal-cli, `signal-cli-history.previous/` included, then refuses the database. snowdrop-daemon's importer reads
both.

## History (0001 to 0009)

Phone history transfer at link time: 0001 reads the archive, 0002 decodes the protobufs (keeping
expiration fields and exact 64-bit ids), 0003 stores it and adds `getHistory`, 0004 advertises transfer
support, honours the phone's choice and imports the download (temporary archives and keys cleared).
Accounts linked earlier gain no older history; retrying needs a fresh link.

The archive is framed as 16-byte IV, AES-256-CBC of padded gzip, then HMAC-SHA256 over both, validated
before decoding; keys come from libsignal's `MessageBackupKey` with the provisioning key and ACI. Imports
are transactional. References: [link-and-sync](https://signal.org/blog/a-synchronized-start-for-linked-devices/),
[Desktop importer](https://github.com/signalapp/Signal-Desktop/blob/main/ts/services/backups/index.preload.ts),
[backup schema](https://github.com/signalapp/Signal-Desktop/blob/main/protos/Backups.proto).

- `finishLink` gains `historyTransfer`: `IMPORTED`, `DECLINED`, `UNAVAILABLE` or `FAILED`. A failed
  import leaves the account linked.
- `getHistory {archiveId, after, limit}` returns `{archiveId, entries: [{cursor, frame}], nextCursor,
hasMore}` (protobuf JSON names; uint64 and cursors as decimal strings; recipients before chats, chats
  before messages; no account settings or keys). A new import replaces the snapshot atomically; if the
  archive id changes, restart paging. Expired messages are skipped and purged. The tables live in the
  account database, so the vault covers them.
- 0005: `getHistoryDirectory` (recipient and chat frames; group recipients gain `signalGroupId`, and an
  invalid group key fails it) and `getHistoryChat {archiveId, chatId, before, limit}` (newest page in
  archive order; `nextCursor` is the oldest entry). Cursors are the phone's order, not times.
- 0006, 0009: `getAttachment` accepts `history:<archiveId>:<cursor>:attachment|sticker|longText:<i>`.
  Keys are never accepted from the caller. Deleted, view-once, revision, expired and replaced-snapshot
  items are rejected (re-checked after download); hashes and digests are verified; 100 MiB limit.
- 0007: `readHistory {archiveId, cursors}` (1 to 500) marks archive messages read and starts their
  timers, returning `{cursor, expiresAt, unavailable}`; no network receipts. Call only when the user reads
  a message, never on import or prefetch. 0008: `getHistoryReadState` returns the same without starting
  anything, for recovering a timer committed just before the app exited.

Limits: conversion covers standard messages, stickers, contacts, polls, story replies, payments and known
updates (phone-only actions are labelled, unknown ones skipped). Older-history paging does not fill gaps
inside an existing local cache. A real phone transfer is **not verified** (see "Phone verification").

## 0010, 0020: catching up

JSON-RPC notifications `receiveCatchingUp` and `receiveCaughtUp` (`{"account": ...}`, wrapped with
`subscription`/`result` on explicit `subscribeReceive`; one listener per account per subscription). For
each connection `receiveCatchingUp` is sent once, on the receive thread, strictly before its first
envelope and before its `receiveCaughtUp`. It is detected around `readMessageBatch` by connection name,
not from the websocket state stream, which is republished through two schedulers and arrives late. A
listener's exception cannot disturb the receive loop.

## Custom emoji

0011 (with signal-service-java 0001). Official clients and unpatched signal-cli ignore it and show
`:name:`. Works in direct chats, groups and edits; a sent-sync echo is not covered.

- **Wire**: unknown field 9000 on `DataMessage`, `SnowdropExtension { repeated { string name = 1;
bytes attachment = 2 /* serialized AttachmentPointer */ } emoji = 1 }`, hand-coded in
  `SnowdropCustomEmojiCodec`.
- **Send**: `send` takes `customEmoji: [{name, attachment}]` (path or data URI); the caller picks the
  emoji used in the text. At most 50 entries, 256 KiB each, else the send fails.
- **Receive**: `customEmoji` on the data, edit and sync message JSON, attachments in the usual shape,
  downloaded on receipt under the usual ignore-attachments rule. Entries over 256 KiB or without a size,
  and past 4 MiB per message, are not downloaded. Malformed data is dropped without failing the message.
- Not verified between two real accounts.

## 0012: recoverable attachments

Each attachment pointer is persisted (`snowdrop_attachment_pointer`) before its download, so
`getAttachment` re-downloads a missing file, verifying digest and size. CDN 404/410 is a
`UserErrorException` ("no longer available"), other failures `IOErrorException`. A failed download deletes
the partial file. Stickers are unaffected (fetched by pack key).

## 0013: linked-device account record

A linked device never writes `username`/`usernameLink` when building the account record it uploads (it
never learns them locally, and overwrote the real ones with blanks: the phone reported a username
problem). Also no spurious empty `payments` upload.

## 0014: attachment backfill

`requestAttachmentBackfill {recipient | groupId, targetAuthor, targetTimestamp, attachmentIds}` asks our
primary device to re-upload a message's attachments. Pending requests
(`snowdrop_attachment_backfill`) are claimed atomically, coalesced, dropped if the send fails, and
abandoned after 3 minutes (longer than the UI's 2). Only a response from the primary device is accepted,
matched to ids by position; pointers are stored under the original ids (history ids fall back to them).
Notification: `attachmentBackfill {targetAuthor, targetTimestamp, status: pending|ready|failed,
attachmentIds}`. Keys, digests and content are never logged. Not verified against a phone.

## 0015: JVM options

`--sun-misc-unsafe-memory-access=allow` (silences a JDK 25 warning), `-XX:MaxRAMPercentage=50` (a fixed
`-Xmx1024m` ran out of memory on 150 MB attachments), `-XX:+UseCompactObjectHeaders`,
`-XX:G1PeriodicGCInterval=120000`, `-XX:MinHeapFreeRatio=10`, `-XX:MaxHeapFreeRatio=30` (return idle
heap). Measured and rejected: SerialGC (more memory), `TieredStopAtLevel=1` (crypto 9x slower), an AOT
cache (about 11% faster start for 32 MB).

## 0016, 0017: sticker packs

- `registerHistoryStickerPack {id: "history:...:sticker:0"}` registers the pack key from the archive as
  known but not installed, so nothing syncs to the phone. The key never crosses RPC. `getSticker` also
  re-reads after downloading a known pack (upstream threw `FileNotFoundException` the first time).
- `installKnownStickerPack {packId}` installs a pack signal-cli already knows, by id only, and **does**
  sync to the phone. Snowdrop calls it only on an explicit click. No uninstall.

## 0018: privacy settings

`getConfiguration` returns `{readReceipts, typingIndicators, linkPreviews,
unidentifiedDeliveryIndicators}` (`null` until the phone says) and nothing else;
`receiveConfigurationChanged` fires after a committed change. Upstream `updateConfiguration` writes back;
Snowdrop's shell allows only these four keys.

## 0019: sync-only read receipts

`sendReceipt` takes `syncOnly` (`--sync-only`): only the sync to your own devices, nothing to the sender.
Never send it to an older build, which would send a real receipt. The reply carries `sync`: `success`,
`network`, `identity`, `unregistered`, `rate-limit`, `proof-required`, `skipped-no-aci`,
`skipped-single-device` or `error`; a failure logs one WARN with the type only.

## 0021: profile edits and the storage record

A name or avatar change marks it pending (`snowdrop-profile-storage-pending`), rotates the self storage id
and syncs. While pending, the given name, family name and avatar path come from local (empty included),
everything else merges as before; cleared once the upload is in the manifest.

## 0022: clean exit on stdin EOF

The shutdown hook no longer interrupts `main` after the command finished, which made the native build
abort (status 134) instead of exiting 0.

## 0023, 0024, 0026: phone-side answers and verification

- `syncMessage.messageRequestResponse {type, threadAci, threadE164 | groupId}` (`SPAM` and
  `BLOCK_AND_SPAM` need signal-service-java 0003).
- `syncMessage.verified {destinationAci, destinationNumber, state: DEFAULT|VERIFIED|UNVERIFIED}`; the
  identity key is not exposed.
- 0026 applies the answer to local stores (block, or unblock and share profile on accept; delete, spam
  and unknown change nothing). Nothing is sent; a group is saved without fetching or a storage sync.

## 0025: streamed `getAttachment`

The JSON-RPC response streams Base64 straight from the file (same wire format). A read error mid-response
ends the line and sends a `-32603` error for the same id. History downloads go through temporary files in
`<config>/snowdrop-tmp/` (0700, files 0600, swept at start), **not** `/tmp`, so plaintext stays in the
vault's RAM directory when the vault is on; that directory is never synced to the vault.

## 0027, 0028, 0029: delete for me and attachment cleanup

Needs signal-service-java 0004 and 0005.

- `sendDeleteForMeSync {recipient | groupId, messages: [{author, targetTimestamp}]}` tells your other
  devices; returns `{sent: false}` with no other device. Addressing uses the recipient store only (no
  contact discovery); usernames are refused.
- `syncMessage.deleteForMe` (only from your own other devices, applied by the client): `messageDeletes`,
  `conversationDeletes` (with `mostRecentMessages`, `mostRecentNonExpiringMessages`, `isFullDelete`),
  `localOnlyConversationDeletes`, `attachmentDeletes` (`clientUuid`, `fallbackDigest`,
  `fallbackPlaintextHash`). Conversations are one of `threadServiceId` / `threadGroupId` / `threadE164`,
  authors `authorServiceId` or `authorE164`. Received attachment JSON also carries `clientUuid` and
  `digest` for matching.
- `deleteAttachments {ids}` (1 to 1000) removes, per id and under a per-id lock, the pending backfill
  entry, the stored pointer and key, then the file and preview. Only a plain single-component name that is
  a regular file directly in the attachments directory is ever deleted. Missing ids are not errors.
  Returns `{deleted}`. Nothing goes to the phone.
- File extensions from senders are reduced to `A-Za-z0-9_.-`. Ids from older builds may hold spaces;
  Snowdrop filters ids with its own rule (`isDeletableAttachmentId`).
- Snowdrop runs signal-cli with `--ignore-stories`. Not verified against a phone.

## 0030: a refused request line is an error

A string over Jackson's 20,000,000 limit (any attachment from about 15 MB as a data URI) killed the
process. Any unreadable line now gets `-32700` with `id: null` (nothing echoed) and reading continues; the
string limit is 150,000,000, covering 100 MiB as base64. Large files can also be sent by path.

## 0031: one bad message does not end receiving

The libraries throw Java errors, not exceptions, for some contents (a typing notice with a group id of a wrong size, a
story text without a style). They escaped the receive loop and ended its thread, so nothing more arrived until a restart.
Such a message is now logged and skipped; an interrupt or an exhausted VM still ends receiving.

## The native build

`--native` with `SNOWDROP_GRAALVM` (GraalVM CE JDK 25 with `native-image`; about 5 GiB RAM, 6 minutes;
Linux x86-64 only) builds into `dist-native/`, smoke-tested, installed beside (never replacing)
the Java build as `bin/signal-cli-history-native/`. Inputs under `native/`: `gen-native-metadata.py`
(reflection for JSON and history types, run every build), AWT JNI metadata and
`native-image.properties` (libsignal ships beside the binary as `libsignal_jni.so`). It starts much faster
and uses less memory, but is opt-in (`SNOWDROP_SIGNAL_CLI_NATIVE=1`) and falls back to Java; see
[docs/DESKTOP.md](../../docs/DESKTOP.md#native-build-and-the-java-fallback).

## Phone verification

Optional, when you are ready to add a test device (the phone needs a free linked-device slot). Uses a new
data directory; the current Snowdrop install is untouched.

```sh
SNOWDROP_HISTORY_TEST_DIR="$(mktemp -d /tmp/snowdrop-history-phone.XXXXXX)"
patches/signal-cli/dist/signal-cli/bin/signal-cli \
  --config "$SNOWDROP_HISTORY_TEST_DIR" --scrub-log link --name Snowdrop-history-test
```

Scan the QR code, choose history transfer, and check the log reports `IMPORTED`. Then page without
printing contents, and repeat with `--archive-id` and `--after` to see cursors advance:

```sh
patches/signal-cli/dist/signal-cli/bin/signal-cli \
  --config "$SNOWDROP_HISTORY_TEST_DIR" --scrub-log --output json getHistory --limit 100 |
  python3 -c 'import json,sys; p=json.load(sys.stdin); print({k: p.get(k) for k in ("archiveId", "nextCursor", "hasMore")}, "frames:", len(p.get("entries", [])))'
```

Share only the outcome or error. Afterwards remove **Snowdrop-history-test** from the phone's Linked devices
and then delete that directory (it holds sensitive data).
