//! One error for the whole app.

use std::fmt;

use serde::{Deserialize, Serialize};
use snowdrop_domain::ContactId;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why something failed, as a program can tell. The interface has the words for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorKind {
    // Transport and setup
    Unreachable,
    /// The connection to signal-cli was up, and the event stream gave up on it.
    ConnectionLost,
    Timeout,
    Http,
    NotInstalled,
    Config,
    InvalidResponse,
    Protocol,
    NoAccount,
    AccountUnavailable,
    AccountRequired,
    AccountRefused,
    WrongAccount,
    Aborted,
    Cancelled,
    TooLarge,
    // signal-cli's own error codes
    User,
    Unregistered,
    Io,
    UntrustedIdentity,
    RateLimited,
    CaptchaRejected,
    InvalidParams,
    MethodNotFound,
    Unsupported,
    Internal,
    SendFailed,
    // Local storage and the keyring
    KeyringUnavailable,
    KeyringLocked,
    KeyringCorrupt,
    KeyringSecretMissing,
    AuthFailed,
    SlotMissing,
    LastUnlockMethod,
    KeysFileCorrupt,
    RecoveryCodeTypo,
    VaultCorrupt,
    VaultBlobCorrupt,
    NoRamDir,
    AlreadyRunning,
    StorageLocked,
    Unknown,
}

/// Whether what the failed call asked for may have happened anyway.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    NotSent,
    /// The request left and its answer was lost or late: a message may still be delivered.
    MaybeSent,
    Unknown,
}

/// Where a failure came from, when the words for its kind depend on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    SignalCli,
}

/// A failure. `detail` can hold identifiers or message data, so neither `Display` nor `Debug`
/// writes it: only the interface's "details" disclosure reads it.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.kind_name())]
pub struct Error {
    pub kind: ErrorKind,
    pub detail: String,
    /// Worth trying again without being asked.
    pub transient: bool,
    pub outcome: Outcome,
    pub from: Option<Source>,
    /// Whose changed safety number stopped a send, if that is why.
    pub untrusted: Vec<ContactId>,
}

impl Error {
    pub fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            transient: false,
            outcome: if kind == ErrorKind::Timeout {
                Outcome::MaybeSent
            } else {
                Outcome::Unknown
            },
            from: None,
            untrusted: Vec::new(),
        }
    }

    /// Refused here, before anything went out. `why` is said to the user as it is.
    pub fn refused(why: impl Into<String>) -> Self {
        Self::new(ErrorKind::User, why).outcome(Outcome::NotSent)
    }

    /// A call this backend does not have. Nothing was tried.
    pub fn unsupported(call: &str) -> Self {
        Self::new(
            ErrorKind::Unsupported,
            format!("{call} is not supported by this connection"),
        )
        .outcome(Outcome::NotSent)
    }

    #[must_use]
    pub fn transient(mut self) -> Self {
        self.transient = true;
        self
    }

    #[must_use]
    pub fn outcome(mut self, outcome: Outcome) -> Self {
        self.outcome = outcome;
        self
    }

    #[must_use]
    pub fn with_source(mut self, source: Source) -> Self {
        self.from = Some(source);
        self
    }

    fn kind_name(&self) -> String {
        format!("{:?}", self.kind)
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Error")
            .field("kind", &self.kind)
            .field("transient", &self.transient)
            .field("outcome", &self.outcome)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_never_writes_its_detail() {
        let error = Error::new(ErrorKind::SendFailed, "to +15550100: hello");
        for written in [format!("{error}"), format!("{error:?}")] {
            assert!(written.contains("SendFailed"), "{written}");
            assert!(
                !written.contains("555") && !written.contains("hello"),
                "{written}"
            );
        }
    }

    #[test]
    fn a_timeout_may_have_gone_out_and_an_unsupported_call_did_not() {
        assert_eq!(
            Error::new(ErrorKind::Timeout, "").outcome,
            Outcome::MaybeSent
        );
        assert_eq!(Error::new(ErrorKind::Io, "").outcome, Outcome::Unknown);
        assert_eq!(Error::unsupported("pin").outcome, Outcome::NotSent);
    }
}
