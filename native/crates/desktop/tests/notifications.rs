//! Notifications on their way to the desktop, which may be slow or not there.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use futures_util::future::join_all;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_desktop::{NotificationService, SystemNotifications};
use tokio::runtime;

const LIMIT: Duration = Duration::from_secs(5);

/// Says what it is asked for, and does it once it may.
struct Slow {
    says: Sender<String>,
    may: Receiver<()>,
}

impl Slow {
    fn does(&self, what: String) -> Result<(), String> {
        let is_refused = what.contains("refused");
        self.says.send(what).unwrap();
        self.may.recv_timeout(LIMIT).unwrap();
        if is_refused { Err("no".into()) } else { Ok(()) }
    }
}

impl NotificationService for Slow {
    fn show(&self, tag: &str, title: &str, body: &str) -> Result<(), String> {
        self.does(format!("{tag}: {title}, {body}"))
    }

    fn close(&self, tag: &str) -> Result<(), String> {
        self.does(format!("{tag} closed"))
    }
}

fn slow() -> (SystemNotifications, Receiver<String>, Sender<()>) {
    let (says, said) = channel();
    let (allow, may) = channel();
    (SystemNotifications::new(Slow { says, may }), said, allow)
}

fn wait<T>(answers: impl Future<Output = T>) -> T {
    let here = runtime::Builder::new_current_thread().build().unwrap();
    here.block_on(answers)
}

#[test]
fn while_the_desktop_is_slow_only_the_last_for_each_chat_waits() {
    let (notifications, said, allow) = slow();
    let mut answers = vec![notifications.show("ann", "Ann", "1")];
    assert_eq!(said.recv_timeout(LIMIT).unwrap(), "ann: Ann, 1");
    // It is at the first one now.
    answers.push(notifications.show("ann", "Ann", "2"));
    answers.push(notifications.show("bob", "Bob", "1"));
    answers.push(notifications.show("ann", "Ann", "3"));
    answers.push(notifications.show("cleo", "Cleo", "1"));
    notifications.close("cleo");
    for _ in 0..4 {
        allow.send(()).unwrap();
    }
    assert_eq!(wait(join_all(answers)), [true; 5]);
    let rest = [(); 3].map(|()| said.recv_timeout(LIMIT).unwrap());
    assert_eq!(rest, ["bob: Bob, 1", "ann: Ann, 3", "cleo closed"]);
}

#[test]
fn one_that_was_not_shown_is_told() {
    let (notifications, _said, allow) = slow();
    allow.send(()).unwrap();
    assert!(!wait(notifications.show("ann", "Ann", "refused")));
}
