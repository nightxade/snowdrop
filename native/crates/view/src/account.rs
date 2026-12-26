//! The user, at the bottom of the sidebar.

use std::fmt;

use snowdrop_core::stores::session::{HistoryImport, Session};
use snowdrop_domain::color::initials_for;
use snowdrop_domain::conversation::ConnectionStatus;

use crate::face::{Face, Shape};

#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub face: Face,
    pub status: ConnectionStatus,
    /// What is under the name.
    pub line: String,
    /// The percentage of the phone's history that is here, while it is being fetched.
    pub importing: Option<u8>,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("status", &self.status)
            .field("importing", &self.importing)
            .finish_non_exhaustive()
    }
}

impl Account {
    pub(crate) fn of(session: &Session, demo: bool) -> Self {
        let me = session.me.as_ref();
        let name = me.map_or("You", |me| &me.name);
        let status = session.link();
        let importing = match session.history_import {
            HistoryImport::Importing { percent, .. } if session.is_online() => Some(percent),
            _ => None,
        };
        let line = match (status, importing) {
            (_, Some(percent)) => format!("Importing message history… {percent}%"),
            (ConnectionStatus::Online, _) if demo => "Demo account".to_owned(),
            (ConnectionStatus::Online, _) => "Linked device".to_owned(),
            (ConnectionStatus::Connecting, _) => "Connecting…".to_owned(),
            (ConnectionStatus::Offline, _) => "Offline".to_owned(),
            (ConnectionStatus::Error, _) => "Connection problem".to_owned(),
        };
        Self {
            face: Face {
                initials: initials_for(name),
                color: me
                    .map_or("var(--snowdrop-avatar-1)", |me| &me.color)
                    .to_owned(),
                shape: Shape::Circle,
            },
            name: name.to_owned(),
            status,
            line,
            importing,
        }
    }
}
