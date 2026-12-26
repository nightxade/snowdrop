//! Resume positions for the desktop event stream.
//!
//! The HTTP daemon numbers its SSE events and replays them after a
//! reconnect; a `jsonRpc` child on stdin/stdout has nothing like that, and
//! signal-cli acknowledges a message to Signal's servers as soon as it has
//! received it. So the Rust side keeps the events it forwarded until the UI
//! acknowledges them (after its repository write), numbered per process run:
//!
//! - A cursor is `"<run>:<seq>"`. The UI persists the last acknowledged one.
//! - On subscribe the UI hands its cursor back: events after it that are
//!   still held are replayed (a UI that subscribes again loses nothing).
//! - A cursor from another run (the app was restarted) matches nothing and is
//!   ignored: the account gets everything held for it, which includes what
//!   earlier runs left ([`EventLog::attach`]).

use crate::event_journal::Journal;
use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;

/// Unacknowledged events held at most (the oldest are dropped beyond this).
pub const MAX_HELD: usize = 5_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeldEvent {
    pub cursor: String,
    /// Which subscription it belongs to: the account, or "" for single-account.
    #[serde(skip)]
    pub account: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: Value,
    /// snowdrop-daemon keeps the message until this id is acknowledged to it.
    #[serde(skip)]
    pub ack: Option<u64>,
}

#[derive(Debug)]
pub struct EventLog {
    run: String,
    next: u64,
    held: VecDeque<(u64, HeldEvent)>,
    max: usize,
    journal: Option<Journal>,
}

impl EventLog {
    pub fn new(run: impl Into<String>) -> Self {
        Self::with_capacity(run, MAX_HELD)
    }

    pub fn with_capacity(run: impl Into<String>, max: usize) -> Self {
        Self {
            run: run.into(),
            next: 1,
            held: VecDeque::new(),
            max: max.max(1),
            journal: None,
        }
    }

    /// From now on keeps what the UI has not stored in signal-cli's folder too, and takes over what an earlier run
    /// left there. Once per run, before anything is received; `dir` must be in RAM ([`crate::event_journal`]).
    pub fn attach(&mut self, dir: &Path) {
        if self.journal.is_some() {
            return;
        }
        match Journal::open(dir) {
            Ok((mut journal, left)) => {
                if !left.is_empty() {
                    log::info!(
                        "{} event(s) from the last run weren't stored yet",
                        left.len()
                    );
                }
                for event in left {
                    self.push(&event.account, &event.kind, event.data);
                }
                journal.rewrite(&self.held);
                self.journal = Some(journal);
            }
            Err(e) => log::warn!("couldn't open the unstored events: {e}"),
        }
    }

    pub fn run(&self) -> &str {
        &self.run
    }

    /// Numbers and holds an event; returns it (with its cursor) for forwarding.
    pub fn push(&mut self, account: &str, kind: &str, data: Value) -> HeldEvent {
        self.push_to_acknowledge(account, kind, data, None)
    }

    /// [`push`](Self::push) for an event the backend wants to hear about once the UI has stored it.
    pub fn push_to_acknowledge(
        &mut self,
        account: &str,
        kind: &str,
        data: Value,
        ack: Option<u64>,
    ) -> HeldEvent {
        let seq = self.next;
        self.next += 1;
        let event = HeldEvent {
            cursor: format!("{}:{}", self.run, seq),
            account: account.to_owned(),
            kind: kind.to_owned(),
            data,
            ack,
        };
        self.held.push_back((seq, event.clone()));
        while self.held.len() > self.max {
            self.held.pop_front();
        }
        if let Some(journal) = &mut self.journal {
            journal.push(seq, &event, &self.held);
        }
        event
    }

    /// The sequence number of a cursor from *this* run.
    fn seq_of(&self, cursor: &str) -> Option<u64> {
        let (run, seq) = cursor.rsplit_once(':')?;
        if run != self.run {
            return None;
        }
        seq.parse().ok()
    }

    /// Held events of `account` after `cursor` ('' or another run's cursor: none).
    pub fn replay_after(&self, account: &str, cursor: &str) -> Vec<HeldEvent> {
        let Some(after) = self.seq_of(cursor) else {
            return Vec::new();
        };
        self.held
            .iter()
            .filter(|(seq, e)| *seq > after && e.account == account)
            .map(|(_, e)| e.clone())
            .collect()
    }

    /// Everything still held for `account` (a fresh subscription with no usable cursor).
    pub fn held_for(&self, account: &str) -> Vec<HeldEvent> {
        self.held
            .iter()
            .filter(|(_, e)| e.account == account)
            .map(|(_, e)| e.clone())
            .collect()
    }

    /// The UI stored everything up to `cursor`: stop holding it, for the
    /// account `cursor`'s event belongs to. Another account's events with
    /// lower numbers stay held until that account's own cursor is acknowledged.
    /// A cursor whose event is no longer held changes nothing: it was released
    /// already (an acknowledgement of a later one, or this one) or dropped at
    /// the cap together with everything older.
    /// Returns the account and the backend's ids of what was released, when any of it carried one.
    pub fn acknowledge(&mut self, cursor: &str) -> Option<(String, Vec<u64>)> {
        let upto = self.seq_of(cursor)?;
        let account = self
            .held
            .iter()
            .find(|(seq, _)| *seq == upto)
            .map(|(_, e)| e.account.clone())?;
        let mut ids = Vec::new();
        self.held.retain(|(seq, e)| {
            let keep = *seq > upto || e.account != account;
            if !keep {
                ids.extend(e.ack);
            }
            keep
        });
        if let Some(journal) = &mut self.journal {
            journal.stored(upto, &account, &self.held);
        }
        (!ids.is_empty()).then_some((account, ids))
    }

    pub fn held_count(&self) -> usize {
        self.held.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event_journal::JOURNAL;
    use serde_json::json;

    fn dir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("snowdrop-events-test-")
            .tempdir()
            .unwrap()
    }

    fn attached(run: &str, dir: &tempfile::TempDir) -> EventLog {
        let mut log = EventLog::new(run);
        log.attach(dir.path());
        log
    }

    fn data(events: &[HeldEvent]) -> Vec<Value> {
        events.iter().map(|e| e.data.clone()).collect()
    }

    #[test]
    fn a_new_run_gets_what_the_last_one_had_not_stored() {
        let dir = dir();
        let mut log = attached("r1", &dir);
        let first = log.push("+1", "receive", json!({"n": 1}));
        log.push("+1", "receive", json!({"n": 2}));
        log.push("+2", "receive", json!({"n": 3}));
        log.push("+1", "attachmentBackfill", json!({"n": 4}));
        log.acknowledge(&first.cursor);
        drop(log); // a crash: nothing is written on the way out

        let mut log = attached("r2", &dir);
        assert_eq!(
            data(&log.held_for("+1")),
            [json!({"n": 2}), json!({"n": 4})],
            "in order, without the stored one"
        );
        assert_eq!(data(&log.held_for("+2")), [json!({"n": 3})]);
        assert_eq!(log.held_for("+1")[1].kind, "attachmentBackfill");
        // They are this run's now: stored, they are gone for the run after it, and the rest is not.
        let last = log.held_for("+1")[1].cursor.clone();
        assert!(last.starts_with("r2:"));
        log.acknowledge(&last);
        drop(log);
        let log = attached("r3", &dir);
        assert!(log.held_for("+1").is_empty());
        assert_eq!(data(&log.held_for("+2")), [json!({"n": 3})]);
    }

    #[test]
    fn nothing_is_left_in_the_file_once_everything_is_stored() {
        let dir = dir();
        let mut log = attached("r1", &dir);
        log.push("+1", "receive", json!("secret one"));
        let last = log.push("+1", "receive", json!("secret two"));
        let file = dir.path().join("data").join(JOURNAL);
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("secret one")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        log.acknowledge(&last.cursor);
        assert_eq!(std::fs::metadata(&file).unwrap().len(), 0);
    }

    #[test]
    fn only_messages_the_daemon_will_not_tell_again_are_kept() {
        let dir = dir();
        let mut log = attached("r1", &dir);
        log.push("+1", "receiveCatchingUp", json!(null));
        log.push("+1", "receiveCaughtUp", json!(null));
        log.push_to_acknowledge("+1", "receive", json!("the daemon keeps this one"), Some(7));
        drop(log);
        assert_eq!(attached("r2", &dir).held_count(), 0);
    }

    #[test]
    fn a_half_written_last_line_loses_only_itself() {
        let dir = dir();
        let mut log = attached("r1", &dir);
        log.push("+1", "receive", json!("whole"));
        log.push("+1", "receive", json!("cut off"));
        drop(log);
        let file = dir.path().join("data").join(JOURNAL);
        let bytes = std::fs::read(&file).unwrap();
        std::fs::write(&file, &bytes[..bytes.len() - 9]).unwrap();
        let mut log = attached("r2", &dir);
        assert_eq!(data(&log.held_for("+1")), [json!("whole")]);
        log.push("+1", "receive", json!("next"));
        drop(log);
        assert_eq!(
            data(&attached("r3", &dir).held_for("+1")),
            [json!("whole"), json!("next")]
        );
    }

    /// The vault's sync takes a file that starts like JSON for one document and skips it when it isn't.
    #[test]
    fn the_file_does_not_look_like_a_json_document() {
        let dir = dir();
        let mut log = attached("r1", &dir);
        log.push("+1", "receive", json!(1));
        let bytes = std::fs::read(dir.path().join("data").join(JOURNAL)).unwrap();
        assert!(!matches!(bytes[0], b'{' | b'['));
    }

    /// signal-cli can still be stopping when the vault has wiped the folder: no message may bring it back.
    #[test]
    fn a_wiped_folder_is_not_made_again() {
        let dir = dir();
        let mut log = attached("r1", &dir);
        std::fs::remove_dir_all(dir.path().join("data")).unwrap();
        log.push("+1", "receive", json!("late"));
        assert!(!dir.path().join("data").exists());
        assert_eq!(log.held_count(), 1);
    }

    #[test]
    fn the_file_stays_small_while_one_account_never_stores() {
        let dir = dir();
        let mut log = attached("r1", &dir);
        log.push("+2", "receive", json!("never stored"));
        let text = "x".repeat(10_000);
        for _ in 0..1_000 {
            let e = log.push("+1", "receive", json!(text));
            log.acknowledge(&e.cursor);
        }
        assert!(
            std::fs::metadata(dir.path().join("data").join(JOURNAL))
                .unwrap()
                .len()
                < 5_000_000
        );
        drop(log);
        assert_eq!(
            data(&attached("r2", &dir).held_for("+2")),
            [json!("never stored")]
        );
    }

    #[test]
    fn acknowledging_hands_back_the_ids_of_what_was_released() {
        let mut log = EventLog::new("r1");
        log.push_to_acknowledge("+1", "receive", json!(1), Some(10));
        log.push_to_acknowledge("+2", "receive", json!(2), Some(20));
        log.push("+1", "receiveCaughtUp", json!(3));
        let third = log.push_to_acknowledge("+1", "receive", json!(4), Some(11));
        log.push_to_acknowledge("+1", "receive", json!(5), Some(12));
        assert_eq!(
            log.acknowledge(&third.cursor),
            Some(("+1".to_owned(), vec![10, 11]))
        );
        assert_eq!(log.acknowledge(&third.cursor), None, "released already");
        assert_eq!(log.held_count(), 2);
    }

    #[test]
    fn numbers_events_per_run() {
        let mut log = EventLog::new("r1");
        assert_eq!(log.push("+1", "receive", json!(1)).cursor, "r1:1");
        assert_eq!(log.push("+1", "receive", json!(2)).cursor, "r1:2");
        assert_eq!(log.held_count(), 2);
    }

    #[test]
    fn replays_unacknowledged_events_after_a_cursor() {
        let mut log = EventLog::new("r1");
        for i in 1..=4 {
            log.push("+1", "receive", json!(i));
        }
        log.push("+2", "receive", json!("other account"));
        let replay = log.replay_after("+1", "r1:2");
        assert_eq!(
            replay.iter().map(|e| e.data.clone()).collect::<Vec<_>>(),
            vec![json!(3), json!(4)]
        );
        assert!(log.replay_after("+1", "r1:9").is_empty());
    }

    #[test]
    fn ignores_cursors_from_another_run() {
        let mut log = EventLog::new("r2");
        log.push("+1", "receive", json!(1));
        assert!(log.replay_after("+1", "r1:0").is_empty());
        assert!(log.replay_after("+1", "").is_empty());
        assert!(log.replay_after("+1", "garbage").is_empty());
        log.acknowledge("r1:5");
        assert_eq!(log.held_count(), 1);
        assert_eq!(log.held_for("+1").len(), 1);
    }

    #[test]
    fn acknowledging_releases_events() {
        let mut log = EventLog::new("r1");
        for i in 1..=3 {
            log.push("", "receive", json!(i));
        }
        log.acknowledge("r1:2");
        assert_eq!(log.held_count(), 1);
        assert_eq!(log.held_for("")[0].cursor, "r1:3");
        // Acknowledging again (or out of order) is harmless.
        log.acknowledge("r1:1");
        assert_eq!(log.held_count(), 1);
    }

    #[test]
    fn an_acknowledgement_releases_only_its_own_accounts_events() {
        let mut log = EventLog::new("r1");
        log.push("+1", "receive", json!("a1")); // r1:1
        log.push("+2", "receive", json!("b1")); // r1:2
        log.push("+1", "receive", json!("a2")); // r1:3
        log.push("+2", "receive", json!("b2")); // r1:4
        // Account +2 stored up to its second event; +1 stored nothing yet.
        log.acknowledge("r1:4");
        assert_eq!(log.held_for("+2").len(), 0);
        assert_eq!(
            log.held_for("+1")
                .iter()
                .map(|e| e.cursor.clone())
                .collect::<Vec<_>>(),
            vec!["r1:1", "r1:3"]
        );
        // +1 then stores its first event only.
        log.acknowledge("r1:1");
        assert_eq!(
            log.held_for("+1")
                .iter()
                .map(|e| e.cursor.clone())
                .collect::<Vec<_>>(),
            vec!["r1:3"]
        );
        // A cursor that is no longer held releases nothing.
        log.acknowledge("r1:4");
        log.acknowledge("r1:2");
        assert_eq!(log.held_count(), 1);
    }

    #[test]
    fn caps_what_it_holds() {
        let mut log = EventLog::with_capacity("r1", 2);
        for i in 1..=3 {
            log.push("", "receive", json!(i));
        }
        assert_eq!(log.held_count(), 2);
        assert_eq!(log.held_for("")[0].cursor, "r1:2");
    }
}
