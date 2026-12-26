//! What the shell reports, brought to the window's thread in its order.

use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;
use snowdrop_core::{Emitter, Runtime, Task};
use snowdrop_shell::error::Error as ShellError;
use snowdrop_shell::events::HeldEvent;
use snowdrop_shell::service::{EventSink, StreamState as ShellState};
use snowdrop_signal_cli::transport::{Incoming, Sink, StreamState, TransportEvent};

use crate::error::on_the_way;

/// Something the user asked for on the command line happened, or did not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

enum Report {
    Incoming(Incoming),
    Notice(Notice),
}

struct Sender(UnboundedSender<Report>);

impl Sender {
    fn send(&self, report: Report) {
        // Nobody reads any more once the app is closing; an event is held until it is stored.
        let _ = self.0.unbounded_send(report);
    }
}

fn state(state: &ShellState) -> StreamState {
    match state {
        ShellState::Connecting { attempt } => StreamState::Connecting { attempt: *attempt },
        ShellState::Open => StreamState::Open,
        ShellState::Waiting { attempt, .. } => StreamState::Waiting { attempt: *attempt },
        ShellState::Failed {
            error_kind,
            message,
        } => StreamState::Failed(on_the_way(&ShellError::new(*error_kind, message.as_str()))),
        ShellState::Closed => StreamState::Closed,
    }
}

impl EventSink for Sender {
    fn event(&self, event: &HeldEvent) {
        self.send(Report::Incoming(Incoming::Event(TransportEvent {
            kind: event.kind.clone(),
            data: event.data.clone(),
            cursor: event.cursor.clone(),
        })));
    }

    fn state(&self, now: &ShellState) {
        self.send(Report::Incoming(Incoming::State(state(now))));
    }

    fn notice(&self, title: &str, body: &str) {
        self.send(Report::Notice(Notice {
            title: title.to_owned(),
            body: body.to_owned(),
        }));
    }
}

/// The window's end of what [`reports`] made.
pub struct Reports(UnboundedReceiver<Report>);

impl fmt::Debug for Reports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reports")
    }
}

/// The two ends: one for [`Service::new`](snowdrop_shell::service::Service::new), one for
/// [`Feed::new`].
pub fn reports() -> (Arc<dyn EventSink>, Reports) {
    let (sender, receiver) = unbounded();
    (Arc::new(Sender(sender)), Reports(receiver))
}

#[derive(Default)]
struct Listening(RefCell<Option<Sink>>);

/// Hands each report on, for as long as it lives. One subscription listens at a time.
pub struct Feed {
    listening: Rc<Listening>,
    notices: Emitter<Notice>,
    _reading: Task,
}

impl fmt::Debug for Feed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Feed")
    }
}

impl Feed {
    pub fn new(runtime: &Runtime, reports: Reports) -> Rc<Self> {
        let listening = Rc::new(Listening::default());
        let notices = Emitter::default();
        let (to, told) = (Rc::clone(&listening), notices.clone());
        let Reports(mut reports) = reports;
        let reading = runtime.spawn(async move {
            while let Some(report) = reports.next().await {
                match report {
                    Report::Incoming(incoming) => {
                        let sink = to.0.borrow().clone();
                        // With nobody there an event is not lost: the shell holds it, and delivers
                        // it again to the next subscription.
                        if let Some(sink) = sink {
                            sink(incoming);
                        }
                    }
                    Report::Notice(notice) => told.emit(&notice),
                }
            }
        });
        Rc::new(Self {
            listening,
            notices,
            _reading: reading,
        })
    }

    pub fn notices(&self) -> &Emitter<Notice> {
        &self.notices
    }

    /// Everything from now on goes to `sink`, and no longer to who listened before.
    pub(crate) fn listen(&self, sink: Sink) -> Listener {
        self.listening.0.replace(Some(Rc::clone(&sink)));
        Listener {
            sink,
            of: Rc::downgrade(&self.listening),
        }
    }
}

/// Dropping it ends the listening, unless someone else listens by now.
pub(crate) struct Listener {
    sink: Sink,
    of: Weak<Listening>,
}

impl Listener {
    pub fn tell(&self, state: StreamState) {
        (self.sink)(Incoming::State(state));
    }

    /// Hears nothing more.
    pub fn stop(&self) {
        let Some(listening) = self.of.upgrade() else {
            return;
        };
        let mut current = listening.0.borrow_mut();
        if current.as_ref().is_some_and(|s| Rc::ptr_eq(s, &self.sink)) {
            *current = None;
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
    }
}
