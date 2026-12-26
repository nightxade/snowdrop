//! JSON-RPC calls over a [`Transport`]: the account, the deadline, the reply's shape, and what a
//! failure says about whether the request may have been carried out.

use std::time::Duration;

use serde_json::Value;
use snowdrop_core::backend::{FailureReason, RecipientFailure};
use snowdrop_core::error::{Error, ErrorKind, Outcome, Source};
use snowdrop_core::{Result, Runtime};

use crate::errors::{Circumstances, RpcError, signal_error};
use crate::params::{Params, enrich_send_error};
use crate::transport::Transport;

pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);

/// One call. `mutating` ones change something (a send, linking): once handed over, every failure
/// but an error reply says they may have happened.
pub(crate) struct Call<'a> {
    pub method: &'a str,
    pub params: Params,
    pub timeout: Duration,
    pub mutating: bool,
}

impl<'a> Call<'a> {
    pub fn new(method: &'a str, params: Params) -> Self {
        Self {
            method,
            params,
            timeout: TIMEOUT,
            mutating: false,
        }
    }

    pub fn within(mut self, seconds: u64) -> Self {
        self.timeout = Duration::from_secs(seconds);
        self
    }

    pub fn mutating(mut self) -> Self {
        self.mutating = true;
        self
    }
}

fn unread(error: Error, mutating: bool) -> Error {
    let answered = matches!(error.kind, ErrorKind::InvalidResponse | ErrorKind::Protocol);
    if mutating && answered {
        error.outcome(Outcome::MaybeSent)
    } else {
        error
    }
}

/// A reply that is not what the method answers with.
pub(crate) fn invalid_response(method: &str, mutating: bool) -> Error {
    let about = Circumstances {
        request_sent: mutating,
        ..Circumstances::default()
    };
    signal_error(
        ErrorKind::InvalidResponse,
        format!("{method}: unexpected result"),
        about,
    )
}

fn without_reply(error: Error) -> Box<RpcError> {
    Box::new(RpcError {
        error,
        code: 0,
        data: None,
        failures: Vec::<RecipientFailure>::new(),
        retry_after_secs: None,
    })
}

fn result_of(method: &str, mut reply: Value) -> Result<Value, Box<RpcError>> {
    let protocol = |what: &str| {
        let detail = format!("{method}: {what}");
        without_reply(signal_error(
            ErrorKind::Protocol,
            detail,
            Circumstances::default(),
        ))
    };
    let Some(object) = reply.as_object_mut() else {
        return Err(protocol("malformed reply from transport"));
    };
    if let Some(error) = object.get("error").filter(|e| !e.is_null()) {
        let code = error.get("code").and_then(Value::as_i64);
        let message = error.get("message").and_then(Value::as_str);
        return Err(match (code, message) {
            (Some(code), Some(message)) => Box::new(RpcError::from_reply(
                code,
                message,
                error.get("data").cloned(),
            )),
            _ => protocol("malformed error in transport reply"),
        });
    }
    object
        .remove("result")
        .ok_or_else(|| protocol("transport reply has neither a result nor an error"))
}

/// The whole of a failure, for who reads more than the error.
pub(crate) async fn call_detailed(
    runtime: &Runtime,
    transport: &dyn Transport,
    account: Option<&str>,
    call: Call<'_>,
) -> Result<Value, Box<RpcError>> {
    let Call {
        method,
        mut params,
        timeout,
        mutating,
    } = call;
    if let Some(account) = account {
        params.insert("account".to_owned(), Value::from(account));
    }
    let params = (!params.is_empty()).then_some(params);
    let request = transport.request(method, params, timeout);
    let reply = match runtime.timeout(timeout, request).await {
        Some(Ok(reply)) => result_of(method, reply),
        Some(Err(mut error)) => {
            error.from = Some(Source::SignalCli);
            Err(without_reply(error))
        }
        None => Err(without_reply(signal_error(
            ErrorKind::Timeout,
            format!(
                "signal-cli did not answer within {} ms",
                timeout.as_millis()
            ),
            Circumstances::default(),
        ))),
    };
    reply.map_err(|mut failed| {
        failed.error = unread(failed.error, mutating);
        failed
    })
}

pub(crate) async fn call(
    runtime: &Runtime,
    transport: &dyn Transport,
    account: Option<&str>,
    what: Call<'_>,
) -> Result<Value> {
    call_detailed(runtime, transport, account, what)
        .await
        .map_err(|failed| failed.error)
}

/// The error of a send, saying whose changed safety number stopped it.
#[allow(clippy::boxed_local, reason = "used where the box is what is at hand")]
pub(crate) fn send_error(failed: Box<RpcError>) -> Error {
    let RpcError {
        mut error,
        failures,
        ..
    } = enrich_send_error(*failed);
    for failure in failures {
        if failure.reason == FailureReason::UntrustedIdentity
            && !error.untrusted.contains(&failure.recipient)
        {
            error.untrusted.push(failure.recipient);
        }
    }
    error
}
