//! The strips that say what the app is connected to: that this is the demo, or that the
//! connection is not there.

use snowdrop_app::Snowdrop;
use snowdrop_app::failures::of_connection;
use snowdrop_core::error::ErrorKind;
use snowdrop_domain::conversation::ConnectionStatus;

/// What the user can do about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    Retry,
    LinkAgain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub says: String,
    /// None while the app is at it.
    pub remedy: Option<Remedy>,
}

impl Trouble {
    /// None while all is well, and at the start, when there is nothing yet that could be lost.
    pub fn of(app: &Snowdrop) -> Option<Self> {
        let session = app.stores.session.get();
        let (link, error) = (session.link(), session.error());
        // Then the app itself closed the connection.
        let is_refused = error.is_some_and(|error| error.kind == ErrorKind::AccountRefused);
        let backend = &app.app().backend;
        if is_refused && backend.can_relink() {
            return Some(Self {
                says: "Signal no longer accepts this computer. Your messages stay on this \
                       computer."
                    .to_owned(),
                remedy: Some(Remedy::LinkAgain),
            });
        }
        let is_lost = link != ConnectionStatus::Online
            && (session.phase().is_synced() || link == ConnectionStatus::Error);
        if !is_lost && !is_refused {
            return None;
        }
        let whom = if backend.kind() == "signal-cli" {
            "the signal-cli daemon"
        } else {
            "the demo backend"
        };
        let says = match link {
            ConnectionStatus::Connecting => format!("Reconnecting to {whom}…"),
            ConnectionStatus::Error => {
                let what = match error {
                    Some(error) if error.kind != ErrorKind::ConnectionLost => {
                        format!("Can't reach {whom}: {}", of_connection(error))
                    }
                    _ => format!("Lost the connection to {whom}."),
                };
                let again = if session.retrying {
                    " Retrying automatically."
                } else {
                    ""
                };
                what + again
            }
            _ => format!(
                "You're offline. A message that fails to send can be retried once {whom} is back."
            ),
        };
        let is_at_it = link == ConnectionStatus::Connecting;
        Some(Self {
            says,
            remedy: (!is_at_it).then_some(Remedy::Retry),
        })
    }
}

pub const DEMO: &str = "You're exploring the demo — nothing here is real.";
