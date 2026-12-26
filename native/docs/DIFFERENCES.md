# Where the native app and the TypeScript differ

Everything not listed here is meant to behave the same. Add to it when porting shows something new.

## Kept, though it looks wrong

These are in both. Changing one is a decision of its own.

- **Safety**: a message that could not be decrypted names its sender as signal-cli does, without looking up who that is.
- **History**: one malformed number fails a whole archive page or directory. Group descriptions from the archive keep
  their bidirectional control characters.
- **Contacts**: an empty nickname shows as no name.
- **Requests**: an answer without a person is addressed to `dm:`.
- **Groups**: a group update that comes while the one before it is being applied can announce the earlier change twice.
- **Errors**: an unreadable answer to an edit, reaction or delete counts as "not sent", though it may have happened.
- **Sending**: a chat deleted in the instant before a message gets its number does not stop that message. Deleting asks
  first, so this cannot be hit by hand. A failure reason stays on a message until it is sent.
- **Import**: if refreshing a chat fails after its last page, the chat counts as done and the error is not reported. The
  count of imported messages includes pages that were taken twice.

## Better in Rust

- An unsent message that is edited sends the custom emoji of its new text; the TypeScript sends those of the old one.
- What a retry is to send is saved even if the message is not on screen.
- A failed delete brings back which of a message's files could not be shown.
- A chat deleted while a message to it goes out keeps nothing of that message; in the TypeScript its row can stay.
- A message that was sent but could not be recorded counts as sent for everything that listens.
- Clearing the history stops an import at once, and a load that is no longer wanted drops its request.
- `sanitizeUserCss`: see the bugs in [PLAN.md](PLAN.md).

## Different by design

- Pictures and files are bytes, not object URLs. Dropping a future replaces abort signals.
- The transport retries the event stream, not the adapter. A connect that fails shows as an error, one that was called
  off as offline.
- Sticker packs are sorted by their title in lower case, not by the rules of the user's language.
- Linux only: no Mac shortcuts, and no warning about shortcuts a browser keeps for itself.
- Notifications: the TypeScript on Linux asks for no permission, and clicking a notification does nothing. So here, too.
