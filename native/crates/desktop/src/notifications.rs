//! The notifications of this computer's desktop.

use std::collections::VecDeque;
use std::fmt;
use std::iter;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use snowdrop_core::services::notifications::Desktop;
use snowdrop_shell::notifications::Notifications;

/// Shows and closes them, however long that takes.
pub trait NotificationService: Send + 'static {
    /// In place of the one with the same `tag`.
    fn show(&self, tag: &str, title: &str, body: &str) -> Result<(), String>;
    fn close(&self, tag: &str) -> Result<(), String>;
}

impl NotificationService for Notifications {
    fn show(&self, tag: &str, title: &str, body: &str) -> Result<(), String> {
        Self::show(self, tag.to_owned(), title.to_owned(), body.to_owned())
    }

    fn close(&self, tag: &str) -> Result<(), String> {
        Self::close(self, tag.to_owned())
    }
}

enum Wish {
    Show {
        title: String,
        body: String,
        answer: oneshot::Sender<bool>,
    },
    Close,
}

struct Asked {
    tag: String,
    wish: Wish,
}

/// Asks the service on a thread of its own, one after the other: it may be slow, and must not hold
/// up the window.
pub struct SystemNotifications(Sender<Asked>);

impl fmt::Debug for SystemNotifications {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SystemNotifications")
    }
}

impl SystemNotifications {
    pub fn new(service: impl NotificationService) -> Self {
        let (ask, asked) = channel();
        let started = thread::Builder::new()
            .name("notifications".into())
            .spawn(move || work(&service, &asked));
        if let Err(error) = started {
            log::warn!("there will be no notifications: {error}");
        }
        Self(ask)
    }

    fn ask(&self, tag: &str, wish: Wish) {
        let tag = tag.to_owned();
        // With nobody there the answer is dropped, which says as much.
        let _ = self.0.send(Asked { tag, wish });
    }
}

fn work(service: &impl NotificationService, asked: &Receiver<Asked>) {
    while let Ok(first) = asked.recv() {
        let mut waiting: VecDeque<_> = iter::once(first).chain(asked.try_iter()).collect();
        while let Some(Asked { tag, wish }) = waiting.pop_front() {
            // More came for the same chat while the service was slow: only the last counts.
            if !waiting.iter().any(|later| later.tag == tag) {
                carry_out(service, &tag, wish);
            } else if let Wish::Show { answer, .. } = wish {
                // Nothing failed.
                let _ = answer.send(true);
            }
        }
    }
}

fn carry_out(service: &impl NotificationService, tag: &str, wish: Wish) {
    let (done, answer) = match wish {
        Wish::Show {
            title,
            body,
            answer,
        } => (service.show(tag, &title, &body), Some(answer)),
        Wish::Close => (service.close(tag), None),
    };
    if let Err(error) = &done {
        log::warn!("the desktop's notifications failed: {error}");
    }
    if let Some(answer) = answer {
        // Nobody has to be waiting.
        let _ = answer.send(done.is_ok());
    }
}

impl Desktop for SystemNotifications {
    fn show(&self, tag: &str, title: &str, body: &str) -> LocalBoxFuture<'static, bool> {
        let (answer, answered) = oneshot::channel();
        let (title, body) = (title.to_owned(), body.to_owned());
        self.ask(
            tag,
            Wish::Show {
                title,
                body,
                answer,
            },
        );
        answered.map(|taken| taken.unwrap_or(false)).boxed_local()
    }

    fn close(&self, tag: &str) {
        self.ask(tag, Wish::Close);
    }
}
