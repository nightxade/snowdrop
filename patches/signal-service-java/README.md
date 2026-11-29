# signal-service-java unknown-fields hook

Base: [Turasa/libsignal-service-java](https://github.com/Turasa/libsignal-service-java), tag
`v2.15.3_unofficial_153`, commit `d1b477f1339a1aaf2de4c8a6dff9ef52851fe3b0` (GPG-signed by AsamK,
verified). This is the exact source for the jar signal-cli v0.14.8 depends on: its coordinate is
`com.github.turasa:signal-service-java:2.15.3_unofficial_153`, published from this repository's
`:lib:libsignal-service` Gradle module (its `build.gradle.kts` sets `publications.mavenJava.pom.
artifactId = "signal-service-java"`). Confirmed against the cached jar's own POM
(`~/.gradle/caches/modules-2/files-2.1/com.github.turasa/signal-service-java/2.15.3_unofficial_153/
.../signal-service-java-2.15.3_unofficial_153.pom`): groupId, artifactId, version, licence
(`GPLv3`), and the three listed developers (Moxie Marlinspike, Sebastian Scheibner, Tilman
Hoffbauer) match this tag's own POM declaration verbatim. (signal-cli's own `libs.versions.toml`
actually depends on the sibling `com.github.turasa:signal-network` artifact from the same
repository, which in turn depends on `signal-service-java` at the same version — see "Why
`signal-network` and not `signal-service-java` directly" below.)

Licence: GPL-3.0 (this repository's root `LICENSE`; the two upstream files this patch touches
each carry the header `Licensed according to the LICENSE file in this repository`, the
convention this repo uses for its older, Open-Whisper-Systems-era GPLv3 files). The new test file
added by this patch carries the same header. No new runtime source files are added — the patch
only extends two existing classes — so no new SPDX header conventions were needed.

## What this patch adds

A single, generic extension point, unrelated to any specific feature:
`SignalServiceDataMessage` gains an optional `unknownFields: ByteString` (Wire's own
`okio.ByteString`), settable via `Builder#withUnknownFields(ByteString?)`. Where this library
builds the outgoing `DataMessage` proto
(`SignalServiceMessageSender.createDataMessage`), it merges those bytes in via Wire's own public
`Message.Builder#addUnknownFields(ByteString)` — the same mechanism Wire itself uses internally
to round-trip any field a consumer's `.proto` doesn't declare. This library doesn't parse or
otherwise care what's in those bytes; callers (signal-cli's own patch 0011) are responsible for
encoding valid proto field-tag-prefixed bytes.

This alone is enough for a downstream caller to attach an arbitrary extra proto field — by field
number — to an outgoing `DataMessage`, without this library knowing the field number or payload
shape. See `patches/signal-cli/README.md`'s "Custom emoji" section for the field this unlocks
(field 9000, a `SnowdropExtension` submessage).

Receiving a message with an unknown field needs **no change here**: signal-cli already has
access to the raw, pre-`SignalServiceContent`-conversion `Content`/`DataMessage` Wire proto
(`SignalServiceCipherResult#getContent()`, used in `IncomingMessageHandler.validate`), and that
proto's own `unknownFields()` accessor is already public — Wire's decoder collects it during
normal decoding regardless of this patch. Only the _send_ side needed a hook, since every public
multi-recipient/group send path takes the high-level `SignalServiceDataMessage`, which had no
unknown-field slot before this patch.

Files touched:

- `lib/libsignal-service/build.gradle.kts` — bumps only this module's own published version to
  `2.15.3_unofficial_153-snowdrop.4`. Its sibling modules (`core:network`, `core:util-jvm`,
  `core:models-jvm`), which this module depends on, keep the stock upstream version and are
  resolved from the normal `com.github.turasa` Maven coordinates — this patch republishes only
  the one jar it actually touches.
- `lib/libsignal-service/src/main/java/.../api/messages/SignalServiceDataMessage.kt` — the new
  field and builder method.
- `lib/libsignal-service/src/main/java/.../api/SignalServiceMessageSender.java` — the 4-line
  merge-in at the end of `createDataMessage`.
- `lib/libsignal-service/src/test/java/.../api/messages/SignalServiceDataMessageUnknownFieldsTest.kt`
  (new) — covers the builder plumbing and a real Wire encode/decode round trip through
  `addUnknownFields`/`ADAPTER.encode`/`ADAPTER.decode`.

## Why `signal-network` and not `signal-service-java` directly

signal-cli's `gradle/libs.versions.toml` declares `com.github.turasa:signal-network` (not
`signal-service-java`) as its one direct dependency on this repository; `signal-network`'s own
POM depends on `signal-service-java` at the same pinned version. The dependency substitution in
`patches/signal-cli`'s build wiring (see that patch set's README) only needs to retarget the
`signal-service-java` coordinate — `signal-network` itself is untouched and keeps resolving
normally from Maven Central.

## Building and publishing the patched jar

Requires JDK 25 and network access (Gradle resolves this repo's own dependencies from Maven
Central as usual). `scripts/build-signal-cli.sh` (repo root) drives this automatically; to do it
by hand:

```sh
git clone https://github.com/Turasa/libsignal-service-java.git
cd libsignal-service-java
git checkout --detach d1b477f1339a1aaf2de4c8a6dff9ef52851fe3b0
git apply /path/to/snowdrop/patches/signal-service-java/0001-snowdrop-unknown-fields-hook.patch

export JAVA_HOME=/path/to/jdk-25
export SNOWDROP_SIGNAL_SERVICE_REPO=/path/to/a/local/maven/repo/dir

./gradlew --no-daemon :lib:libsignal-service:test
./gradlew --no-daemon \
  --init-script /path/to/snowdrop/patches/signal-service-java/publish-local.init.gradle.kts \
  :lib:libsignal-service:publishAllPublicationsToSnowdropLocalRepository
```

This publishes the jar, sources, javadoc and Gradle module metadata to
`$SNOWDROP_SIGNAL_SERVICE_REPO/com/github/turasa/signal-service-java/2.15.3_unofficial_153-snowdrop.4/`
— a plain directory repo under this patch set's own work tree
(`patches/signal-service-java/.work/m2repo` when driven by `scripts/build-signal-cli.sh`), never
the shared `~/.m2` (`mavenLocal()`), so this never leaks into unrelated Gradle/Maven builds on the
same machine. `publish-local.init.gradle.kts` is what adds that directory as a publishing
target — it's Snowdrop build plumbing, kept out of the semantic patch, since it configures
`PublishingExtension` from the outside rather than editing this module's own `build.gradle.kts`.

`patches/signal-cli`'s own `lib/build.gradle.kts` patch then points at this jar: set
`SNOWDROP_SIGNAL_SERVICE_VERSION=2.15.3_unofficial_153-snowdrop.4` and
`SNOWDROP_SIGNAL_SERVICE_REPO` (the same directory) when building signal-cli, and its Gradle
dependency substitution does the rest. See `patches/signal-cli/README.md`.

### Pinned checksums for three POMs (`0002`)

This repository's Gradle build has dependency verification enabled
(`gradle/verification-metadata.xml`). With Gradle 9.4.1, resolving the buildscript/plugin and test
classpaths pulls in three transitive POMs the checked-in metadata has no checksums for
(`com.google.guava:guava-parent:32.1.3-jre`, `org.jetbrains.kotlinx:kotlinx-coroutines-bom:1.6.4`,
`org.junit:junit-bom:5.8.2`); this happens on a clean, unpatched checkout too.
`0002-pin-missing-pom-checksums.patch` adds their SHA-256s, after checking each file against
Maven Central's published SHA-1. Verification stays strict: any other missing or mismatched
checksum still fails the build.

### Message-request answers: SPAM and BLOCK_AND_SPAM (`0003`)

`SignalServiceContent` turns a synced `SyncMessage.MessageRequestResponse` into a
`MessageRequestResponseMessage`, but its `when` mapped only `ACCEPT`, `DELETE`, `BLOCK` and
`BLOCK_AND_DELETE`; every other wire value, including `SPAM` (5) and `BLOCK_AND_SPAM` (6), fell into
`else -> UNKNOWN`. `MessageRequestResponseMessage.Type` already has `SPAM` and `BLOCK_AND_SPAM`, so
`0003-spam-message-request-response.patch` adds the two missing branches and nothing else.
Without it, "Block and report spam" on the phone reached signal-cli as `UNKNOWN`, so nothing here
(`patches/signal-cli` 0023's JSON, 0026's blocking) could see it. This is why the published version is
`snowdrop.2`.

Files touched: `SignalServiceContent.kt` (the two branches) and the new
`SignalServiceContentMessageRequestResponseTest.kt`, which encodes a `Content` carrying a
`MessageRequestResponse` of wire type 5 and of type 6 (for a person and for a group), decodes it back
from bytes and runs it through `SignalServiceContent.createFrom`, and checks the four existing
types keep their mapping.

The wire enum has no `UNBLOCK_AND_ACCEPT` (values 0 to 6 only), so that library value is never produced
by decoding: an unblock made on the phone arrives as `ACCEPT`.

### Delete for me: send and receive `SyncMessage.DeleteForMe` (`0004`)

The generated proto classes already carry `SyncMessage.DeleteForMe` (`messageDeletes`,
`conversationDeletes`, `localOnlyConversationDeletes`, `attachmentDeletes`), but the library had no way to
send one and threw an incoming one away. `0004-delete-for-me-sync.patch` wires it exactly like
`AttachmentBackfillRequest`:

- `SignalServiceSyncMessage`: a `deleteForMe` field (the last constructor argument), the
  `forDeleteForMe(DeleteForMe)` factory and `getDeleteForMe()`.
- `SignalServiceMessageSender.sendSyncMessage`: a branch and `createDeleteForMeContent`, built on
  `createSyncMessageBuilder()` so the sync is padded like the others. Like every sync message it is a
  no-op (success, nothing sent) when the account has no linked devices.
- `SignalServiceContent.kt`: an incoming sync with `deleteForMe` now reaches the application as
  `getDeleteForMe()`. The stock parser fell through to `SignalServiceSyncMessage.empty()`.

Files touched: the three classes above and the new `SignalServiceContentDeleteForMeTest.kt`, which
decodes message deletes, conversation deletes and local-only deletes from wire bytes through
`SignalServiceContent.createFrom`, and checks `forDeleteForMe` and a sync message without the field.
This is why the published version is `snowdrop.3`.

No account capability is needed. `AccountAttributes.Capabilities` here has `storage`,
`versionedExpirationTimer`, `attachmentBackfill`, `spqr`, `usernameChangeSyncMessage` and
`optionalPhoneNumber`, and the registration and linking payloads of the current Signal Desktop build
send the same set (`attachmentBackfill`, `spqr`, `usernameChangeSyncMessage`, `optionalPhoneNumber`),
while that client sends and applies `DeleteForMe` syncs. The old `deleteSync` capability no longer
exists in this tree or in Desktop's capability list; the word survives only in Desktop's UI strings.

### Delete for me: attachment deletes (`0005`)

`SyncMessage.DeleteForMe.attachmentDeletes` (one attachment removed from a message on another device:
`conversation`, `targetMessage`, `clientUuid`, `fallbackDigest`, `fallbackPlaintextHash`) needs no
library code: `0004` already hands the decoded `DeleteForMe` proto to the application as it is, with all
four lists, and the application (`patches/signal-cli` 0028) reads and validates the entries. So
`0005-delete-for-me-attachment-deletes.patch` adds only the new test
`SignalServiceContentDeleteForMeAttachmentTest.kt`, which checks that every field of an attachment
delete survives the wire round trip through `SignalServiceContent.createFrom` (the target message, the
client uuid, both hashes, an entry naming only some of them, and a `DeleteForMe` that carries nothing
but attachment deletes). The published version moves to `snowdrop.4` with it (the version line lives in
`0001`), so a build that expects the attachment deletes is told apart from one that predates them.

## Verification performed

- `./gradlew :lib:libsignal-service:test` (strict dependency verification): full
  module suite, 648 tests, 0 failures, 0 errors, 7 skipped (includes the 3 new tests in
  `SignalServiceDataMessageUnknownFieldsTest`; `0003` adds 4 more in
  `SignalServiceContentMessageRequestResponseTest`, run on their own).
- Published the jar to a scratch local repo and inspected the generated POM: confirms the jar
  gets the bumped version while `core-network`/`util-jvm`/`models-jvm` stay at the stock
  `2.15.3_unofficial_153`.
- Not verified: an actual send/receive round trip against Signal's servers (no test account
  available in this environment) — covered instead by `patches/signal-cli`'s own tests and the
  `scripts/build-signal-cli.sh --test` run, and ultimately by the user's own real-phone check
  that official Signal clients show only the message text.
