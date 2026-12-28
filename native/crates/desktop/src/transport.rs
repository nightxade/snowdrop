//! signal-cli as the shell runs it, or proxies it, for the backend.

use std::fmt;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures_channel::mpsc;
use futures_util::StreamExt;
use serde_json::Value;
use snowdrop_core::error::ErrorKind;
use snowdrop_core::stores::settings::{DaemonMode, DesktopConnection};
use snowdrop_core::{Error, Result, Runtime};
use snowdrop_shell::attachment_scratch::AttachmentScratch;
use snowdrop_shell::config::ConnectConfig;
use snowdrop_shell::error::Error as ShellError;
use snowdrop_shell::service::Service;
use snowdrop_signal_cli::errors::{Circumstances, signal_error};
use snowdrop_signal_cli::params::Params;
use snowdrop_signal_cli::transport::{Relink, Sink, Stream, StreamState, Transport};

use crate::error::on_the_way;
use crate::feed::{Feed, Listener};
use crate::worker::Worker;

/// Starting signal-cli takes longer than any request.
const START_LIMIT: Duration = Duration::from_secs(90);
/// Before each new try of a subscription that could not start; the last one from then on.
const RETRY_SECS: [u64; 5] = [1, 2, 5, 10, 30];

pub(crate) fn connect_config(desktop: &DesktopConnection) -> ConnectConfig {
    let given = |text: &str| Some(text.trim().to_owned()).filter(|t| !t.is_empty());
    match desktop.mode {
        DaemonMode::External => ConnectConfig::External {
            url: desktop.external_url.trim().to_owned(),
        },
        DaemonMode::Spawn => ConnectConfig::Spawn {
            binary_path: given(&desktop.binary_path),
            account: given(&desktop.account),
        },
    }
}

/// A subscribe that fails like this needs the user. Anything else is signal-cli restarting, or
/// the like.
fn is_permanent(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::NotInstalled | ErrorKind::Config | ErrorKind::VaultCorrupt | ErrorKind::NoRamDir
    )
}

/// What the transport and its subscriptions share.
#[derive(Clone)]
struct Reach {
    runtime: Runtime,
    worker: Worker,
    service: Arc<Service>,
}

impl Reach {
    /// Has the shell do `work`, to its end even if nobody waits for it.
    async fn run<T, W>(&self, work: impl FnOnce(Arc<Service>) -> W) -> Result<T>
    where
        T: Send + 'static,
        W: Future<Output = Result<T, ShellError>> + Send + 'static,
    {
        let done = self.worker.run(work(Arc::clone(&self.service))).await;
        done.map_err(|error| on_the_way(&error))
    }
}

pub struct ShellTransport {
    reach: Reach,
    feed: Rc<Feed>,
    config: ConnectConfig,
    /// Where big files wait for signal-cli to read them. Only for the one this app runs: another
    /// may be on another machine, where the path means nothing.
    scratch: Option<Arc<AttachmentScratch>>,
}

impl fmt::Debug for ShellTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ShellTransport")
    }
}

impl ShellTransport {
    pub fn new(
        runtime: Runtime,
        worker: Worker,
        service: Arc<Service>,
        feed: Rc<Feed>,
        desktop: &DesktopConnection,
        scratch: Option<Arc<AttachmentScratch>>,
    ) -> Self {
        Self {
            reach: Reach {
                runtime,
                worker,
                service,
            },
            feed,
            config: connect_config(desktop),
            scratch: scratch.filter(|_| desktop.mode == DaemonMode::Spawn),
        }
    }

    fn is_external(&self) -> bool {
        matches!(self.config, ConnectConfig::External { .. })
    }
}

/// Stops a request that nobody waits for any more. signal-cli itself is left alone: what was
/// written to it may still be carried out.
struct Waiting {
    service: Arc<Service>,
    id: String,
    answered: bool,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if !self.answered {
            self.service.cancel_request(&self.id);
        }
    }
}

fn next_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("r{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

#[async_trait(?Send)]
impl Transport for ShellTransport {
    async fn check(&self) -> Result<()> {
        let config = self.config.clone();
        let connect = self
            .reach
            .run(|service| async move { service.connect(config).await });
        let limit = self.reach.runtime.timeout(START_LIMIT, connect).await;
        limit.unwrap_or_else(|| {
            let detail = format!("signal-cli did not start within {START_LIMIT:?}");
            Err(signal_error(
                ErrorKind::Timeout,
                detail,
                Circumstances::default(),
            ))
        })?;
        Ok(())
    }

    async fn restart(&self) -> Result<()> {
        let config = self.config.clone();
        self.reach
            .run(|service| async move { service.restart(config).await })
            .await?;
        Ok(())
    }

    fn relink(&self) -> Option<&dyn Relink> {
        // An external daemon's files are not ours to read or replace.
        (!self.is_external()).then_some(self)
    }

    async fn request(
        &self,
        method: &str,
        params: Option<Params>,
        timeout: Duration,
    ) -> Result<Value> {
        let mut waiting = Waiting {
            service: Arc::clone(&self.reach.service),
            id: next_id(),
            answered: false,
        };
        let (method, id) = (method.to_owned(), waiting.id.clone());
        let scratch = self.scratch.clone();
        let limit = u64::try_from(timeout.as_millis()).ok();
        let reply = self.reach.run(|service| async move {
            let scratch = scratch.as_deref();
            service
                .request_from_ui(&method, params, limit, Some(&id), scratch)
                .await
        });
        let reply = reply.await;
        waiting.answered = true;
        reply
    }

    fn subscribe(
        &self,
        account: Option<String>,
        resume_from: String,
        sink: Sink,
    ) -> Box<dyn Stream> {
        // Before subscribing: what the shell holds comes while it does.
        let listener = Rc::new(self.feed.listen(sink));
        let (hurry, hurried) = mpsc::unbounded();
        let subscription = Subscription {
            reach: self.reach.clone(),
            account,
            resume_from,
            listener: Rc::downgrade(&listener),
            hurried,
        };
        // It outlives the stream for a moment, to end what was started.
        self.reach.runtime.spawn(subscription.run()).detach();
        Box::new(Subscribed {
            hurry,
            _listener: listener,
        })
    }

    fn acknowledge(&self, cursor: &str) {
        self.reach.service.acknowledge(cursor);
    }

    fn resume_scope(&self) -> String {
        let scope = if self.is_external() {
            "desktop-external"
        } else {
            "desktop"
        };
        scope.to_owned()
    }

    async fn read(&self, path: &Path) -> Result<Vec<u8>> {
        let path = path.to_owned();
        let read = self.reach.worker.block(move || std::fs::read(path)).await;
        read.map_err(|error| {
            Error::new(ErrorKind::User, format!("The file can't be read: {error}"))
        })
    }

    async fn stage(&self, bytes: &[u8], file_name: &str) -> Result<String> {
        let Some(scratch) = self.scratch.clone() else {
            return Err(Error::unsupported("stage"));
        };
        let (bytes, name) = (bytes.to_vec(), file_name.to_owned());
        let written = self.reach.worker.block(move || {
            let path = scratch.write(&name, &bytes)?;
            Ok(path.to_string_lossy().into_owned())
        });
        written.await.map_err(|error| on_the_way(&error))
    }

    fn unstage(&self, path: &str) {
        let Some(scratch) = self.scratch.clone() else {
            return;
        };
        let path = path.to_owned();
        // It goes on by itself.
        drop(self.reach.worker.block(move || {
            if let Err(error) = scratch.remove(&path) {
                log::warn!("a file sent could not be removed ({:?})", error.kind);
            }
        }));
    }
}

#[async_trait(?Send)]
impl Relink for ShellTransport {
    async fn refused(&self, account: &str) -> Result<bool> {
        let account = account.to_owned();
        self.reach
            .run(|service| async move { service.account_refused(&account).await })
            .await
    }

    async fn begin(&self, account: &str) -> Result<()> {
        let (config, account) = (self.config.clone(), account.to_owned());
        self.reach
            .run(|service| async move { service.relink_begin(config, &account).await })
            .await
    }

    async fn complete(&self) -> Result<bool> {
        let outcome = self
            .reach
            .run(|service| async move { service.relink_complete().await })
            .await?;
        Ok(outcome.same_account)
    }

    async fn cancel(&self) -> Result<()> {
        self.reach
            .run(|service| async move {
                service.relink_cancel().await;
                Ok(())
            })
            .await
    }
}

struct Subscribed {
    /// Dropped with this, which is how the subscription learns of it.
    hurry: mpsc::UnboundedSender<()>,
    _listener: Rc<Listener>,
}

impl Stream for Subscribed {
    fn reconnect_now(&self) {
        // It is heard only between two tries. Once started, the shell reconnects by itself.
        let _ = self.hurry.unbounded_send(());
    }
}

struct Subscription {
    reach: Reach,
    account: Option<String>,
    resume_from: String,
    listener: Weak<Listener>,
    /// Ends when the stream is dropped.
    hurried: mpsc::UnboundedReceiver<()>,
}

impl Subscription {
    async fn run(mut self) {
        let Some(token) = self.start().await else {
            return;
        };
        while self.hurried.next().await.is_some() {}
        // By its token, so that it can't end a newer subscription of the account.
        let account = self.account.take();
        self.reach
            .worker
            .run(async move { self.reach.service.unsubscribe(account, token).await })
            .await;
    }

    /// Tries until it works, or never can, or the stream is dropped. The shell itself says when
    /// the stream is open.
    async fn start(&mut self) -> Option<u64> {
        let mut attempt = 0;
        loop {
            self.listener
                .upgrade()?
                .tell(StreamState::Connecting { attempt });
            let (account, from) = (self.account.clone(), self.resume_from.clone());
            let subscribed = self
                .reach
                .run(|service| async move { service.subscribe_with_token(account, from).await })
                .await;
            let error = match subscribed {
                Ok(subscribed) => return Some(subscribed.token),
                Err(error) => error,
            };
            let listener = self.listener.upgrade()?;
            if is_permanent(error.kind) {
                listener.stop();
                listener.tell(StreamState::Failed(error));
                return None;
            }
            log::warn!("subscribing failed, trying again: {error}");
            listener.tell(StreamState::Waiting { attempt });
            drop(listener);
            self.pause(attempt).await;
            attempt += 1;
        }
    }

    async fn pause(&mut self, attempt: u32) {
        // Asked for while the last try was still under way.
        while self.hurried.try_recv().is_ok() {}
        let step = usize::try_from(attempt).unwrap_or(usize::MAX);
        let secs = RETRY_SECS[step.min(RETRY_SECS.len() - 1)];
        let wait = self
            .reach
            .runtime
            .timeout(Duration::from_secs(secs), self.hurried.next());
        // Either way it is time for the next try, or the stream is gone.
        let _ = wait.await;
    }
}

#[cfg(test)]
mod tests {
    use snowdrop_shell::error::ErrorKind as ShellKind;

    use super::*;

    #[test]
    fn only_what_takes_the_user_ends_the_tries() {
        let ends = |kind| is_permanent(on_the_way(&ShellError::new(kind, "")).kind);
        for kind in [
            ShellKind::NotInstalled,
            ShellKind::Config,
            ShellKind::StorageLocked,
            ShellKind::VaultCorrupt,
            ShellKind::NoRamDir,
        ] {
            assert!(ends(kind), "{kind:?}");
        }
        for kind in [
            ShellKind::Unreachable,
            ShellKind::Timeout,
            ShellKind::InvalidResponse,
            ShellKind::VaultBlobCorrupt,
            ShellKind::KeyringLocked,
            ShellKind::Internal,
        ] {
            assert!(!ends(kind), "{kind:?}");
        }
    }
}
