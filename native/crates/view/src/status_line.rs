//! The line at the bottom of the boxed layout: the open chat, what is unread and the connection.

use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::unread::UnreadTotal;
use snowdrop_core::stores::session::Session;
use snowdrop_core::{Store, Subscription};
use snowdrop_domain::conversation::ConnectionStatus;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub chat: String,
    pub unread: String,
    pub link: &'static str,
}

/// Quiet about whom the user writes to.
impl fmt::Debug for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Status")
            .field("unread", &self.unread)
            .field("link", &self.link)
            .finish_non_exhaustive()
    }
}

pub struct StatusLine {
    pub says: Store<Status>,
    _unread: UnreadTotal,
    _watching: Vec<Subscription>,
}

impl fmt::Debug for StatusLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatusLine").finish_non_exhaustive()
    }
}

/// The title of the open chat.
fn open_chat(app: &Snowdrop) -> String {
    let ui = app.stores.ui.get();
    let conversations = app.stores.conversations.get();
    let chat = ui.selected().and_then(|chat| conversations.get(chat));
    chat.map_or("no conversation", |chat| &chat.title)
        .to_owned()
}

fn link(session: &Session) -> &'static str {
    match session.link() {
        ConnectionStatus::Online => "online",
        ConnectionStatus::Connecting => "connecting…",
        ConnectionStatus::Offline => "offline",
        ConnectionStatus::Error => "connection error",
    }
}

fn change(says: &Store<Status>, with: impl FnOnce(&mut Status)) {
    let mut next = says.get().clone();
    with(&mut next);
    if *says.get() != next {
        says.update(|says| *says = next);
    }
}

impl StatusLine {
    pub fn new(app: &Rc<Snowdrop>) -> Self {
        let says = Store::new(Status::default());
        let into = says.clone();
        let unread = UnreadTotal::new(app.app().runtime.clone(), &app.stores, move |total| {
            change(&into, |says| {
                says.unread = format!("{} unread", total.count);
            });
        });
        let titles = || {
            let (into, app) = (says.clone(), Rc::downgrade(app));
            move || {
                if let Some(app) = app.upgrade() {
                    let title = open_chat(&app);
                    change(&into, |says| says.chat = title);
                }
            }
        };
        let now = titles();
        now();
        let into = says.clone();
        let stores = &app.stores;
        let watching = vec![
            stores.ui.watch(|ui| ui.selected().cloned(), move |_| now()),
            stores.conversations.subscribe(titles()),
            stores
                .session
                .watch(link, move |now| change(&into, |says| says.link = now)),
        ];
        Self {
            says,
            _unread: unread,
            _watching: watching,
        }
    }
}
