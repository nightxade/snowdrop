//! The keys under which the adapter keeps its few things per account, in one place so that signing
//! out finds them all.

/// Every resume cursor's key starts so; the account is its last dot-separated part.
pub const CURSOR_KEY_PREFIX: &str = "snowdrop.signal-cli.cursor.";

/// The list of [`crate::peers::DirectPeers`].
pub fn peers_storage_key(account: &str) -> String {
    format!("snowdrop.signal-cli.peers.{account}")
}

/// The groups this device left: signal-cli keeps them but lists them as not joined.
pub fn left_groups_storage_key(account: &str) -> String {
    format!("snowdrop.signal-cli.left-groups.{account}")
}

/// Cursors are per kind of transport: an SSE id means nothing to another.
pub fn cursor_storage_key(resume_scope: &str, account: &str) -> String {
    format!("{CURSOR_KEY_PREFIX}{resume_scope}.{account}")
}

/// The name of the account whose data was brought over from the app before, until the first
/// connection. That app may have known it by its phone number.
pub const BROUGHT_OVER_KEY: &str = "snowdrop.signal-cli.brought-over";
