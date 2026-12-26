//! Caller-side cancellation of in-flight `signal_cli_request`s.
//!
//! The UI names a request with a short `cancel_id` and can later call
//! `signal_cli_cancel` with it. The request then stops waiting and fails with
//! [`ErrorKind::Aborted`]; dropping its future is what releases the pending
//! entry in `process.rs`. A cancel is the user's own decision about one call,
//! so it never asks the supervisor to give up on signal-cli (that is the
//! hang fallback, for a primary that doesn't answer).

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

use crate::error::{Error, ErrorKind};

/// Longest accepted `cancel_id`.
const MAX_ID_LEN: usize = 64;

/// A `cancel_id` is a short client-chosen token: ASCII letters, digits, `-`, `_`, `.`.
pub fn validate_cancel_id(id: &str) -> Result<(), Error> {
    let ok = !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if ok {
        Ok(())
    } else {
        Err(Error::new(
            ErrorKind::Config,
            "The request's cancel id isn't valid.",
        ))
    }
}

/// How long a cancel that arrived before its request registered is kept.
const EARLY_TTL: Duration = Duration::from_secs(60);
/// How many such cancels are kept; the oldest goes first.
const EARLY_MAX: usize = 256;

#[derive(Default)]
struct State {
    live: HashMap<String, oneshot::Sender<()>>,
    /// Ids cancelled before they registered, oldest first.
    early: VecDeque<(String, Instant)>,
}

type Entries = Mutex<State>;

/// `cancel_id` → the handle that stops that request.
pub struct CancelRegistry {
    entries: Arc<Entries>,
    early_ttl: Duration,
    early_max: usize,
}

impl Default for CancelRegistry {
    fn default() -> Self {
        Self {
            entries: Arc::default(),
            early_ttl: EARLY_TTL,
            early_max: EARLY_MAX,
        }
    }
}

impl CancelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    fn with_limits(ttl: Duration, max: usize) -> Self {
        Self {
            entries: Arc::default(),
            early_ttl: ttl,
            early_max: max,
        }
    }

    #[cfg(test)]
    fn remembered(&self) -> usize {
        self.entries
            .lock()
            .expect("cancel registry lock")
            .early
            .len()
    }

    /// Registers `id`, validated, for the life of the returned guard. An id
    /// that is already in flight is refused, so one cancel can't hit two requests.
    pub fn register(&self, id: &str) -> Result<CancelGuard, Error> {
        validate_cancel_id(id)?;
        let (tx, rx) = oneshot::channel();
        let mut state = self.entries.lock().expect("cancel registry lock");
        if state.live.contains_key(id) {
            return Err(Error::new(
                ErrorKind::Config,
                "A request with this cancel id is already in flight.",
            ));
        }
        let now = Instant::now();
        let ttl = self.early_ttl;
        state.early.retain(|(_, at)| now.duration_since(*at) < ttl);
        if let Some(pos) = state.early.iter().position(|(early_id, _)| early_id == id) {
            // Cancelled before it got here: it starts out cancelled.
            state.early.remove(pos);
            let _ = tx.send(());
        } else {
            state.live.insert(id.to_owned(), tx);
        }
        drop(state);
        Ok(CancelGuard {
            entries: self.entries.clone(),
            id: id.to_owned(),
            rx: Some(rx),
        })
    }

    /// Cancels the request registered under `id`. For an id that isn't
    /// registered (yet, or any more) the cancel is remembered for a short
    /// while, so a request whose cancel overtook it is cancelled on arrival.
    pub fn cancel(&self, id: &str) {
        if validate_cancel_id(id).is_err() {
            return;
        }
        let mut state = self.entries.lock().expect("cancel registry lock");
        if let Some(tx) = state.live.remove(id) {
            let _ = tx.send(());
            return;
        }
        let now = Instant::now();
        let ttl = self.early_ttl;
        state.early.retain(|(_, at)| now.duration_since(*at) < ttl);
        if state.early.iter().any(|(early_id, _)| early_id == id) {
            return;
        }
        while state.early.len() >= self.early_max {
            state.early.pop_front();
        }
        state.early.push_back((id.to_owned(), now));
    }

    /// Requests that can still be cancelled (for tests).
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .expect("cancel registry lock")
            .live
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Holds one registration; dropping it (answer, error, timeout, cancel, or
/// the future being dropped) removes the entry.
pub struct CancelGuard {
    entries: Arc<Entries>,
    id: String,
    rx: Option<oneshot::Receiver<()>>,
}

impl CancelGuard {
    /// Runs `work`, giving up with [`ErrorKind::Aborted`] if the id is cancelled first.
    pub async fn run<T>(
        mut self,
        work: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, Error> {
        let rx = self.rx.take().expect("cancel receiver taken once");
        tokio::select! {
            result = work => result,
            // A closed channel without a send can't happen while the guard is
            // alive (it owns the registry entry's only other half until drop).
            Ok(()) = rx => Err(Error::new(ErrorKind::Aborted, "The request was cancelled.")),
        }
    }
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.entries
            .lock()
            .expect("cancel registry lock")
            .live
            .remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_short_safe_ids_and_rejects_the_rest() {
        for ok in ["a", "7-k3j9x2", "req_1.2", &"x".repeat(MAX_ID_LEN)] {
            assert!(validate_cancel_id(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "has space",
            "a/b",
            "é",
            "a\n",
            &"x".repeat(MAX_ID_LEN + 1),
        ] {
            assert_eq!(
                validate_cancel_id(bad).unwrap_err().kind,
                ErrorKind::Config,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn register_rejects_an_invalid_or_duplicate_id() {
        let registry = CancelRegistry::new();
        assert!(registry.register("bad id").is_err());
        let _held = registry.register("one").unwrap();
        assert_eq!(
            registry.register("one").err().unwrap().kind,
            ErrorKind::Config
        );
        assert_eq!(registry.len(), 1);
    }

    #[tokio::test]
    async fn cancel_stops_the_work_with_aborted_and_empties_the_registry() {
        let registry = Arc::new(CancelRegistry::new());
        let guard = registry.register("c1").unwrap();
        let task = tokio::spawn(guard.run(std::future::pending::<Result<(), Error>>()));
        while registry.is_empty() {
            tokio::task::yield_now().await;
        }
        registry.cancel("c1");
        let result = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.unwrap_err().kind, ErrorKind::Aborted);
        assert!(registry.is_empty());
    }

    #[test]
    fn cancelling_an_unknown_id_is_a_no_op() {
        let registry = CancelRegistry::new();
        registry.cancel("nobody");
        let _held = registry.register("other").unwrap();
        registry.cancel("nobody");
        assert_eq!(registry.len(), 1);
    }

    #[tokio::test]
    async fn the_registry_is_empty_after_an_answer_and_after_an_error() {
        let registry = CancelRegistry::new();
        let answered = registry
            .register("a")
            .unwrap()
            .run(async { Ok::<_, Error>(5) })
            .await;
        assert_eq!(answered.unwrap(), 5);
        assert!(registry.is_empty());
        let failed = registry
            .register("b")
            .unwrap()
            .run(async { Err::<(), _>(Error::new(ErrorKind::Timeout, "slow")) })
            .await;
        assert_eq!(failed.unwrap_err().kind, ErrorKind::Timeout);
        assert!(registry.is_empty());
        // The id can be used again once its request is done.
        assert!(registry.register("a").is_ok());
    }

    #[tokio::test]
    async fn a_dropped_request_future_releases_its_entry() {
        let registry = CancelRegistry::new();
        let run = registry
            .register("d")
            .unwrap()
            .run(std::future::pending::<Result<(), Error>>());
        assert_eq!(registry.len(), 1);
        drop(run);
        assert!(registry.is_empty());
    }

    #[tokio::test]
    async fn a_cancel_that_arrives_before_the_request_registers_still_cancels_it() {
        let registry = CancelRegistry::new();
        registry.cancel("early-1");
        let started = std::time::Instant::now();
        let result = registry
            .register("early-1")
            .unwrap()
            .run(std::future::pending::<Result<(), Error>>())
            .await;
        assert_eq!(result.unwrap_err().kind, ErrorKind::Aborted);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(registry.is_empty());
    }

    #[tokio::test]
    async fn an_early_cancel_is_spent_by_the_one_request_it_hit() {
        let registry = CancelRegistry::new();
        registry.cancel("once");
        let first = registry
            .register("once")
            .unwrap()
            .run(std::future::pending::<Result<(), Error>>())
            .await;
        assert_eq!(first.unwrap_err().kind, ErrorKind::Aborted);
        let second = registry
            .register("once")
            .unwrap()
            .run(async { Ok::<_, Error>(1) })
            .await;
        assert_eq!(second.unwrap(), 1);
    }

    #[tokio::test]
    async fn an_early_cancel_for_another_id_does_not_touch_this_request() {
        let registry = CancelRegistry::new();
        registry.cancel("other");
        let result = registry
            .register("mine")
            .unwrap()
            .run(async { Ok::<_, Error>(7) })
            .await;
        assert_eq!(result.unwrap(), 7);
    }

    #[tokio::test]
    async fn an_early_cancel_is_forgotten_after_its_window() {
        let registry = CancelRegistry::with_limits(Duration::from_millis(50), 8);
        registry.cancel("stale");
        tokio::time::sleep(Duration::from_millis(120)).await;
        let result = registry
            .register("stale")
            .unwrap()
            .run(async { Ok::<_, Error>(3) })
            .await;
        assert_eq!(result.unwrap(), 3);
    }

    #[tokio::test]
    async fn remembered_cancels_are_bounded_and_the_oldest_goes_first() {
        let registry = CancelRegistry::with_limits(Duration::from_secs(60), 3);
        for id in ["a", "b", "c", "d"] {
            registry.cancel(id);
        }
        assert_eq!(registry.remembered(), 3);
        // "a" was pushed out; "b".."d" are still remembered.
        assert_eq!(
            registry
                .register("a")
                .unwrap()
                .run(async { Ok::<_, Error>(0) })
                .await
                .unwrap(),
            0
        );
        for id in ["b", "c", "d"] {
            let result = registry
                .register(id)
                .unwrap()
                .run(std::future::pending::<Result<(), Error>>())
                .await;
            assert_eq!(result.unwrap_err().kind, ErrorKind::Aborted, "{id}");
        }
    }

    #[test]
    fn cancelling_an_invalid_id_remembers_nothing() {
        let registry = CancelRegistry::new();
        registry.cancel("bad id");
        registry.cancel(&"x".repeat(MAX_ID_LEN + 1));
        assert_eq!(registry.remembered(), 0);
    }
}
