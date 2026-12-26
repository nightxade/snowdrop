//! Parameter validation for `signal_cli_request`.
//!
//! signal-cli treats several string parameters as *file paths on the host*
//! unless they're `data:` URIs: `attachment`, `previewImage`, `avatar`
//! (`updateGroup`), each `customEmoji[].attachment`, and the third segment of
//! a `quoteAttachment` (`contentType:filename:previewFile`). Snowdrop's UI
//! only ever sends data URIs there, with one exception: an `attachment` may be
//! the path of a file the shell itself staged in its private scratch folder
//! (`attachment_scratch.rs`, how a big file avoids one huge JSON line). A
//! request that carries anything else can only come from a misbehaving (or
//! compromised) UI trying to make the daemon read a local file. Reject it
//! here, before it reaches signal-cli.
//!
//! signal-cli's JSON-RPC layer is lenient about how a parameter is spelled
//! (`preview-image` and `previewImage` are the same, and list parameters also
//! answer to a plural name like `attachments`), so keys are compared in a
//! canonical form: lowercased with `-` and `_` removed. That's a superset of
//! the spellings signal-cli accepts.
//!
//! Errors never include the offending value.

use regex::Regex;
use serde_json::{Map, Value};
use std::sync::OnceLock;
use std::time::Duration;

use crate::attachment_scratch::AttachmentScratch;
use crate::error::{Error, ErrorKind};

/// The only signal-cli JSON-RPC methods [`admit`] lets through.
///
/// signal-cli also exposes account-destroying and config methods (register,
/// unregister, deleteLocalAccountData, updateConfiguration, setPin, removePin,
/// updateAccount, verify, addDevice, removeDevice, …) that no part of
/// Snowdrop's UI ever calls. Rather than trust the caller to only ask for
/// the right thing, this is a positive allow-list: every method here is one
/// actually called from src/core/backend/signal-cli (the oracle),
/// and everything else — known-dangerous or simply unrecognised — is
/// rejected before it reaches signal-cli. Keep this in sync with those call
/// sites; if the UI needs a new method, add it here deliberately. A test
/// checks both ways: every call is listed, and every entry is still called.
pub const ALLOWED_METHODS: &[&str] = &[
    // Sending messages and conversation actions (SignalCliBackend.ts).
    "send",
    "sendTyping",
    // Read receipts; `syncOnly` (patch 0019) is a plain boolean, so it passes rpc_guard.rs as is.
    "sendReceipt",
    "sendReaction",
    "sendAdminDelete",
    "sendPinMessage",
    "sendUnpinMessage",
    // Polls (SignalCliBackend.ts: send with a poll, votePoll, terminatePoll):
    // create one in a conversation, change our answer on one, end one of ours.
    // Plain strings, numbers and booleans only (a question, its options, option
    // indexes, a poll's timestamp), so they pass rpc_guard.rs as is.
    "sendPollCreate",
    "sendPollVote",
    "sendPollTerminate",
    "remoteDelete",
    // "Delete for me" synced to the user's other devices (patch 0027,
    // SignalCliBackend.ts: syncDeleteForMe). A recipient or group id and
    // author/timestamp pairs only, so it passes rpc_guard.rs as is.
    "sendDeleteForMeSync",
    "updateContact",
    // Groups (SignalCliBackend.ts: updateGroup, createGroup, leaveGroup): edit
    // details, members, admins, permissions and the link; with no groupId it
    // makes a group; quitGroup leaves one. The photo is the only file-like
    // parameter and rpc_guard.rs requires it to be a data: URI. Never joinGroup:
    // the UI has no way to open a group link.
    "updateGroup",
    // Message requests (SignalCliBackend.ts: respondToMessageRequest,
    // setBlocked): accept or delete a request, block/unblock a contact or
    // group, and leave a group whose request was deleted. All take only a
    // recipient or group id (no files), so they pass rpc_guard.rs as is.
    "sendMessageRequestResponse",
    "block",
    "unblock",
    "quitGroup",
    // Directory (directory.ts).
    "listContacts",
    "listGroups",
    // The new-message dialog's "Find by phone number" / "Find by username"
    // (SignalCliBackend.ts: lookupRecipient): asks the server whether a number
    // or username belongs to a Signal user. Read-only, sends nothing to them,
    // and takes only strings, so it passes rpc_guard.rs as is.
    "getUserStatus",
    // Asks the primary device to resend contacts/groups/the block list
    // (SignalCliBackend.ts: syncContactsAndGroups, Settings → Connection).
    "sendSyncRequest",
    // Attachments (attachments.ts).
    "getAttachment",
    // Removes the files, stored pointers and pending re-download requests of
    // attachments that left the app for good (patch 0028, SignalCliBackend.ts:
    // deleteAttachments). Sends nothing to anyone; rpc_guard.rs lets through
    // only a list of plain attachment ids (no path separator, no `..`).
    "deleteAttachments",
    // Stickers (attachments.ts: getSticker; SignalCliBackend.ts: a history
    // sticker's pack is registered locally, never installed or synced).
    "getSticker",
    "registerHistoryStickerPack",
    // The sticker picker (SignalCliBackend.ts: listStickerPacks): a read-only
    // listing of the packs. Never addStickerPack/uploadStickerPack/
    // removeStickerPack: those take a pack key or uninstall.
    "listStickerPacks",
    // The pack dialog's explicit, user-clicked "Install" for a pack already
    // seen in a received sticker (SignalCliBackend.ts: installStickerPack).
    // Takes only a pack id; signal-cli looks the key up itself.
    "installKnownStickerPack",
    // Asks the primary device to re-upload an expired history attachment
    // (SignalCliBackend.ts: requestAttachmentBackfill).
    "requestAttachmentBackfill",
    "getHistoryDirectory",
    "getHistoryChat",
    "readHistory",
    "getHistoryReadState",
    // Linking and accounts (SignalCliBackend.ts, probe.ts). Never
    // register/unregister/addDevice/removeDevice: those create or destroy
    // accounts rather than read or send through an existing one.
    "startLink",
    "finishLink",
    "listAccounts",
    // The privacy settings the phone syncs (SignalCliBackend.ts: readPhonePrivacy /
    // updatePhonePrivacy). `getConfiguration` is a read; `updateConfiguration`
    // is restricted by rpc_guard.rs to the privacy booleans and nothing else.
    "getConfiguration",
    "updateConfiguration",
    // Capability detection (SignalCliBackend.ts: supportsCustomEmojiDelivery)
    // — reads back the running signal-cli's own version string so the UI can
    // tell whether it's a patched build that can deliver custom emoji images.
    // Takes no account and changes nothing.
    "version",
    // Settings → Profile (SignalCliBackend.ts: updateProfile): the user's own
    // name, about text and photo. rpc_guard.rs lets through only those
    // fields (never `mobileCoinAddress`) and requires the photo to be a data:
    // URI. It uploads the profile and tells the phone to refetch it.
    "updateProfile",
    // Avatars (SignalCliBackend.ts: getAvatar, via avatars.ts): reads one
    // picture from signal-cli's own store as base64 — a contact's, a profile's
    // (which also refreshes a stale profile) or a group's. Changes nothing.
    // rpc_guard.rs lets through exactly one selector (`contact`, `profile`
    // or `groupId`, plus `account`) and nothing else.
    "getAvatar",
    // Safety numbers (SignalCliBackend.ts: getSafetyNumber, setVerified,
    // approveIdentity). `listIdentities` reads one person's key: their safety
    // number (as digits and as the QR payload) and trust level. `trust` changes
    // what signal-cli will encrypt to, so rpc_guard.rs lets through only the two
    // things the UI does for one person: `verifiedSafetyNumber` (the number the
    // user compared and chose to verify, which signal-cli checks against the key
    // it holds) and `trustAllKnownKeys: true` (approve their current key, which
    // is also how a verification is cleared, as Signal Desktop's "Send anyway"
    // and "Clear verification" do). Never listIdentities for everyone.
    "listIdentities",
    "trust",
];

/// The allow-list's own `'static` copy of `method`, if it's allowed.
pub fn allowed_method(method: &str) -> Option<&'static str> {
    ALLOWED_METHODS.iter().copied().find(|m| *m == method)
}

/// Longest a single call may wait (finishLink waits for the phone to scan).
pub const MAX_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// How long a request from the UI may take: 30 s unless it says, at most [`MAX_TIMEOUT`].
pub fn request_timeout(timeout_ms: Option<u64>) -> Duration {
    Duration::from_millis(timeout_ms.unwrap_or(30_000)).min(MAX_TIMEOUT)
}

/// Every check on a request the UI wants sent, in order: the method is one the UI
/// calls, and no parameter makes signal-cli read a file of the host's, but for an
/// attachment staged in `scratch`. Answers the method's `'static` name.
pub fn admit(
    method: &str,
    params: Option<&Map<String, Value>>,
    scratch: Option<&AttachmentScratch>,
) -> Result<&'static str, Error> {
    let Some(allowed) = allowed_method(method) else {
        return Err(Error::new(
            ErrorKind::Config,
            format!("{method} is not a method Snowdrop's UI may call."),
        ));
    };
    validate_request_staged(method, params, scratch)?;
    Ok(allowed)
}

fn canonical(key: &str) -> String {
    key.chars()
        .filter(|c| *c != '-' && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// signal-cli's own data-URI pattern (`DataURI.DATA_URI_PATTERN`), with Java's
/// `.` spelled out (it refuses every line terminator, `\n`, `\r`, U+0085,
/// U+2028 and U+2029, where Rust's refuses only `\n`) and the literal parts
/// lowercase only, which is stricter than signal-cli's case-insensitive match.
/// A string that fails it isn't decoded as inline data: signal-cli opens it
/// as a file path.
const DATA_URI_PATTERN: &str = r"\Adata:([^\n\r\u{85}\u{2028}\u{2029}]+?/[^\n\r\u{85}\u{2028}\u{2029}]+?)?(;[^\n\r\u{85}\u{2028}\u{2029}]+?=[^\n\r\u{85}\u{2028}\u{2029}]+?)?(;base64)?,[^\n\r\u{85}\u{2028}\u{2029}]+\z";

/// True for a string signal-cli will decode as an inline attachment rather
/// than open as a file: a full match of [`DATA_URI_PATTERN`], and no control
/// character or line separator anywhere (stricter than signal-cli needs, but
/// nothing the UI sends has one).
pub fn is_data_uri(s: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN
        .get_or_init(|| Regex::new(DATA_URI_PATTERN).expect("the data URI pattern compiles"));
    !s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        && pattern.is_match(s)
}

fn reject(what: &str) -> Error {
    Error::new(
        ErrorKind::Config,
        format!("Snowdrop only sends files to signal-cli inline: {what} must be a data: URI."),
    )
}

/// Each string in `v` (a string, an array of strings, or null) must satisfy `ok`.
fn each_string(v: &Value, what: &str, ok: impl Fn(&str) -> bool) -> Result<(), Error> {
    match v {
        Value::Null => Ok(()),
        Value::String(s) => ok(s).then_some(()).ok_or_else(|| reject(what)),
        Value::Array(items) => items.iter().try_for_each(|i| match i {
            Value::String(s) if ok(s) => Ok(()),
            _ => Err(reject(what)),
        }),
        _ => Err(reject(what)),
    }
}

fn custom_emoji_entry(v: &Value) -> Result<(), Error> {
    match v.as_object().and_then(|o| o.get("attachment")) {
        Some(Value::String(s)) if is_data_uri(s) => Ok(()),
        _ => Err(reject("a custom emoji's attachment")),
    }
}

/// A quote attachment is `contentType[:filename]`; a third part is a path.
fn is_quote_attachment(s: &str) -> bool {
    s.matches(':').count() < 2
}

/// The only keys `updateConfiguration` may carry from the UI: the four privacy
/// settings the phone syncs (canonical form), plus the multi-account selector.
const CONFIGURATION_KEYS: &[&str] = &[
    "readreceipts",
    "typingindicators",
    "linkpreviews",
    "unidentifieddeliveryindicators",
];

/// `updateConfiguration` also covers things the UI never touches (number
/// visibility, discoverability): only the privacy booleans get through, each a
/// real JSON boolean, and `account` is the one other key allowed.
fn validate_configuration_params(params: Option<&Map<String, Value>>) -> Result<(), Error> {
    let reject = || {
        Error::new(
            ErrorKind::Config,
            "Snowdrop may only change read receipts, typing indicators and link previews through updateConfiguration.",
        )
    };
    let Some(params) = params else { return Ok(()) };
    for (key, value) in params {
        let key = canonical(key);
        if key == "account" {
            if !matches!(value, Value::String(_) | Value::Null) {
                return Err(reject());
            }
        } else if !CONFIGURATION_KEYS.contains(&key.as_str()) || !value.is_boolean() {
            return Err(reject());
        }
    }
    Ok(())
}

/// The only keys `updateProfile` may carry from the UI (canonical form): the
/// profile text, the photo, and the multi-account selector.
const PROFILE_TEXT_KEYS: &[&str] = &["givenname", "familyname", "about", "aboutemoji"];

/// `updateProfile` also takes a `MobileCoin` address and signal-cli answers to
/// `name` for the given name: the UI uses neither, so only the profile text
/// (strings), `avatar` (a string, which the file-reference rules then require
/// to be a data: URI), `removeAvatar` (a real boolean) and `account` get through.
fn validate_profile_params(params: Option<&Map<String, Value>>) -> Result<(), Error> {
    let reject = || {
        Error::new(
            ErrorKind::Config,
            "Snowdrop may only change a profile's name, about text and photo through updateProfile.",
        )
    };
    let Some(params) = params else { return Ok(()) };
    for (key, value) in params {
        let key = canonical(key);
        let ok = match key.as_str() {
            "account" => matches!(value, Value::String(_) | Value::Null),
            "avatar" => value.is_string(),
            "removeavatar" => value.is_boolean(),
            k if PROFILE_TEXT_KEYS.contains(&k) => value.is_string(),
            _ => false,
        };
        if !ok {
            return Err(reject());
        }
    }
    Ok(())
}

/// `getAvatar` reads one picture out of signal-cli's own store, picked by
/// exactly one selector (canonical form): a contact's (`contact`), a profile's
/// (`profile`) or a group's (`groupid`); `account` is the multi-account
/// selector. Each is a string.
const AVATAR_SELECTORS: &[&str] = &["contact", "profile", "groupid"];

/// Only the selector keys get through, one of them, and no other key
/// (signal-cli takes nothing else for `getAvatar`).
fn validate_avatar_params(params: Option<&Map<String, Value>>) -> Result<(), Error> {
    let reject = || {
        Error::new(
            ErrorKind::Config,
            "Snowdrop may only ask getAvatar for one contact, profile or group picture.",
        )
    };
    let Some(params) = params else {
        return Err(reject());
    };
    let mut selectors = 0;
    for (key, value) in params {
        let key = canonical(key);
        if key == "account" {
            if !matches!(value, Value::String(_) | Value::Null) {
                return Err(reject());
            }
        } else if AVATAR_SELECTORS.contains(&key.as_str())
            && value.as_str().is_some_and(|s| !s.is_empty())
        {
            selectors += 1;
        } else {
            return Err(reject());
        }
    }
    if selectors == 1 {
        Ok(())
    } else {
        Err(reject())
    }
}

/// `listIdentities` without `number` lists every key signal-cli knows, each with
/// its safety number computed (thousands of hash rounds apiece). The UI only
/// ever asks about one person, so exactly that is allowed: `number` (a contact's
/// id or phone number, a non-empty string) and the `account` selector.
fn validate_list_identities_params(params: Option<&Map<String, Value>>) -> Result<(), Error> {
    let reject = || {
        Error::new(
            ErrorKind::Config,
            "Snowdrop may only ask listIdentities about one person's safety number.",
        )
    };
    let Some(params) = params else {
        return Err(reject());
    };
    let mut subjects = 0;
    for (key, value) in params {
        let key = canonical(key);
        if key == "account" {
            if !matches!(value, Value::String(_) | Value::Null) {
                return Err(reject());
            }
        } else if key == "number" && value.as_str().is_some_and(|s| !s.is_empty()) {
            subjects += 1;
        } else {
            return Err(reject());
        }
    }
    if subjects == 1 { Ok(()) } else { Err(reject()) }
}

/// A safety number as signal-cli prints it: 60 digits, usually in groups of
/// five. Nothing else (a 66-character fingerprint, or base64 of the scannable
/// form, which signal-cli also parses) is something the UI sends.
fn is_safety_number(s: &str) -> bool {
    let digits: Vec<char> = s.chars().filter(|c| *c != ' ').collect();
    digits.len() == 60 && digits.iter().all(char::is_ascii_digit)
}

/// `trust` changes who signal-cli will encrypt to, so it is held to the two
/// things the UI does: mark one person's key verified (`verifiedSafetyNumber`,
/// the number the user compared and chose to verify, which signal-cli checks
/// against the key it holds) and approve or un-verify one person's current key
/// (`trustAllKnownKeys: true`, what Signal Desktop's "Send anyway" and "Clear
/// verification" do). `recipient` is one non-empty string, exactly one of the
/// two selectors is present, and `account` is the multi-account selector.
fn validate_trust_params(params: Option<&Map<String, Value>>) -> Result<(), Error> {
    let reject = || {
        Error::new(
            ErrorKind::Config,
            "Snowdrop may only mark one person's safety number verified or approve their current key through trust.",
        )
    };
    let Some(params) = params else {
        return Err(reject());
    };
    let (mut recipients, mut selectors) = (0, 0);
    for (key, value) in params {
        let ok = match canonical(key).as_str() {
            "account" => matches!(value, Value::String(_) | Value::Null),
            "recipient" => {
                recipients += 1;
                value.as_str().is_some_and(|s| !s.is_empty())
            }
            "verifiedsafetynumber" => {
                selectors += 1;
                value.as_str().is_some_and(is_safety_number)
            }
            "trustallknownkeys" => {
                selectors += 1;
                *value == Value::Bool(true)
            }
            _ => false,
        };
        if !ok {
            return Err(reject());
        }
    }
    if recipients == 1 && selectors == 1 {
        Ok(())
    } else {
        Err(reject())
    }
}

/// The most ids one `deleteAttachments` call may name (signal-cli refuses more, too).
const MAX_DELETE_ATTACHMENT_IDS: usize = 1000;

/// The longest attachment id accepted (a `history:` id is the longest kind, far shorter).
const MAX_ATTACHMENT_ID_LEN: usize = 512;

/// A plain attachment id, the kind `getAttachment` takes: non-empty, no path
/// separator (`/`, `\\`), no `..`, no NUL or other control character.
/// signal-cli takes an id as a file name only when it is one plain name; this
/// keeps anything that is not an id from reaching it at all. The app's own
/// `isDeletableAttachmentId` (`attachmentIds.ts`) is the same rule, so an id
/// this refuses is never sent.
fn is_plain_attachment_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ATTACHMENT_ID_LEN
        && !id.contains("..")
        && !id.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// `deleteAttachments` (patch 0028) removes files and stored keys from
/// signal-cli's data, so only the one shape the UI sends passes: `ids`, a list
/// of one to [`MAX_DELETE_ATTACHMENT_IDS`] plain attachment ids, and the
/// multi-account selector `account`. Nothing else, and never a single `id` or a
/// non-list.
fn validate_delete_attachments_params(params: Option<&Map<String, Value>>) -> Result<(), Error> {
    let reject = || {
        Error::new(
            ErrorKind::Config,
            "Snowdrop may only remove attachments by a list of plain attachment ids through deleteAttachments.",
        )
    };
    let Some(params) = params else {
        return Err(reject());
    };
    let mut lists = 0;
    for (key, value) in params {
        let ok = match canonical(key).as_str() {
            "account" => matches!(value, Value::String(_) | Value::Null),
            "ids" => {
                lists += 1;
                value.as_array().is_some_and(|ids| {
                    !ids.is_empty()
                        && ids.len() <= MAX_DELETE_ATTACHMENT_IDS
                        && ids
                            .iter()
                            .all(|id| id.as_str().is_some_and(is_plain_attachment_id))
                })
            }
            _ => false,
        };
        if !ok {
            return Err(reject());
        }
    }
    if lists == 1 { Ok(()) } else { Err(reject()) }
}

/// Every request's parameter check: the file-reference rules for all methods,
/// plus the strict key allow-lists for `updateConfiguration`, `updateProfile`,
/// `getAvatar`, `listIdentities`, `trust` and `deleteAttachments`.
pub fn validate_request(method: &str, params: Option<&Map<String, Value>>) -> Result<(), Error> {
    validate_request_staged(method, params, None)
}

/// [`validate_request`], where an `attachment` may also be a file `staged` (`attachment_scratch`) wrote: a path the
/// shell itself put in its private folder, which is how a big file reaches signal-cli without one huge JSON line.
/// Nothing but an attachment takes a path, and only one that `owns` accepts.
pub fn validate_request_staged(
    method: &str,
    params: Option<&Map<String, Value>>,
    staged: Option<&AttachmentScratch>,
) -> Result<(), Error> {
    validate_params_staged(params, staged)?;
    match method {
        "updateConfiguration" => validate_configuration_params(params)?,
        "updateProfile" => validate_profile_params(params)?,
        "getAvatar" => validate_avatar_params(params)?,
        "listIdentities" => validate_list_identities_params(params)?,
        "trust" => validate_trust_params(params)?,
        "deleteAttachments" => validate_delete_attachments_params(params)?,
        _ => {}
    }
    Ok(())
}

/// Rejects any request whose file-reference parameters aren't inline data.
pub fn validate_params(params: Option<&Map<String, Value>>) -> Result<(), Error> {
    validate_params_staged(params, None)
}

fn validate_params_staged(
    params: Option<&Map<String, Value>>,
    staged: Option<&AttachmentScratch>,
) -> Result<(), Error> {
    let Some(params) = params else { return Ok(()) };
    for (key, value) in params {
        match canonical(key).as_str() {
            "attachment" | "attachments" => each_string(value, "an attachment", |s| {
                is_data_uri(s) || staged.is_some_and(|scratch| scratch.owns(s))
            })?,
            "previewimage" | "previewimages" => {
                each_string(value, "a link preview image", is_data_uri)?;
            }
            "avatar" | "avatars" => each_string(value, "an avatar", is_data_uri)?,
            "quoteattachment" | "quoteattachments" => each_string(
                value,
                "a quote attachment (no preview file part)",
                is_quote_attachment,
            )?,
            "customemoji" | "customemojis" => match value {
                Value::Null => {}
                Value::Array(items) => items.iter().try_for_each(custom_emoji_entry)?,
                other => custom_emoji_entry(other)?,
            },
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(v: Value) -> Result<(), Error> {
        validate_params(v.as_object())
    }

    const URI: &str = "data:image/png;filename=a.png;base64,AAAA";

    #[test]
    fn accepts_inline_data_in_every_shape() {
        assert!(check(json!({})).is_ok());
        assert!(validate_params(None).is_ok());
        assert!(check(json!({ "attachment": [URI, URI] })).is_ok());
        assert!(check(json!({ "attachment": URI })).is_ok());
        assert!(check(json!({ "previewImage": URI, "message": "hi" })).is_ok());
        assert!(check(json!({ "avatar": URI })).is_ok());
        assert!(check(json!({ "customEmoji": [{ "name": "x", "attachment": URI }] })).is_ok());
        assert!(check(json!({ "quoteAttachment": ["image/png", "image/png:a.png"] })).is_ok());
        assert!(check(json!({ "attachment": null })).is_ok());
    }

    #[test]
    fn rejects_paths_for_attachment() {
        for bad in [
            "/etc/passwd",
            "~/.ssh/id_ed25519",
            "../x",
            "file:///etc/passwd",
            "DATA:x,y",
            "data:x",
            "data:x,",
        ] {
            assert!(check(json!({ "attachment": bad })).is_err(), "{bad}");
            assert!(check(json!({ "attachment": [URI, bad] })).is_err(), "{bad}");
        }
        assert!(
            check(json!({ "attachment": "data:text/plain\n;base64,../../etc/passwd" })).is_err()
        );
        // Not what signal-cli's own pattern takes as inline data (it would open
        // these as files): no comma straight after the optional header parts,
        // or a line separator Java's `.` refuses, or a line break in the data.
        for bad in [
            "data:x,y",
            "data:image/png\u{2028};base64,AAAA",
            "data:image/png\u{85};base64,AAAA",
            "data:image/png;base64,AA\nAA",
            "data:image/png;base64,AA\u{2029}AA",
            "data:image/png;base64,AA\0AA",
        ] {
            assert!(!is_data_uri(bad), "{bad:?}");
            assert!(check(json!({ "attachment": bad })).is_err(), "{bad:?}");
        }
        for good in [
            "data:image/png;base64,AAAA",
            "data:image/jpeg;filename=a.jpg;base64,AAAA",
            "data:,hello",
            "data:text/plain,hello%20world",
        ] {
            assert!(is_data_uri(good), "{good:?}");
        }
        assert!(check(json!({ "attachment": 5 })).is_err());
        assert!(check(json!({ "attachment": [URI, 5] })).is_err());
        assert!(check(json!({ "attachment": { "a": URI } })).is_err());
    }

    #[test]
    fn update_group_takes_a_group_photo_only_inline() {
        let params = |avatar: &str| {
            json!({
                "groupId": "G==",
                "name": "Club",
                "member": ["a", "b"],
                "removeMember": ["c"],
                "admin": ["a"],
                "link": "enabled-with-approval",
                "resetLink": true,
                "setPermissionAddMember": "only-admins",
                "avatar": avatar
            })
        };
        assert!(
            check_request(
                "updateGroup",
                params("data:image/jpeg;filename=avatar;base64,AAAA")
            )
            .is_ok()
        );
        for bad in [
            "/home/u/.ssh/id_rsa",
            "~/photo.png",
            "file:///etc/passwd",
            "data:image/png;base64,",
            "DATA:image/png;base64,AAAA",
        ] {
            assert!(check_request("updateGroup", params(bad)).is_err(), "{bad}");
        }
        // A new group is the same call with no groupId.
        assert!(check_request("updateGroup", json!({ "name": "Club", "member": ["a"] })).is_ok());
        assert!(
            check_request(
                "updateGroup",
                json!({ "name": "Club", "avatar": "/etc/passwd" })
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_paths_for_preview_image_and_avatar() {
        assert!(check(json!({ "previewImage": "/home/u/.ssh/id_rsa" })).is_err());
        assert!(check(json!({ "avatar": "/home/u/.ssh/id_rsa" })).is_err());
        assert!(check(json!({ "avatar": ["/x"] })).is_err());
    }

    #[test]
    fn rejects_paths_in_custom_emoji() {
        assert!(
            check(json!({ "customEmoji": [{ "name": "x", "attachment": "/etc/passwd" }] }))
                .is_err()
        );
        assert!(check(json!({ "customEmoji": [{ "name": "x" }] })).is_err());
        assert!(
            check(json!({ "customEmoji": [{ "name": "x", "attachment": URI }, "nope"] })).is_err()
        );
        assert!(
            check(json!({ "customEmoji": { "name": "x", "attachment": "/etc/passwd" } })).is_err()
        );
    }

    #[test]
    fn rejects_a_quote_attachment_preview_file_segment() {
        assert!(check(json!({ "quoteAttachment": ["image/png:a.png:/etc/passwd"] })).is_err());
        assert!(check(json!({ "quoteAttachment": "image/png:a.png:/etc/passwd" })).is_err());
        assert!(check(json!({ "quoteAttachment": ["image/png", "a:b:c"] })).is_err());
        assert!(check(json!({ "quoteAttachment": [1] })).is_err());
    }

    #[test]
    fn catches_alternate_spellings_signal_cli_accepts() {
        for key in [
            "attachments",
            "Attachment",
            "preview-image",
            "previewImage",
            "quote-attachment",
            "quoteAttachments",
            "custom-emoji",
            "customEmojis",
            "avatar",
        ] {
            let value = if key.to_lowercase().contains("emoji") {
                json!([{ "attachment": "/x" }])
            } else {
                json!("/etc/passwd:x:y")
            };
            assert!(check(json!({ key: value })).is_err(), "{key}");
        }
    }

    fn check_request(method: &str, v: Value) -> Result<(), Error> {
        validate_request(method, v.as_object())
    }

    #[test]
    fn update_configuration_accepts_only_the_privacy_booleans() {
        assert!(check_request("updateConfiguration", json!({})).is_ok());
        assert!(check_request("updateConfiguration", json!({ "account": "+15550001" })).is_ok());
        assert!(check_request(
            "updateConfiguration",
            json!({ "readReceipts": false, "typingIndicators": true, "linkPreviews": false, "unidentifiedDeliveryIndicators": true }),
        )
        .is_ok());
        // signal-cli accepts the flag spelling too.
        assert!(check_request("updateConfiguration", json!({ "read-receipts": true })).is_ok());
    }

    #[test]
    fn update_configuration_rejects_everything_else() {
        for bad in [
            json!({ "phoneNumberSharingMode": "nobody" }),
            json!({ "phone-number-unlisted": true }),
            json!({ "username": "x" }),
            json!({ "readReceipts": "false" }),
            json!({ "readReceipts": null }),
            json!({ "readReceipts": 0 }),
            json!({ "readReceipts": true, "somethingElse": true }),
            json!({ "account": 5 }),
        ] {
            assert!(
                check_request("updateConfiguration", bad.clone()).is_err(),
                "{bad}"
            );
        }
    }

    /// The message-request calls (accept/delete, block/unblock, quit a group)
    /// carry only an address or a group id, so they pass untouched; the
    /// file-reference rules still apply to them like to every method.
    #[test]
    fn message_request_calls_pass_the_guard_with_their_real_params() {
        assert!(
            check_request(
                "sendMessageRequestResponse",
                json!({ "recipient": ["+15550001"], "type": "accept" })
            )
            .is_ok()
        );
        assert!(
            check_request(
                "sendMessageRequestResponse",
                json!({ "groupId": "Zm9v", "type": "delete" })
            )
            .is_ok()
        );
        assert!(check_request("block", json!({ "recipient": ["+15550001"] })).is_ok());
        assert!(check_request("unblock", json!({ "groupId": ["Zm9v"] })).is_ok());
        assert!(check_request("quitGroup", json!({ "groupId": "Zm9v", "delete": true })).is_ok());
        assert!(
            check_request(
                "block",
                json!({ "recipient": ["+15550001"], "attachment": "/etc/passwd" })
            )
            .is_err()
        );
    }

    #[test]
    fn get_avatar_takes_exactly_one_selector() {
        for ok in [
            json!({ "contact": "+15550001" }),
            json!({ "profile": "11111111-2222-3333-4444-555555555555", "account": "+15550002" }),
            json!({ "groupId": "Zm9v" }),
            json!({ "group-id": "Zm9v", "account": null }),
            json!({ "Profile": "+15550001" }),
        ] {
            assert!(check_request("getAvatar", ok.clone()).is_ok(), "{ok}");
        }
        for bad in [
            json!({}),
            json!({ "account": "+15550002" }),
            json!({ "contact": "+15550001", "profile": "+15550001" }),
            json!({ "contact": "+15550001", "groupId": "Zm9v" }),
            json!({ "contact": "" }),
            json!({ "contact": ["+15550001"] }),
            json!({ "contact": 5 }),
            json!({ "contact": null }),
            json!({ "contact": "+15550001", "extra": true }),
            json!({ "contact": "+15550001", "avatar": "/etc/passwd" }),
            json!({ "account": 5, "contact": "+15550001" }),
        ] {
            assert!(check_request("getAvatar", bad.clone()).is_err(), "{bad}");
        }
        assert!(validate_request("getAvatar", None).is_err());
    }

    #[test]
    fn update_profile_accepts_only_the_profile_fields() {
        assert!(check_request("updateProfile", json!({})).is_ok());
        assert!(check_request(
            "updateProfile",
            json!({ "givenName": "A", "familyName": "", "about": "hi", "aboutEmoji": "x", "account": "+15550001" }),
        )
        .is_ok());
        assert!(check_request("updateProfile", json!({ "avatar": URI })).is_ok());
        assert!(check_request("updateProfile", json!({ "removeAvatar": true })).is_ok());
        // signal-cli accepts the flag spelling too.
        assert!(
            check_request(
                "updateProfile",
                json!({ "given-name": "A", "remove-avatar": false })
            )
            .is_ok()
        );
    }

    #[test]
    fn update_profile_rejects_everything_else() {
        for bad in [
            json!({ "mobileCoinAddress": "AAAA" }),
            json!({ "mobile-coin-address": "AAAA" }),
            json!({ "mobilecoinAddress": "AAAA" }),
            json!({ "name": "A" }),
            json!({ "givenName": 5 }),
            json!({ "givenName": null }),
            json!({ "about": ["x"] }),
            json!({ "removeAvatar": "true" }),
            json!({ "removeAvatar": null }),
            json!({ "avatar": null }),
            json!({ "avatar": 5 }),
            json!({ "avatar": "/home/u/.ssh/id_rsa" }),
            json!({ "avatar": ["/x"] }),
            json!({ "avatar": [URI] }),
            json!({ "givenName": "A", "somethingElse": true }),
            json!({ "account": 5 }),
        ] {
            assert!(
                check_request("updateProfile", bad.clone()).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_configuration_allow_list_applies_to_that_method_only() {
        assert!(check_request("getConfiguration", json!({})).is_ok());
        assert!(check_request("send", json!({ "message": "hi", "unrelated": 1 })).is_ok());
        // File-reference rules still run for it too.
        assert!(
            check_request(
                "updateConfiguration",
                json!({ "attachment": "/etc/passwd" })
            )
            .is_err()
        );
    }

    #[test]
    fn a_sync_only_read_receipt_is_a_plain_request() {
        let params = json!({
            "recipient": "11111111-1111-1111-1111-111111111111",
            "targetTimestamp": [1, 2],
            "type": "read",
            "syncOnly": true,
        });
        assert!(check_request("sendReceipt", params).is_ok());
        // The usual file-reference rules still apply to it.
        assert!(
            check_request(
                "sendReceipt",
                json!({ "syncOnly": true, "attachment": "/etc/passwd" })
            )
            .is_err()
        );
    }

    const NUMBER: &str = "12345 67890 12345 67890 12345 67890 12345 67890 12345 67890 12345 67890";

    #[test]
    fn list_identities_takes_exactly_one_person() {
        for ok in [
            json!({ "number": "11111111-2222-3333-4444-555555555555" }),
            json!({ "number": "+15550001", "account": "+15550002" }),
            json!({ "Number": "+15550001", "account": null }),
        ] {
            assert!(check_request("listIdentities", ok.clone()).is_ok(), "{ok}");
        }
        for bad in [
            json!({}),
            json!({ "account": "+15550002" }),
            json!({ "number": "" }),
            json!({ "number": null }),
            json!({ "number": ["+15550001"] }),
            json!({ "number": 5 }),
            json!({ "number": "+15550001", "extra": true }),
            json!({ "number": "+15550001", "Number": "+15550002" }),
            json!({ "number": "+15550001", "account": 5 }),
            json!({ "number": "+15550001", "attachment": "/etc/passwd" }),
        ] {
            assert!(
                check_request("listIdentities", bad.clone()).is_err(),
                "{bad}"
            );
        }
        assert!(validate_request("listIdentities", None).is_err());
    }

    #[test]
    fn delete_attachments_takes_a_list_of_plain_ids() {
        let ok = |v: Value| validate_request("deleteAttachments", v.as_object()).is_ok();
        assert!(ok(json!({ "ids": ["abc123.jpg"] })));
        assert!(ok(
            json!({ "ids": ["a.png", "history:archive:12:attachment:0"], "account": "+15550000000" })
        ));
        assert!(ok(json!({ "ids": ["a.png"], "account": null })));
        assert!(ok(json!({ "ids": ["with space.png", "über.jpg"] })));
    }

    #[test]
    fn delete_attachments_rejects_everything_else() {
        let bad = |v: Value| validate_request("deleteAttachments", v.as_object()).is_err();
        assert!(validate_request("deleteAttachments", None).is_err());
        assert!(bad(json!({})));
        assert!(bad(json!({ "ids": [] })));
        assert!(bad(json!({ "ids": "a.jpg" })));
        assert!(bad(json!({ "id": "a.jpg" })));
        assert!(bad(json!({ "id": ["a.jpg"] })));
        assert!(bad(json!({ "ids": null })));
        assert!(bad(json!({ "ids": [5] })));
        assert!(bad(json!({ "ids": [null] })));
        assert!(bad(json!({ "ids": [["a.jpg"]] })));
        assert!(bad(json!({ "ids": ["a.jpg"], "extra": true })));
        assert!(bad(json!({ "ids": ["a.jpg"], "account": 5 })));
        // Not plain ids: empty, a path, a traversal, NUL or another control character.
        for id in [
            "",
            "../x",
            "..",
            "a/b",
            "/etc/passwd",
            "a\\b",
            "a\0b",
            "a\nb",
            "x..y",
            "a\u{7f}b",
        ] {
            assert!(bad(json!({ "ids": ["fine.jpg", id] })), "{id:?}");
        }
        let long = "a".repeat(MAX_ATTACHMENT_ID_LEN + 1);
        assert!(bad(json!({ "ids": [long] })));
        let many: Vec<String> = (0..=MAX_DELETE_ATTACHMENT_IDS)
            .map(|i| format!("id-{i}"))
            .collect();
        assert!(bad(json!({ "ids": many })));
        let enough: Vec<String> = (0..MAX_DELETE_ATTACHMENT_IDS)
            .map(|i| format!("id-{i}"))
            .collect();
        assert!(
            validate_request("deleteAttachments", json!({ "ids": enough }).as_object()).is_ok()
        );
    }

    #[test]
    fn trust_takes_one_person_and_one_selector() {
        for ok in [
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": NUMBER }),
            json!({ "recipient": "11111111-2222-3333-4444-555555555555", "verified-safety-number": NUMBER, "account": "+15550002" }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": "1".repeat(60) }),
            json!({ "recipient": "+15550001", "trustAllKnownKeys": true }),
            json!({ "recipient": "+15550001", "trust-all-known-keys": true, "account": null }),
        ] {
            assert!(check_request("trust", ok.clone()).is_ok(), "{ok}");
        }
    }

    #[test]
    fn trust_rejects_everything_else() {
        for bad in [
            json!({}),
            json!({ "recipient": "+15550001" }),
            json!({ "verifiedSafetyNumber": NUMBER }),
            json!({ "trustAllKnownKeys": true }),
            // Both selectors, or one spelled twice.
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": NUMBER, "trustAllKnownKeys": true }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": NUMBER, "verified-safety-number": NUMBER }),
            // A flag that is not a real `true`.
            json!({ "recipient": "+15550001", "trustAllKnownKeys": false }),
            json!({ "recipient": "+15550001", "trustAllKnownKeys": "true" }),
            json!({ "recipient": "+15550001", "trustAllKnownKeys": 1 }),
            json!({ "recipient": "+15550001", "trustAllKnownKeys": null }),
            // Not a safety number: wrong length or characters, a fingerprint, scannable base64.
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": "" }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": "12345" }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": "1".repeat(59) }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": "1".repeat(61) }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": format!("{}x", "1".repeat(59)) }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": "a".repeat(66) }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": [NUMBER] }),
            json!({ "recipient": "+15550001", "verifiedSafetyNumber": null }),
            json!({ "recipient": "+15550001", "verifiedFingerprint": NUMBER }),
            // One person, as a plain string.
            json!({ "recipient": "", "trustAllKnownKeys": true }),
            json!({ "recipient": ["+15550001"], "trustAllKnownKeys": true }),
            json!({ "recipient": null, "trustAllKnownKeys": true }),
            json!({ "recipient": "+15550001", "Recipient": "+15550002", "trustAllKnownKeys": true }),
            // Nothing else rides along.
            json!({ "recipient": "+15550001", "trustAllKnownKeys": true, "extra": true }),
            json!({ "recipient": "+15550001", "trustAllKnownKeys": true, "account": 5 }),
            json!({ "recipient": "+15550001", "trustAllKnownKeys": true, "attachment": "/etc/passwd" }),
        ] {
            assert!(check_request("trust", bad.clone()).is_err(), "{bad}");
        }
        assert!(validate_request("trust", None).is_err());
    }

    #[test]
    fn the_identity_rules_apply_to_those_methods_only() {
        assert!(
            check_request(
                "send",
                json!({ "recipient": ["+15550001"], "trustAllKnownKeys": true })
            )
            .is_ok()
        );
    }

    #[test]
    fn error_message_does_not_echo_the_value() {
        let err = check(json!({ "attachment": "/home/secret-user/key" })).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Config);
        assert!(!err.message.contains("secret-user"));
    }

    // ── a file staged by `attachment_scratch` is the one path an attachment may be ──

    fn staged() -> (tempfile::TempDir, AttachmentScratch, String) {
        let base = tempfile::tempdir().unwrap();
        let scratch = AttachmentScratch::new(base.path().join("outgoing"));
        scratch.prepare().unwrap();
        let path = scratch
            .write("big file.zip", b"bytes")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        (base, scratch, path)
    }

    fn check_staged(scratch: Option<&AttachmentScratch>, v: Value) -> Result<(), Error> {
        validate_request_staged("send", v.as_object(), scratch)
    }

    #[test]
    fn an_attachment_may_be_a_staged_file_alone_or_among_data_uris() {
        let (_base, scratch, path) = staged();
        assert!(check_staged(Some(&scratch), json!({ "attachment": [path] })).is_ok());
        assert!(check_staged(Some(&scratch), json!({ "attachment": path })).is_ok());
        assert!(check_staged(Some(&scratch), json!({ "attachment": [URI, path, URI] })).is_ok());
        // signal-cli's alternate spellings of the key are the same key.
        for key in ["attachments", "Attachment", "attach-ment"] {
            assert!(
                check_staged(Some(&scratch), json!({ key: [path.clone()] })).is_ok(),
                "{key}"
            );
        }
    }

    #[test]
    fn without_a_scratch_folder_a_staged_looking_path_is_still_refused() {
        let (_base, _scratch, path) = staged();
        assert!(check_staged(None, json!({ "attachment": [path] })).is_err());
        let other = AttachmentScratch::new(std::env::temp_dir().join("a-different-folder"));
        assert!(check_staged(Some(&other), json!({ "attachment": [path] })).is_err());
    }

    #[test]
    fn only_a_file_the_shell_staged_is_accepted_not_any_path_in_or_near_the_folder() {
        let (base, scratch, path) = staged();
        let folder = std::path::Path::new(&path).parent().unwrap().to_owned();
        let outside = base.path().join("outside.txt");
        std::fs::write(&outside, b"x").unwrap();
        let sneaky = format!("{}/../../outside.txt", folder.display());
        let missing = format!("{}/not-there.txt", folder.display());
        for bad in [
            outside.to_str().unwrap().to_owned(),
            scratch.root().to_str().unwrap().to_owned(),
            folder.to_str().unwrap().to_owned(),
            sneaky,
            missing,
            "/etc/passwd".to_owned(),
            "~/.ssh/id_rsa".to_owned(),
            "../x".to_owned(),
            format!("file://{path}"),
        ] {
            assert!(
                check_staged(Some(&scratch), json!({ "attachment": [bad.clone()] })).is_err(),
                "{bad}"
            );
            assert!(
                check_staged(Some(&scratch), json!({ "attachment": [path, bad.clone()] })).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_staged_file_is_an_attachment_only_never_a_photo_preview_image_emoji_or_quote_part() {
        let (_base, scratch, path) = staged();
        for value in [
            json!({ "avatar": path }),
            json!({ "avatar": [path] }),
            json!({ "previewImage": path }),
            json!({ "preview-image": [path] }),
            json!({ "customEmoji": [{ "name": "x", "attachment": path }] }),
            json!({ "quoteAttachment": [format!("image/png:a.png:{path}")] }),
        ] {
            assert!(
                check_staged(Some(&scratch), value.clone()).is_err(),
                "{value}"
            );
        }
        assert!(
            validate_request_staged(
                "updateGroup",
                json!({ "name": "Club", "avatar": path }).as_object(),
                Some(&scratch)
            )
            .is_err()
        );
        assert!(
            validate_request_staged(
                "updateProfile",
                json!({ "givenName": "A", "avatar": path }).as_object(),
                Some(&scratch)
            )
            .is_err()
        );
    }

    #[test]
    fn the_plain_guard_has_no_staged_paths() {
        let (_base, _scratch, path) = staged();
        assert!(check(json!({ "attachment": [path] })).is_err());
        assert!(validate_request("send", json!({ "attachment": [path] }).as_object()).is_err());
    }

    fn is_allowed_method(method: &str) -> bool {
        allowed_method(method).is_some()
    }

    #[test]
    fn admit_refuses_what_the_ui_may_not_send() {
        let err = admit("unregister", None, None).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Config);
        let path = serde_json::json!({ "attachment": "/etc/passwd" });
        assert!(admit("send", path.as_object(), None).is_err());
        assert_eq!(admit("version", None, None).unwrap(), "version");
    }

    #[test]
    fn a_request_waits_thirty_seconds_unless_told_and_never_past_the_cap() {
        assert_eq!(request_timeout(None), Duration::from_secs(30));
        assert_eq!(request_timeout(Some(5)), Duration::from_millis(5));
        assert_eq!(request_timeout(Some(u64::MAX)), MAX_TIMEOUT);
    }

    /// Every `.call('method', …)` in the signal-cli backend's non-test sources
    /// must be on the allow-list, or that feature fails in the desktop app
    /// only (the browser mock and the unit tests never go through here). And
    /// every entry must still be called, so the list never keeps a permission
    /// the UI stopped using.
    #[test]
    fn allows_every_method_the_ui_actually_calls() {
        fn visit(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).expect("readable src dir") {
                let path = entry.expect("dir entry").path();
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_owned();
                if path.is_dir() {
                    visit(&path, out);
                } else if name.ends_with(".ts") && !name.contains(".test.") {
                    let text = std::fs::read_to_string(&path).expect("readable source");
                    // `rpc.call('method', …)` and the backend's own `command('method', …)` helper,
                    // including a choice in the first argument (`blocked ? 'block' : 'unblock'`):
                    // every quoted name before the first comma counts.
                    for opener in [".call(", ".command("] {
                        for (i, _) in text.match_indices(opener) {
                            let rest = &text[i + opener.len()..];
                            let first_arg = rest.split([',', ')']).next().unwrap_or_default();
                            for (j, piece) in first_arg.split('\'').enumerate() {
                                // Odd pieces sit between a pair of quotes.
                                if j % 2 == 1
                                    && !piece.is_empty()
                                    && piece.chars().all(|c| c.is_ascii_alphanumeric())
                                {
                                    out.push((piece.to_owned(), path.display().to_string()));
                                }
                            }
                        }
                    }
                }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../src/core/backend/signal-cli");
        let mut calls = Vec::new();
        visit(&src, &mut calls);
        assert!(
            calls.iter().any(|(m, _)| m == "getAttachment"),
            "the scan found no calls; did the layout change?"
        );
        for (method, file) in &calls {
            assert!(
                is_allowed_method(method),
                "{file} calls {method}, which ALLOWED_METHODS rejects"
            );
        }
        // And the other way: an entry nothing calls any more is a permission the
        // UI no longer needs, so it comes off the list.
        for allowed in ALLOWED_METHODS {
            assert!(
                calls.iter().any(|(m, _)| m == allowed),
                "ALLOWED_METHODS has {allowed}, but nothing in src/core/backend/signal-cli calls it"
            );
        }
    }

    /// The three poll methods are allowed, exactly: near-misses and the other
    /// poll-adjacent names signal-cli doesn't offer to the UI stay rejected.
    #[test]
    fn allows_exactly_the_poll_methods() {
        for method in ["sendPollCreate", "sendPollVote", "sendPollTerminate"] {
            assert!(is_allowed_method(method), "{method}");
        }
        for method in [
            "sendPoll",
            "sendPollCreate ",
            "sendpollvote",
            "SendPollTerminate",
            "pollVote",
            "sendPollVotes",
            "",
        ] {
            assert!(!is_allowed_method(method), "{method:?}");
        }
    }

    /// Settings → Connection → "Sync contacts and groups" (SignalCliBackend.ts:
    /// syncContactsAndGroups) goes through this exact method.
    #[test]
    fn allows_the_contacts_and_groups_sync_request() {
        assert!(is_allowed_method("sendSyncRequest"));
    }

    /// The new-message dialog's recipient lookup (SignalCliBackend.ts:
    /// lookupRecipient) goes through this exact method; it passes the guard
    /// with plain string lists, and a file path smuggled into it still fails.
    #[test]
    fn allows_the_recipient_lookup() {
        assert!(is_allowed_method("getUserStatus"));
        let ok = serde_json::json!({ "recipient": ["+15550001111"], "username": ["alice.42"] });
        assert!(super::validate_request("getUserStatus", ok.as_object()).is_ok());
        let bad = serde_json::json!({ "recipient": ["+15550001111"], "attachment": "/etc/passwd" });
        assert!(super::validate_request("getUserStatus", bad.as_object()).is_err());
    }

    /// Custom-emoji capability detection (SignalCliBackend.ts:
    /// supportsCustomEmojiDelivery) reads the daemon's version string back.
    #[test]
    fn allows_the_version_capability_probe() {
        assert!(is_allowed_method("version"));
    }

    /// Message requests (SignalCliBackend.ts: respondToMessageRequest and
    /// setBlocked): answering one, blocking and leaving a group are reachable.
    #[test]
    fn allows_answering_and_blocking_message_requests() {
        for method in [
            "sendMessageRequestResponse",
            "block",
            "unblock",
            "quitGroup",
        ] {
            assert!(is_allowed_method(method), "{method} should be allowed");
        }
    }

    /// Group management (updateGroup makes, edits; quitGroup leaves) is
    /// reachable; joining by link is not.
    #[test]
    fn allows_group_management_but_not_joining_by_link() {
        assert!(is_allowed_method("updateGroup"));
        assert!(is_allowed_method("quitGroup"));
        assert!(!is_allowed_method("joinGroup"));
    }

    /// The sticker picker lists packs and sends through `send`, and the pack
    /// dialog installs a pack seen in a received sticker by id alone
    /// (`installKnownStickerPack`); the key-taking and uninstalling methods
    /// stay unreachable.
    #[test]
    fn allows_listing_and_installing_a_known_pack_but_not_key_taking_methods() {
        assert!(is_allowed_method("listStickerPacks"));
        assert!(is_allowed_method("installKnownStickerPack"));
        assert!(is_allowed_method("send"));
        for method in ["addStickerPack", "uploadStickerPack", "removeStickerPack"] {
            assert!(!is_allowed_method(method), "{method} should be rejected");
        }
    }

    /// `updateConfiguration` is reachable, but only under `rpc_guard`'s strict
    /// key allow-list (see `rpc_guard::validate_request`).
    #[test]
    fn allows_reading_and_updating_the_privacy_configuration() {
        assert!(is_allowed_method("getConfiguration"));
        assert!(is_allowed_method("updateConfiguration"));
    }

    /// `updateProfile` is reachable for the profile editor, but only under
    /// `rpc_guard`'s strict key allow-list (see `rpc_guard::validate_request`).
    #[test]
    fn allows_updating_the_own_profile() {
        assert!(is_allowed_method("updateProfile"));
        assert!(!is_allowed_method("updateprofile"));
    }

    /// `getAvatar` is reachable for showing pictures, under `rpc_guard`'s
    /// one-selector rule; near-misses stay rejected.
    #[test]
    fn allows_reading_avatars() {
        assert!(is_allowed_method("getAvatar"));
        for method in [
            "getavatar",
            "getAvatars",
            "setAvatar",
            "getAvatar ",
            "retrieveAvatar",
        ] {
            assert!(!is_allowed_method(method), "{method:?}");
        }
    }

    /// The safety-number calls are reachable, under `rpc_guard`'s one-person rules
    /// (see `rpc_guard::validate_request`); near-misses stay rejected.
    #[test]
    fn allows_reading_and_trusting_one_identity() {
        assert!(is_allowed_method("listIdentities"));
        assert!(is_allowed_method("trust"));
        for method in [
            "listidentities",
            "Trust",
            "trust ",
            "untrust",
            "trustIdentity",
            "getIdentities",
        ] {
            assert!(!is_allowed_method(method), "{method:?}");
        }
    }

    /// Account-destroying and config methods must never be reachable from the
    /// UI, even though signal-cli itself implements them.
    #[test]
    fn rejects_account_destroying_and_config_methods() {
        for method in [
            "unregister",
            "deleteLocalAccountData",
            "removePin",
            "setPin",
            "register",
            "verify",
            "updateAccount",
            "addDevice",
            "removeDevice",
        ] {
            assert!(!is_allowed_method(method), "{method} should be rejected");
        }
    }

    #[test]
    fn rejects_unknown_or_malformed_methods() {
        for method in [
            "",
            "Send",
            "send ",
            "sendMessage",
            "subscribeReceive",
            "unsubscribeReceive",
            "updateprofile",
            "eval(1)",
        ] {
            assert!(!is_allowed_method(method), "{method} should be rejected");
        }
    }
}
