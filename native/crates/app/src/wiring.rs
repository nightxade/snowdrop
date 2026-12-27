//! How the services know of each other.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use snowdrop_core::error::Result;
use snowdrop_core::records::Records;
use snowdrop_core::services::account_snapshot::AccountSnapshot;
use snowdrop_core::services::attachment_cleanup::AttachmentCleanup;
use snowdrop_core::services::deleted_messages::DeletedMessages;
use snowdrop_core::services::early::Early;
use snowdrop_core::services::history::{HistoryService, Limits};
use snowdrop_core::services::history_import::{HistoryImportService, ImportParts, Pace};
use snowdrop_core::services::identities::IdentityService;
use snowdrop_core::services::message_requests::{MessageRequestService, RequestHooks};
use snowdrop_core::services::notifications::{Desktop, NotificationService};
use snowdrop_core::services::post_connect::{PostConnect, Stage};
use snowdrop_core::services::read_state::ReadState;
use snowdrop_core::services::send::{IdentityBlocked, SendService};
use snowdrop_core::services::sent_markers::SentMarkers;
use snowdrop_core::services::sync::{self, Sync};
use snowdrop_core::services::{App, Stores};
use snowdrop_core::stores::spaces::Spaces;
use snowdrop_core::stores::ui::{Modal, Ui};
use snowdrop_core::{Store, Subscription, Timer};
use snowdrop_domain::ConversationId;
use snowdrop_domain::ids::Millis;
use snowdrop_plugins::Slots;

use crate::connections::AfterConnect;
use crate::follow::open_chat_follows_its_space;
use crate::saved::{Saved, scope_of};
use crate::unique;

/// How long after a change the chats shown are saved, for a start with a refused account.
const SNAPSHOT_DELAY: Duration = Duration::from_secs(30);

pub(crate) struct Wiring<'a> {
    pub app: &'a Rc<App>,
    pub records: &'a Rc<dyn Records>,
    pub spaces: &'a Store<Spaces>,
    pub saved: &'a Saved,
    pub kind: &'static str,
}

pub(crate) struct Services {
    app: Rc<App>,
    spaces: Store<Spaces>,
    saved: Saved,
    cleanup: AttachmentCleanup,
    snapshot: AccountSnapshot,
    steps: PostConnect,
    pub sync: Sync,
    pub send: Rc<SendService>,
    pub history: HistoryService,
    pub import: HistoryImportService,
    pub requests: MessageRequestService,
    pub identities: IdentityService,
    pub notifications: Rc<NotificationService>,
    pub beside: Rc<RefCell<Vec<Subscription>>>,
}

/// What answering a message request does elsewhere.
struct Answered {
    reads: ReadState,
    /// It works with what holds this.
    send: Weak<SendService>,
    ui: Store<Ui>,
}

impl RequestHooks for Answered {
    fn send_held_receipts(&self, chat: ConversationId) -> LocalBoxFuture<'static, Result<()>> {
        let reads = self.reads.clone();
        async move {
            reads.send_held_back(&chat).await?.settled().await;
            Ok(())
        }
        .boxed_local()
    }

    fn conversation_deleted(&self, chat: &ConversationId) {
        if let Some(send) = self.send.upgrade() {
            send.forget_chat(chat);
        }
        self.ui.update(|ui| ui.forget_conversation(chat));
    }
}

impl Wiring<'_> {
    /// The name of the account's records, as the settings have the account now.
    fn scope(&self) -> impl Fn() -> String + 'static {
        let (kind, settings) = (self.kind, self.app.stores.settings.clone());
        move || scope_of(kind, &settings.get().connection).to_string()
    }

    pub fn services(&self, slots: &Slots, desktop: Rc<dyn Desktop>) -> Services {
        let app = self.app;
        let records = || Rc::clone(self.records);
        let boosts = slots.clone();
        let early: Rc<Early> = Rc::default();
        let deleted = DeletedMessages::new(records(), self.scope(), app.runtime.clone());
        let cleanup = AttachmentCleanup::new(Rc::clone(app));
        let identities = IdentityService::new(Rc::clone(app));
        let snapshot = AccountSnapshot::new(&app.stores, records(), self.scope());
        let steps = PostConnect::default();
        let parts = sync::Parts {
            early: Rc::clone(&early),
            deleted: deleted.clone(),
            cleanup: cleanup.clone(),
            identities: identities.clone(),
            snapshot: snapshot.clone(),
            steps: steps.clone(),
        };
        let sync = Sync::new(Rc::clone(app), parts, fastrand::f64);
        let send = Rc::new(SendService::new(
            Rc::clone(app),
            sync.clone(),
            SentMarkers::new(records(), self.scope()),
            Rc::new(slots.clone()),
            || unique("msg"),
        ));
        let requests = MessageRequestService::new(
            Rc::clone(app),
            deleted.clone(),
            cleanup.clone(),
            self.spaces.clone(),
            Rc::new(Answered {
                reads: sync.reads().clone(),
                send: Rc::downgrade(&send),
                ui: app.stores.ui.clone(),
            }),
        );
        sync.answer_requests_with(requests.clone());
        let expiry = sync.expiry().clone();
        let history = HistoryService::new(
            Rc::clone(app),
            Rc::clone(&early),
            deleted.clone(),
            {
                let runtime = app.runtime.clone();
                move || expiry.note_expiry(runtime.now())
            },
            Limits::default(),
        );
        let import = HistoryImportService::new(
            Rc::clone(app),
            ImportParts {
                early,
                deleted,
                records: records(),
                scope: Box::new(self.scope()),
                reads: sync.reads().clone(),
                history: history.clone(),
            },
            Pace::default(),
        );
        let notifications = NotificationService::new(
            Rc::clone(app),
            self.spaces.clone(),
            sync.news().clone(),
            desktop,
            Box::new(move |message| boosts.boost(message)),
        );
        Services {
            app: Rc::clone(app),
            spaces: self.spaces.clone(),
            saved: self.saved.clone(),
            cleanup,
            snapshot,
            steps,
            sync,
            send,
            history,
            import,
            requests,
            identities,
            notifications: Rc::new(notifications),
            beside: Rc::default(),
        }
    }
}

impl Services {
    /// What follows every connect. The order is that of the app before this one.
    pub fn add_steps(&self, after_connect: Option<AfterConnect>) {
        let now = |act: Box<dyn Fn()>| {
            move || {
                act();
                ready(Ok(())).boxed_local()
            }
        };
        let steps = &self.steps;
        let notifications = Rc::clone(&self.notifications);
        steps.add(
            Stage::BeforeLive,
            "notifications",
            now(Box::new(move || notifications.start())),
        );
        // It goes on beside everything else, for as long as it takes.
        let import = self.import.clone();
        steps.add(
            Stage::AfterReady,
            "history import",
            now(Box::new(move || drop(import.start()))),
        );
        let send = Rc::downgrade(&self.send);
        steps.add(Stage::AfterReady, "outbox restore", move || {
            let send = send.upgrade();
            async move {
                match send {
                    Some(send) => send.restore_outbox().await,
                    None => Ok(()),
                }
            }
            .boxed_local()
        });
        let cleanup = self.cleanup.clone();
        steps.add(
            Stage::AfterReady,
            "attachment cleanup",
            now(Box::new(move || cleanup.retry())),
        );
        let requests = self.requests.clone();
        steps.add(Stage::AfterReady, "message request deletes", move || {
            let requests = requests.clone();
            async move {
                requests.finish_deletes().await;
                Ok(())
            }
            .boxed_local()
        });
        if let Some(after_connect) = after_connect {
            let (stores, spaces) = (self.app.stores.clone(), self.spaces.clone());
            let beside = Rc::clone(&self.beside);
            steps.add(
                Stage::AfterReady,
                "the connection's own",
                now(Box::new(move || {
                    beside.replace(after_connect(&stores, &spaces));
                })),
            );
        }
    }

    /// What one part does when another changes.
    pub fn watch(&self, last_input: &Rc<Cell<Option<Millis>>>) -> Vec<Subscription> {
        let stores = &self.app.stores;
        let mut watching = vec![
            open_chat_follows_its_space(stores, &self.spaces),
            self.note_where_reading_starts(),
            self.review_changed_safety_numbers(Rc::clone(last_input)),
        ];
        watching.extend(self.load_open_chat(stores));
        watching.extend(self.save_snapshots(stores));
        watching
    }

    /// From the moment a chat is selected, before its list is drawn: that is where it opens.
    fn note_where_reading_starts(&self) -> Subscription {
        let history = self.history.clone();
        let selected = |ui: &Ui| ui.selected().cloned();
        self.app.stores.ui.watch(selected, move |chat| {
            if let Some(chat) = chat {
                history.snapshot_unread_marker(chat);
            }
        })
    }

    /// Every way to open a chat ends in the store: from there it is loaded, and the mark the user
    /// put on it as unread comes off. A chat that was open before the first sync waits for it.
    fn load_open_chat(&self, stores: &Stores) -> [Subscription; 2] {
        let loaded: Rc<RefCell<Option<ConversationId>>> = Rc::default();
        let (now, runtime) = (stores.clone(), self.app.runtime.clone());
        let history = self.history.clone();
        let load = Rc::new(move || {
            let synced = now.session.get().phase().is_synced();
            let open = now.ui.get().selected().filter(|_| synced).cloned();
            if *loaded.borrow() == open {
                return;
            }
            loaded.replace(open.clone());
            if let Some(chat) = open {
                now.local.update(|l| l.set_marked_unread(&chat, false));
                runtime.spawn(history.open(&chat)).detach();
            }
        });
        let also = Rc::clone(&load);
        [
            stores.ui.subscribe(move || load()),
            stores.session.subscribe(move || also()),
        ]
    }

    /// The dialog opens only for the chat on screen, and only if the user has not pressed anything
    /// since the send: it would take the focus from what they are doing. Otherwise the failed
    /// message has a button for it.
    fn review_changed_safety_numbers(&self, last_input: Rc<Cell<Option<Millis>>>) -> Subscription {
        let (identities, ui) = (self.identities.clone(), self.app.stores.ui.clone());
        self.send.identity_blocked().subscribe(move |blocked| {
            let IdentityBlocked {
                chat,
                nonce,
                contacts,
                started_at,
            } = blocked.clone();
            identities.note_untrusted(&contacts);
            let is_open = ui.get().selected() == Some(&chat);
            if !is_open || last_input.get().is_some_and(|at| at > started_at) {
                return;
            }
            ui.update(|ui| {
                ui.open_modal(Modal::SafetyNumberChange {
                    chat,
                    nonce,
                    contacts,
                });
            });
        })
    }

    /// Only an account that can be linked again after a refusal has a use for them.
    fn save_snapshots(&self, stores: &Stores) -> [Subscription; 2] {
        let soon: Rc<RefCell<Option<Timer>>> = Rc::default();
        let (app, saved) = (Rc::clone(&self.app), self.saved.clone());
        let snapshot = self.snapshot.clone();
        let changed = Rc::new(move || {
            if soon.borrow().is_some() || !app.backend.can_relink() {
                return;
            }
            let (gone_off, snapshot, saved) =
                (Rc::downgrade(&soon), snapshot.clone(), saved.clone());
            let timer = app.runtime.after(SNAPSHOT_DELAY, move || {
                if let Some(soon) = gone_off.upgrade() {
                    soon.take();
                }
                if saved.is_saving() {
                    snapshot.save();
                }
            });
            soon.replace(Some(timer));
        });
        let also = Rc::clone(&changed);
        [
            stores.contacts.subscribe(move || changed()),
            stores.conversations.subscribe(move || also()),
        ]
    }
}
