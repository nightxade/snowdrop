//! Errors the UI can act on: the `kind` maps onto the adapter's
//! `SignalCliError` kinds (the oracle: src/platform/tauri/TauriTransport.ts).

use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorKind {
    /// signal-cli isn't running (crashed, restarting, external daemon down).
    Unreachable,
    Timeout,
    /// No signal-cli program could be found.
    NotInstalled,
    /// A setting failed validation (path, account, daemon URL).
    Config,
    /// signal-cli answered with something that isn't JSON-RPC.
    InvalidResponse,
    /// The caller cancelled an in-progress operation (e.g. the signal-cli download).
    Cancelled,
    /// A request was cancelled by its caller (`signal_cli_cancel`) before it was answered.
    Aborted,
    /// No OS keyring service is reachable (no Secret Service on the bus, no
    /// backend at all) or it didn't answer within the timeout.
    KeyringUnavailable,
    /// The keyring is reachable but locked, refused access, or a prompt was dismissed.
    KeyringLocked,
    /// The keyring answered, but its stored value isn't a well-formed slot secret.
    KeyringCorrupt,
    /// The keyring slot in `keys.json` expects a secret, but the OS keyring
    /// has none (e.g. it was wiped, or a fresh keyring provider took over).
    /// Distinct from `KeyringCorrupt` (a secret exists but is malformed) and
    /// from `KeyringLocked`/`KeyringUnavailable` (the service itself).
    KeyringSecretMissing,
    /// A passphrase, recovery code or keyring secret didn't unwrap the DEK:
    /// wrong secret, or (for a keyring/recovery/passphrase mismatch) a
    /// tampered or swapped slot. Never distinguishes which, on purpose.
    AuthFailed,
    /// `keys.json` has no slot of the requested type.
    SlotMissing,
    /// Removing a recovery or passphrase slot would leave `keys.json` with
    /// zero slots at all — no keyring, recovery or passphrase left to ever
    /// unlock it again. Refused before anything is written
    /// (docs/agents/ENCRYPTION.md, "Key hierarchy").
    LastUnlockMethod,
    /// `keys.json` doesn't parse, or its format version/fields aren't ones
    /// this build understands.
    KeysFileCorrupt,
    /// A recovery code's checksum didn't match before any KDF ran: almost
    /// always a typo, not a wrong-but-well-formed code.
    RecoveryCodeTypo,
    /// Neither `manifest` nor `manifest.prev` could be decrypted and parsed.
    /// Distinct from [`ErrorKind::VaultBlobCorrupt`]: the manifest itself
    /// (both generations of it) is unreadable, so nothing is deleted and the
    /// vault is left exactly as found (docs/agents/ENCRYPTION.md, "signal-cli vault").
    VaultCorrupt,
    /// A manifest decrypted fine, but a blob it names didn't: wrong AAD
    /// (tampered bytes, or one blob's ciphertext swapped onto another's
    /// path), or the file is simply missing.
    VaultBlobCorrupt,
    /// No RAM-backed directory is available for the signal-cli runtime dir
    /// (docs/agents/ENCRYPTION.md, "signal-cli vault"): `XDG_RUNTIME_DIR` isn't set,
    /// isn't owned by this user, isn't mode `0700`, isn't tmpfs/ramfs, or
    /// this platform has no equivalent yet. Snowdrop never falls back to a
    /// disk path for signal-cli's plaintext keys.
    NoRamDir,
    /// `snowdrop.lock` is already held by another process: another Snowdrop
    /// instance is running.
    AlreadyRunning,
    /// `signal_cli_connect` while storage is `Locked` or `NeedsSetup`: the
    /// signal-cli vault can't be restored or created yet
    /// (docs/agents/ENCRYPTION.md, "signal-cli vault"). The UI should route to the
    /// unlock or setup screen rather than retry.
    StorageLocked,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
}

/// What the UI receives. The one place an error leaves Rust: the message goes
/// through `redact::redact_home_dir`, so an OS error that names a path under
/// the user's home directory doesn't carry the username into the UI.
/// (`message` itself stays as is, for the log, which redacts on its own.)
impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("Error", 2)?;
        state.serialize_field("kind", &self.kind)?;
        state.serialize_field("message", &crate::redact::redact_home_dir(&self.message))?;
        state.end()
    }
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's real home directory, if it's one that can be redacted.
    fn home() -> Option<String> {
        std::env::var("HOME")
            .ok()
            .map(|h| h.trim_end_matches('/').to_string())
            .filter(|h| h.len() > 1)
    }

    #[test]
    fn the_home_directory_never_crosses_ipc_in_an_error_message() {
        let Some(home) = home() else { return };
        let error = Error::new(
            ErrorKind::Internal,
            format!("{home}/.local/share/x/.keys.json.1.tmp: Permission denied"),
        );
        let json = serde_json::to_value(&error).unwrap();
        assert_eq!(json["kind"], "internal");
        assert_eq!(
            json["message"],
            "~/.local/share/x/.keys.json.1.tmp: Permission denied"
        );
        // Only the serialized form is rewritten; the log still gets the real text to redact itself.
        assert!(error.message.starts_with(&home));
    }

    #[test]
    fn errors_without_a_home_path_serialize_unchanged() {
        let error = Error::new(ErrorKind::Config, "Not a valid account: +15550001");
        let json = serde_json::to_value(&error).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "kind": "config", "message": "Not a valid account: +15550001" })
        );
    }
}
