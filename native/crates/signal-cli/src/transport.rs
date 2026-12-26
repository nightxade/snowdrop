//! What the backend needs of whoever reaches signal-cli: the only seam to the outside.
//!
//! An implementation brings signal-cli up, carries requests, delivers the event stream (retrying
//! it by itself) and holds files that are on their way out.

use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use snowdrop_core::{Error, Result};

use crate::params::Params;

/// One notification of the event stream.
#[derive(Clone, PartialEq)]
pub struct TransportEvent {
    /// `receive`, `receiveCaughtUp`, ...
    pub kind: String,
    /// The notification's parameters, as text or as JSON.
    pub data: Value,
    /// Where the stream stands after it; empty where it keeps no place.
    pub cursor: String,
}

/// Never the data: it holds messages.
impl fmt::Debug for TransportEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TransportEvent({})", self.kind)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamState {
    Connecting {
        attempt: u32,
    },
    Open,
    Waiting {
        attempt: u32,
    },
    /// Given up: only a new subscription goes on.
    Failed(Error),
    Closed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    Event(TransportEvent),
    State(StreamState),
}

/// Told everything the stream brings, in its order. It does not block.
pub type Sink = Rc<dyn Fn(Incoming)>;

/// A running subscription. Dropping it unsubscribes, which may happen from inside the sink.
pub trait Stream {
    /// Skips the wait before the next try.
    fn reconnect_now(&self);
}

/// Linking a refused account again, where the transport runs the signal-cli that holds it.
#[async_trait(?Send)]
pub trait Relink {
    /// Whether the server no longer takes this account.
    async fn refused(&self, account: &str) -> Result<bool>;
    async fn begin(&self, account: &str) -> Result<()>;
    /// `false`: the phone was on another account, and nothing was kept.
    async fn complete(&self) -> Result<bool>;
    async fn cancel(&self) -> Result<()>;
}

/// Every future gives up on its work when it is dropped.
#[async_trait(?Send)]
pub trait Transport {
    /// Brings signal-cli up.
    async fn check(&self) -> Result<()>;

    /// Starts signal-cli anew, where the transport runs it.
    async fn restart(&self) -> Result<()> {
        Ok(())
    }

    fn relink(&self) -> Option<&dyn Relink> {
        None
    }

    /// Whether the stream carries notifications besides received messages.
    fn delivers_notifications(&self) -> bool {
        true
    }

    /// One JSON-RPC call; the answer is the whole reply, with its `result` or `error`.
    async fn request(
        &self,
        method: &str,
        params: Option<Params>,
        timeout: Duration,
    ) -> Result<Value>;

    /// Delivers the events of `account` (`None`: the daemon's only one) after `resume_from`
    /// (empty: all that are held).
    fn subscribe(
        &self,
        account: Option<String>,
        resume_from: String,
        sink: Sink,
    ) -> Box<dyn Stream>;

    /// Everything up to `cursor` is stored.
    fn acknowledge(&self, cursor: &str);

    /// Names what cursors belong to, so that another transport's are not handed to this one.
    fn resume_scope(&self) -> String;

    /// The content of a file the user picked.
    async fn read(&self, path: &Path) -> Result<Vec<u8>>;

    /// Puts a file where signal-cli can read it, and gives that path.
    async fn stage(&self, _bytes: &[u8], _file_name: &str) -> Result<String> {
        Err(Error::unsupported("stage"))
    }

    /// Removes a staged file. Called from a drop, so it only starts the work.
    fn unstage(&self, _path: &str) {}
}
