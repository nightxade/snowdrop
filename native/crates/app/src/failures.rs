//! The words for what went wrong. The same failure reads the same way everywhere, and never as
//! what a program wrote about it.

use snowdrop_core::error::{Error, ErrorKind, Outcome, Source};

/// For a failure there is nothing better to say about.
pub const FALLBACK: &str = "Snowdrop couldn't complete that.";

const MAYBE_SENT: &str = "That didn't answer in time, so it may have been sent. Check the conversation before sending again.";
const CHECKSUM: &str = "The download didn't match what Snowdrop expected (a checksum mismatch). Try again — if it keeps happening, your network may be altering the download.";
const HOST_HEADER: &str = "The connection was rejected (a proxy or Host header problem). Use the dev proxy or a localhost address.";
const REMOVED: &str =
    "Signal no longer accepts this computer. It may have been removed from your linked devices.";

/// What there is to say about a kind of failure.
enum Words {
    /// The detail was written to be read. These stand in when there is none.
    Own(&'static str),
    Fixed(&'static str),
    None,
}

/// About the connection to signal-cli, or its download. The detail only chooses between two ways
/// to say it, and is never part of them where it could hold anything.
pub fn of_connection(error: &Error) -> String {
    match words(error) {
        Words::Own(stand_in) if error.detail.is_empty() => stand_in.to_owned(),
        Words::Own(_) => error.detail.clone(),
        Words::Fixed(words) => words.to_owned(),
        Words::None => FALLBACK.to_owned(),
    }
}

/// About anything else that was asked for: `fallback` is for a failure that says nothing itself.
pub fn of_call(error: &Error, fallback: &str) -> String {
    // The words for these are for all that can be behind them, or are about signal-cli. The
    // failure itself says more.
    let says_more = matches!(
        error.kind,
        ErrorKind::Internal
            | ErrorKind::User
            | ErrorKind::Io
            | ErrorKind::InvalidParams
            | ErrorKind::Http
            | ErrorKind::SendFailed
    );
    let about_signal_cli = matches!(
        error.kind,
        ErrorKind::InvalidResponse
            | ErrorKind::Protocol
            | ErrorKind::MethodNotFound
            | ErrorKind::AccountUnavailable
    );
    let is_from_it = error.from == Some(Source::SignalCli);
    let has_words = !matches!(words(error), Words::None);
    if has_words && !says_more && (is_from_it || !about_signal_cli) {
        of_connection(error)
    } else if error.detail.is_empty() {
        fallback.to_owned()
    } else {
        error.detail.clone()
    }
}

/// About something that was to go out. One that may have done so must not read as "try again":
/// that would send it twice.
pub fn of_sending(error: &Error, fallback: &str) -> String {
    if error.outcome == Outcome::MaybeSent {
        MAYBE_SENT.to_owned()
    } else {
        of_call(error, fallback)
    }
}

fn words(error: &Error) -> Words {
    use ErrorKind as Kind;
    let mentions = |what: &str| error.detail.to_lowercase().contains(what);
    Words::Fixed(match error.kind {
        Kind::NoAccount => return Words::Own("No Signal account is linked yet."),
        Kind::AccountRequired => {
            return Words::Own("This signal-cli needs an account number to use.");
        }
        Kind::NotInstalled => return Words::Own("Snowdrop couldn't find signal-cli."),
        Kind::Config if mentions("checksum") => CHECKSUM,
        Kind::Config => return Words::Own("That connection setting isn't valid."),
        Kind::Aborted => return Words::Own("Cancelled."),
        Kind::Cancelled => return Words::Own("Download cancelled."),

        Kind::Unreachable => {
            "Couldn't connect. Check your network, and that the other side is running, then try again."
        }
        Kind::ConnectionLost => "The connection was lost.",
        Kind::Timeout => "That didn't answer in time. Try again.",
        Kind::Http if mentions("host header") => HOST_HEADER,
        Kind::Http => "The connection was refused.",
        Kind::InvalidResponse => "Something answered, but it wasn't signal-cli.",
        Kind::AccountUnavailable => {
            "signal-cli couldn't load your account this time. Reconnecting…"
        }
        Kind::AccountRefused => "Signal no longer accepts this computer.",
        Kind::WrongAccount => {
            "That phone is on a different Signal account. Nothing from it was kept. Remove this computer from that phone’s linked devices."
        }
        Kind::Protocol => "signal-cli sent something Snowdrop couldn't understand.",
        Kind::User | Kind::InvalidParams => "signal-cli rejected that request.",
        Kind::Unregistered if is_about_the_account(&error.detail) => REMOVED,
        Kind::Unregistered => "That person isn't on Signal.",
        Kind::Io => "signal-cli had a problem reading or writing data.",
        Kind::UntrustedIdentity => {
            "The recipient's safety number changed. Verify it before sending again."
        }
        Kind::RateLimited => "Signal is rate-limiting this account. Try again shortly.",
        Kind::CaptchaRejected => "That captcha was rejected.",
        Kind::MethodNotFound => "This signal-cli is too old for that.",
        Kind::Unsupported => "This connection can't do that.",
        Kind::Internal if mentions("no space") => "Couldn't save signal-cli: the disk may be full.",
        Kind::Internal => "signal-cli ran into an internal problem.",
        Kind::SendFailed => "That message didn't reach everyone.",

        Kind::KeyringUnavailable => "No keyring service is available on this system.",
        Kind::KeyringLocked => "The keyring is locked. Unlock it and try again.",
        Kind::KeyringCorrupt => "The keyring entry Snowdrop stored isn't valid.",
        Kind::KeyringSecretMissing => {
            "The keyring doesn't have Snowdrop's key. This happens after switching keyrings."
        }
        Kind::StorageLocked => "Local storage is locked. Unlock it to connect.",
        Kind::AuthFailed => "That didn't match.",
        Kind::SlotMissing => "That unlock method isn't set up.",
        Kind::LastUnlockMethod => {
            "That's the only way left to unlock Snowdrop. Set up another method first."
        }
        Kind::KeysFileCorrupt => "Snowdrop's key file isn't valid.",
        Kind::RecoveryCodeTypo => "That recovery key has a typo — check it against what you saved.",
        Kind::VaultCorrupt => "Snowdrop's local data is unreadable.",
        Kind::VaultBlobCorrupt => "A piece of local data is unreadable.",
        Kind::NoRamDir => "No RAM-backed storage is available on this computer.",
        Kind::AlreadyRunning => "Snowdrop is already open.",
        Kind::TooLarge | Kind::Unknown => return Words::None,
    })
}

/// signal-cli and snowdrop-daemon write "User … is not registered" when Signal refuses this
/// account, and "The user …" about someone else.
fn is_about_the_account(detail: &str) -> bool {
    detail.match_indices("User ").any(|(at, start)| {
        let is_inside_a_word =
            detail[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let rest = &detail[at + start.len()..];
        let who = rest.find(char::is_whitespace).unwrap_or(rest.len());
        !is_inside_a_word && who > 0 && rest[who..].starts_with(" is not registered")
    })
}
