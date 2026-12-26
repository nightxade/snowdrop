//! signal-cli's failures as [`snowdrop_core::Error`], so that a program can tell "daemon not
//! running" from "rate limited" from "not on Signal" without reading messages.

use std::fmt;

use serde_json::Value;
use snowdrop_core::backend::RecipientFailure;
use snowdrop_core::error::{Error, ErrorKind, Outcome, Source};

/// What is known about a failed call besides its kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Circumstances {
    /// The HTTP status, when that is what failed.
    pub status: Option<u16>,
    /// The request reached the daemon and was answered, so what it asked for may have happened.
    /// A failed connection can't say, so it never sets this.
    pub request_sent: bool,
    /// Instead of what the kind and `request_sent` say: an abort before anything left.
    pub outcome: Option<Outcome>,
}

/// Worth retrying without being asked.
fn is_transient(kind: ErrorKind, status: Option<u16>) -> bool {
    matches!(
        kind,
        ErrorKind::Unreachable | ErrorKind::Timeout | ErrorKind::Io | ErrorKind::AccountUnavailable
    ) || (kind == ErrorKind::Http && status.is_some_and(|s| s >= 500))
}

/// A timeout, or a request written and then not answered properly, may have been carried out; a
/// failed connection or an aborted call can't say; anything else was answered with a refusal.
fn outcome_of(kind: ErrorKind, request_sent: bool) -> Outcome {
    if kind == ErrorKind::Timeout || request_sent {
        Outcome::MaybeSent
    } else if matches!(kind, ErrorKind::Unreachable | ErrorKind::Aborted) {
        Outcome::Unknown
    } else {
        Outcome::NotSent
    }
}

pub fn signal_error(kind: ErrorKind, detail: impl Into<String>, about: Circumstances) -> Error {
    let outcome = about
        .outcome
        .unwrap_or_else(|| outcome_of(kind, about.request_sent));
    let mut error = Error::new(kind, detail)
        .outcome(outcome)
        .with_source(Source::SignalCli);
    error.transient = is_transient(kind, about.status);
    error
}

/// A failure of a kind alone, with nothing sent.
pub(crate) fn failure(kind: ErrorKind, detail: impl Into<String>) -> Error {
    signal_error(kind, detail, Circumstances::default())
}

/// The kind of a JSON-RPC error (`SignalJsonRpcCommandHandler`).
pub fn kind_for_rpc_code(code: i64, message: &str) -> ErrorKind {
    match code {
        -1 if message.to_ascii_lowercase().contains("not registered") => ErrorKind::Unregistered,
        -1 => ErrorKind::User,
        -3 => ErrorKind::Io,
        -4 => ErrorKind::UntrustedIdentity,
        -5 => ErrorKind::RateLimited,
        -6 => ErrorKind::CaptchaRejected,
        -32600 | -32602 => ErrorKind::InvalidParams,
        -32601 => ErrorKind::MethodNotFound,
        _ => ErrorKind::Internal,
    }
}

/// The kind's written name, as in `rate-limited`.
pub fn kind_name(kind: ErrorKind) -> String {
    match serde_json::to_value(kind) {
        Ok(Value::String(name)) => name,
        _ => String::new(),
    }
}

/// An error reply to a call, with what [`Error`] has no place for.
#[derive(Clone, PartialEq)]
pub struct RpcError {
    pub error: Error,
    pub code: i64,
    /// Can name people: never logged.
    pub data: Option<Value>,
    /// Who a send that reached nobody missed, and why.
    pub failures: Vec<RecipientFailure>,
    pub retry_after_secs: Option<u64>,
}

impl RpcError {
    pub fn from_reply(code: i64, message: &str, data: Option<Value>) -> Self {
        Self {
            error: failure(kind_for_rpc_code(code, message), message),
            code,
            data: data.filter(|d| !d.is_null()),
            failures: Vec::new(),
            retry_after_secs: None,
        }
    }
}

impl fmt::Debug for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RpcError")
            .field("error", &self.error)
            .field("code", &self.code)
            .finish_non_exhaustive()
    }
}
