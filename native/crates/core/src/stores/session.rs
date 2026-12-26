//! Where the connection stands.

use std::collections::HashMap;

use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};

use super::privacy::PhonePrivacyState;
use crate::error::{Error, ErrorKind};

/// What the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Phase {
    #[default]
    Idle,
    /// The first connect and its sync are under way.
    Connecting,
    /// signal-cli has no account: link one.
    NeedsLink,
    /// A signal-cli started for one account wants to be told which.
    NeedsAccount,
    NotInstalled,
    Ready,
    /// Synced, but not online right now: the data is there and a banner explains.
    Degraded,
    Failed,
}

impl Phase {
    /// The first sync is done: contacts, chats and unread counts are there.
    pub fn is_synced(self) -> bool {
        matches!(self, Self::Ready | Self::Degraded)
    }

    /// Where a failed first connect leads. Only some failures have a step for the user.
    fn after_failure(error: &Error) -> Self {
        match error.kind {
            ErrorKind::NoAccount => Self::NeedsLink,
            ErrorKind::AccountRequired => Self::NeedsAccount,
            ErrorKind::NotInstalled => Self::NotInstalled,
            _ => Self::Failed,
        }
    }
}

/// The one-time import of the phone's history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HistoryImport {
    #[default]
    Idle,
    /// `percent` counts whole chats, so it is an estimate.
    Importing {
        percent: u8,
        imported: u64,
    },
    Done {
        imported: u64,
    },
    Failed {
        percent: u8,
        imported: u64,
        error: Error,
    },
}

/// How asking the phone for a message's lost files is going.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backfill {
    pub status: BackfillStatus,
    pub attachment_ids: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BackfillStatus {
    /// The phone is still looking.
    Pending,
    Ready,
    Failed,
}

/// Signal's name for a message: who sent it, and when.
pub type MessageKey = (ContactId, Millis);

#[derive(Debug)]
pub struct Session {
    phase: Phase,
    link: ConnectionStatus,
    error: Option<Error>,
    catching_up: bool,
    held_released: Vec<ConversationId>,
    pub me: Option<Contact>,
    /// Another try is planned after a failure.
    pub retrying: bool,
    pub history_import: HistoryImport,
    pub phone_privacy: PhonePrivacyState,
    /// Forgotten at exit: after a restart the file just shows as missing, with a retry.
    pub backfills: HashMap<MessageKey, Backfill>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            link: ConnectionStatus::Offline,
            error: None,
            catching_up: false,
            held_released: Vec::new(),
            me: None,
            retrying: false,
            history_import: HistoryImport::Idle,
            phone_privacy: PhonePrivacyState::default(),
            backfills: HashMap::new(),
        }
    }
}

impl Session {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The connection itself. A retry after a failure is `Connecting` here while the phase, and
    /// the screen it leads to, stays.
    pub fn link(&self) -> ConnectionStatus {
        self.link
    }

    pub fn is_online(&self) -> bool {
        self.link == ConnectionStatus::Online
    }

    /// The last connection failure, until the connection is back.
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    pub fn self_id(&self) -> Option<&ContactId> {
        self.me.as_ref().map(|me| &me.id)
    }

    /// Messages from before this connection are still arriving. The sidebar keeps its order and
    /// badges meanwhile, and nothing is announced.
    pub fn is_catching_up(&self) -> bool {
        self.catching_up
    }

    /// Chats whose held badge clears at once, because the user marked them read (S1).
    pub fn held_released(&self) -> &[ConversationId] {
        &self.held_released
    }

    pub fn set_link(&mut self, link: ConnectionStatus) {
        self.link = link;
        if link == ConnectionStatus::Online {
            self.error = None;
            // Before the first sync this leaves a failure's screen, and not any earlier.
            self.phase = if self.phase.is_synced() {
                Phase::Ready
            } else {
                Phase::Connecting
            };
        } else if self.phase == Phase::Ready {
            self.phase = Phase::Degraded;
        }
    }

    /// A first connect is starting. After a failure its screen stays up.
    pub fn mark_connecting(&mut self) {
        if self.phase == Phase::Idle {
            self.phase = Phase::Connecting;
        }
    }

    pub fn mark_synced(&mut self) {
        self.phase = if self.is_online() {
            Phase::Ready
        } else {
            Phase::Degraded
        };
    }

    pub fn mark_failed(&mut self, error: Error) {
        self.link = ConnectionStatus::Error;
        self.phase = if self.phase.is_synced() {
            Phase::Degraded
        } else {
            Phase::after_failure(&error)
        };
        self.error = Some(error);
    }

    /// Shows what an earlier run saved, with no connection behind it.
    pub fn mark_offline(&mut self) {
        self.phase = Phase::Degraded;
    }

    pub fn mark_stopped(&mut self) {
        self.phase = Phase::Idle;
        self.error = None;
        self.retrying = false;
    }

    pub fn set_catching_up(&mut self, catching_up: bool) {
        self.catching_up = catching_up;
        if !catching_up {
            self.held_released.clear();
        }
    }

    pub fn release_held(&mut self, chats: impl IntoIterator<Item = ConversationId>) {
        if !self.catching_up {
            return;
        }
        for chat in chats {
            if !self.held_released.contains(&chat) {
                self.held_released.push(chat);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(kind: ErrorKind) -> Error {
        Error::new(kind, "x")
    }

    fn synced() -> Session {
        let mut s = Session::default();
        s.mark_connecting();
        s.set_link(ConnectionStatus::Online);
        assert_eq!(s.phase(), Phase::Connecting, "not synced yet");
        s.mark_synced();
        s
    }

    #[test]
    fn a_failed_first_connect_leads_where_its_kind_says() {
        for (kind, phase) in [
            (ErrorKind::NoAccount, Phase::NeedsLink),
            (ErrorKind::AccountRequired, Phase::NeedsAccount),
            (ErrorKind::NotInstalled, Phase::NotInstalled),
            (ErrorKind::Unreachable, Phase::Failed),
            (ErrorKind::AccountUnavailable, Phase::Failed),
        ] {
            let mut s = Session::default();
            s.mark_failed(failure(kind));
            assert_eq!(s.phase(), phase);
        }
    }

    #[test]
    fn a_dropped_connection_after_the_sync_degrades_and_recovers() {
        let mut s = synced();
        assert_eq!(s.phase(), Phase::Ready);
        s.set_link(ConnectionStatus::Offline);
        assert_eq!(s.phase(), Phase::Degraded);
        s.mark_failed(failure(ErrorKind::Unreachable));
        assert_eq!(
            (s.phase(), s.link()),
            (Phase::Degraded, ConnectionStatus::Error)
        );
        assert_eq!(s.error().map(|e| e.kind), Some(ErrorKind::Unreachable));
        s.set_link(ConnectionStatus::Online);
        assert_eq!((s.phase(), s.error()), (Phase::Ready, None));
    }

    #[test]
    fn a_setup_screen_stays_while_a_retry_connects_and_goes_once_online() {
        let mut s = Session::default();
        s.mark_connecting();
        s.mark_failed(failure(ErrorKind::NoAccount));
        s.mark_connecting();
        s.set_link(ConnectionStatus::Connecting);
        assert_eq!(s.phase(), Phase::NeedsLink);
        s.set_link(ConnectionStatus::Offline);
        assert_eq!(s.phase(), Phase::NeedsLink);
        s.set_link(ConnectionStatus::Online);
        assert_eq!((s.phase(), s.error()), (Phase::Connecting, None));
    }

    #[test]
    fn a_later_failure_replaces_a_setup_screen_and_stopping_forgets_it() {
        let mut s = Session::default();
        s.mark_failed(failure(ErrorKind::NoAccount));
        s.mark_failed(failure(ErrorKind::Timeout));
        assert_eq!(s.phase(), Phase::Failed);
        s.mark_stopped();
        assert_eq!((s.phase(), s.error()), (Phase::Idle, None));
    }

    #[test]
    fn chats_marked_read_during_a_catch_up_are_released_until_it_ends() {
        let chats = |ids: &[&str]| {
            ids.iter()
                .map(|id| ConversationId::group(id))
                .collect::<Vec<_>>()
        };
        let mut s = Session::default();
        s.release_held(chats(&["a"]));
        assert!(s.held_released().is_empty(), "nothing is held");
        s.set_catching_up(true);
        s.release_held(chats(&["a", "b"]));
        s.release_held(chats(&["b", "c"]));
        assert_eq!(s.held_released(), chats(&["a", "b", "c"]));
        s.set_catching_up(false);
        assert!(s.held_released().is_empty());
    }
}
