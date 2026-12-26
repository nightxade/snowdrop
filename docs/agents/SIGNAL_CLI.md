# signal-cli adapter: notes

User setup is in [../SIGNAL_CLI.md](../SIGNAL_CLI.md). Code: `core/backend/signal-cli/`. Patches:
[../../patches/signal-cli/README.md](../../patches/signal-cli/README.md). Feature support is detected from
the `snowdrop-history.N` level in the daemon's version (`capabilities.ts`).

## API used

| Endpoint              | Used for                                     |
| --------------------- | -------------------------------------------- |
| `GET  /api/v1/check`  | Is the daemon up                             |
| `POST /api/v1/rpc`    | Every command                                |
| `GET  /api/v1/events` | Incoming events (SSE, resumable by event id) |

The desktop app speaks JSON-RPC over stdio instead. A stream silent for 45 s is treated as dead.

## Behaviour

- Group updates are computed by comparing the group before and after; several in a row are summarised.
- Edits re-send the original quote and no attachments (official clients keep the original's).
- Message request: sender is not a contact and does not share a profile (`profileSharing`), or a group with
  none of your contacts (signal-cli does not say who added you). No receipts or typing go out and media
  stays hidden until accepted. Answers from the phone arrive via a contact re-read after any unreadable
  sync message.
- Listing contacts can take minutes (profile refresh); connecting does not wait for it.

## Attachments and local files

signal-cli reads any non-`data:` string as a path. The adapter sends `data:` URIs, never empty, and
`rpc_guard.rs` enforces it on desktop (large files: [ENCRYPTION.md](ENCRYPTION.md), "Outgoing
attachments"). Nothing enforces it in the browser build. Incoming files become `blob:` URLs with a real
type only for common raster image, audio and video types.

## Phone history (patched)

A fresh link can receive history from the phone, which decides whether to send it; already linked accounts
are not backfilled. `getHistory` pages the archive into local history without notifications. A cached
boundary without an archive cursor is located by message identity first (skewed sender clocks), falling back
to its timestamp; gaps inside an existing cache are not filled. A failed transfer shows a warning after
linking.

## Polls

Polls are created, answered and ended from Snowdrop, in groups only (as in Signal Desktop, where
a one-to-one poll is behind a flag). Creating one is the composer's `+` menu → Poll; it sends
`sendPollCreate` (question, 2–10 options of at most 100 UTF-16 units, `noMulti` for single
choice) and the returned timestamp is the poll's id. Answering sends `sendPollVote` with the
poll's author and timestamp, every option now chosen (an empty list retracts) and `voteCount`,
which goes up by one with each change; receivers keep the vote with the highest count. Ending
a poll you wrote sends `sendPollTerminate`. A vote or an end that arrives before its poll is held
like a reaction or an edit (`PendingOpsBuffer`). Votes arrive as `dataMessage.pollVote` (our own
from other devices through sync transcripts), ends as `pollTerminate`, and a history archive's
`Poll` carries each option's voters and whether it ended. A poll Signal would refuse (no
question, fewer than two or more than ten options) is shown as a note, not a poll. These three
methods come with stock signal-cli (0.14.11 has them), not with a Snowdrop patch.

## Sticker packs: install one from a received sticker

Clicking a received sticker (or its "View sticker pack" menu item) opens a dialog with the
pack's cover, title, author and every sticker, and an Install button. Installing is the user's own
explicit action and, like Signal's own "Install", is synced to their phone; nothing is ever
installed implicitly. The pack key never reaches the TypeScript side: Snowdrop names the pack
by its hex id (`installKnownStickerPack`, patch 0017) and signal-cli looks the key up in its own
sticker store, where a live-received sticker or a history sticker (patch 0016, registered first)
has already put it. On a build without 0017 (`supportsStickerPackInstall` is false, patch level
below 17) the dialog still shows the pack, with Install disabled and a note. After an install the
composer's sticker picker lists the pack without a restart.

## Read receipts, typing indicators and link previews follow your phone

Signal keeps these three as account settings that the phone owns and linked devices follow. Signal
Desktop reads them from the phone's configuration sync and storage-service account record, and a
change made on Desktop is written back through the storage service (`ts/services/storageRecordOps`,
`ts/state/smart/Preferences`). Snowdrop does the same through patch 0018 (`getConfiguration`,
`receiveConfigurationChanged`): the phone's values decide whether Snowdrop sends read receipts and
typing indicators and whether it fetches link previews, Settings → Privacy and Behaviour show them
and say they're synced, and changing one there is written to signal-cli (`updateConfiguration`) and
on to the phone. With read receipts off, Snowdrop also hides other people's read marks, as Signal
does.

Until the first read after connecting has finished, none of the three is acted on: no receipt or
typing indicator is sent and no link is fetched (receipts earned in that moment are held, then sent
or dropped once the answer is in). A value the phone hasn't sent yet falls back to Snowdrop's own
setting for that one value. A signal-cli without patch 0018 (patch level below 18) can't be asked, so
Snowdrop's own settings apply and the Privacy page says so.

## Custom emoji from other people

An emoji someone else delivered with a message (below) can be added to your own collection:
click it inline in their message (or use the message's "Add :name: to my emoji" menu item). The
image is read through the same `getAttachment` path (`readAttachmentBlob`: bytes, not a `blob:` URL,
which the app's CSP can't fetch) and goes through exactly the checks of an image picked in
Settings → Custom emoji: at most 256 KB, PNG/JPEG/GIF/WebP, at most 1024 × 1024 pixels, a valid name,
and a free slot. If the name is taken by a _different_ image, the card offers a rename (never an
overwrite); if the same image is already in the collection, it says so. Nothing is uploaded or sent.

## Custom emoji: `:name:` text, with Snowdrop-to-Snowdrop delivery on a patched signal-cli

Custom emoji (Settings → Custom emoji, or the composer's "My emoji" tab) are typed or
inserted as plain `:name:` text — the text is all that's in a message's visible body.
Snowdrop renders a resolvable `:name:` inline as the emoji's image, at emoji size (jumbo if
the whole message is emoji, matching the rule for standard emoji — see `isJumbo` in
`src/ui/features/chat/message/MessageBody.tsx`).

Against a signal-cli built from this repo's patches (`patches/signal-cli`, patch 0011, and
its enabling `patches/signal-service-java` hook), the emoji's image is delivered too: when the
outgoing text contains `:name:` tokens matching the sender's own collection, Snowdrop uploads
each one's image as a normal encrypted attachment and the message carries `{name, attachment}`
pairs on an _unknown_ DataMessage field (9000). Official Signal clients, and any unpatched
signal-cli, silently ignore unknown fields — they still see only the `:name:` text. A Snowdrop
peer on a patched signal-cli decodes the field and renders the image inline, for that message
only; **own messages still resolve `:name:` from the viewer's own collection** (what they're
about to send, or already sent), and **received messages resolve only from that specific
message's own delivered emoji** — never the viewer's local collection, which has nothing to do
with what the sender used. Works in 1:1 chats, groups, and edits.

Capability detection is one pure function,
`src/core/backend/signal-cli/capabilities.ts` (`supportsCustomEmojiDelivery`): it checks the
connected daemon's own version string (fetched once at connect, via the `version` JSON-RPC
method) for a `snowdrop-history.N` patch level of at least 11. Against upstream signal-cli, an
older patched build, or the demo backend, this is false, and Snowdrop sends (and received
messages can only ever carry) plain `:name:` text — the exact behaviour this feature had before
patch 0011 existed, with no change in UI or data shape.

See [the patch README](../../patches/signal-cli/README.md)'s "Custom emoji" section for the wire shape, the JSON-RPC
`send`/`sendEditMessage` `customEmoji` param, and the `MessageEnvelope.Data.customEmoji`
receive shape this builds on; `patches/signal-service-java/README.md` for the one generic hook
(`SignalServiceDataMessage.Builder#withUnknownFields`) that made sending possible at all — the
public send API otherwise only accepts a `SignalServiceDataMessage` with no unknown-field slot,
and the raw-`Content` escape hatch (`resendContent`) has no group-send equivalent.

## Safety numbers

Snowdrop shows the same safety number Signal Desktop does (View safety number in a person's
profile, member menu and chat details): the QR code and the 60 digits in 12 groups of five,
with Mark as verified or Clear verification.

- `listIdentities` (for one person only) gives the digits, the scannable bytes for the QR code
  and the trust level: `TRUSTED_VERIFIED` is Desktop's verified, `TRUSTED_UNVERIFIED` its
  default, `UNTRUSTED` a new key you haven't approved.
- Mark as verified is `trust` with `verifiedSafetyNumber`: signal-cli checks the digits you
  compared against the key it holds, so a key that changed meanwhile is refused and Snowdrop
  shows Desktop's "has changed" notice with the new number.
- Clear verification, and Send anyway, are `trust` with `trustAllKnownKeys` for that one person:
  signal-cli accepts their current key unverified (Desktop's "default" state). signal-cli has no
  separate un-verify call. The Rust guard allows `trust` only for one person with one of those two
  forms, and `listIdentities` only for one person.
- A send stopped only by changed keys fails with `-4` and per-person `IDENTITY_FAILURE`;
  Snowdrop then opens Desktop's "Safety Number Changes" dialog. Send anyway accepts each new key
  (one you just verified stays verified) and sends the message again. Cancel leaves it failed,
  with Review safety number beside Retry.
- Incoming messages from a changed key stay in signal-cli's cache; trusting the key (either way)
  makes it deliver them.
- Desktop's automatic key verification (key transparency) has no signal-cli equivalent and is not
  offered. Safety numbers are never logged.
