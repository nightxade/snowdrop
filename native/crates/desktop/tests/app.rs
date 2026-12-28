//! The whole app, without its window, on a running stand-in for signal-cli.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use common::{Shell, desktop, eventually, on_a_window, runtime};
use futures_util::future::{LocalBoxFuture, ready};
use snowdrop_app::connections::Connection;
use snowdrop_app::{Parts, Snowdrop};
use snowdrop_core::records::{MemoryRecords, Records, save};
use snowdrop_core::services::notifications::Desktop;
use snowdrop_core::services::send::OutgoingDraft;
use snowdrop_core::stores::settings::{Settings, SettingsSchema};
use snowdrop_core::testing::MemoryConfig;
use snowdrop_desktop::SignalCli;
use snowdrop_domain::{ContactId, ConversationId};
use snowdrop_history::{History, Key32};

struct Silent;

impl Desktop for Silent {
    fn show(&self, _tag: &str, _title: &str, _body: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(true))
    }

    fn close(&self, _tag: &str) {}
}

fn friend() -> ConversationId {
    ConversationId::direct(&ContactId::from("22222222-2222-4222-8222-222222222222"))
}

/// The app as a start of the program makes it.
fn start(shell: &Shell, records: &Rc<MemoryRecords>) -> Snowdrop {
    let path: PathBuf = shell.folder.path().join("messages.db");
    let connection = SignalCli {
        worker: shell.worker.clone(),
        service: Arc::clone(&shell.service),
        feed: Rc::clone(&shell.feed),
        scratch: Some(Arc::clone(&shell.scratch)),
        thumbnailer: None,
        history: Rc::new(move || {
            let key = Key32::from_slice(&[7; 32]).unwrap();
            Ok(History::open(&path, &key).unwrap())
        }),
    };
    let connections: Rc<[Box<dyn Connection>]> = Rc::new([Box::new(connection)]);
    let parts = Parts::new(
        runtime(),
        Rc::clone(records) as Rc<dyn Records>,
        Some(Rc::new(MemoryConfig::default())),
        connections,
        Rc::new(Silent),
    );
    Snowdrop::new(parts).unwrap()
}

/// The texts of the open chat.
fn texts(app: &Snowdrop) -> Vec<String> {
    let messages = app.stores.messages.get();
    let window = messages.window(&friend());
    let rows = window.map(|w| w.messages().to_vec()).unwrap_or_default();
    rows.iter().map(|m| m.body.clone()).collect()
}

#[test]
fn messages_come_go_and_are_there_after_a_restart() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let records = Rc::new(MemoryRecords::default());
        let mut settings = Settings::default();
        settings.connection.desktop = desktop();
        save(&*records, &SettingsSchema::default(), &settings).unwrap();
        let app = start(&shell, &records);
        app.start().await.unwrap();
        assert!(app.stores.session.get().is_online());
        app.history.open(&friend()).await;
        eventually("the messages", || texts(&app).len() == 2).await;
        assert_eq!(texts(&app), ["fake message 1", "fake message 2"]);

        let draft = OutgoingDraft::text(friend(), "hello");
        app.send.send(draft).await.unwrap();
        assert_eq!(texts(&app).last().unwrap(), "hello");
        app.close().await;
        drop(app);
        eventually("the end of the subscription", || {
            !shell.written("fake.unsubscribed").is_empty()
        })
        .await;

        let app = start(&shell, &records);
        app.start().await.unwrap();
        app.history.open(&friend()).await;
        // The stand-in writes two more to each new subscription. Nothing is there twice.
        eventually("the new messages", || texts(&app).len() >= 5).await;
        let mut all = texts(&app);
        all.sort();
        let twice = |text: &str| [text.to_owned(), text.to_owned()];
        let mut wanted = Vec::from(twice("fake message 1"));
        wanted.extend(twice("fake message 2"));
        wanted.push("hello".to_owned());
        assert_eq!(all, wanted);
        app.close().await;
        shell.stop().await;
    });
}
