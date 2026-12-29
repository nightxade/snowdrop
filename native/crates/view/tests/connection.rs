//! What the app is connected to, and the way out of it.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;
use std::time::Duration;

use common::app::{Unopened, app_on};
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::archive::Step;
use snowdrop_core::backend::Feature;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::signal_cli::{Installed, Probed, Source};
use snowdrop_core::stores::settings::DaemonMode;
use snowdrop_core::testing::{FakeBackend, FakeSignalCli, FakeStorage, TestRuntime, message};
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_view::settings::connection::{ConnectionEdits, Mood, Sync, Test};
use snowdrop_view::sign_out::{Flow, leave_demo, restart, sign_out};

struct World {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    care: Rc<FakeSignalCli>,
    storage: Rc<FakeStorage>,
    edits: ConnectionEdits,
}

impl World {
    fn new() -> Self {
        let time = TestRuntime::starting_at(common::NOW);
        let (care, storage) = (Rc::<FakeSignalCli>::default(), Rc::<FakeStorage>::default());
        let (with, kept) = (Rc::clone(&care), Rc::clone(&storage));
        let spaces = json!({"spaces":{},"rail":[]});
        let (app, backend) = app_on(&time, &spaces, [Feature::ContactSync], move |parts| {
            let fake = Rc::clone(&parts.connections);
            parts.connections = Rc::new([Box::new(common::app::Also(fake)), Box::new(Unopened)]);
            parts.signal_cli = Some(with);
            parts.storage = Some(kept);
        });
        let edits = ConnectionEdits::new(&app);
        Self {
            time,
            app,
            backend,
            care,
            storage,
            edits,
        }
    }

    fn with_a_message(&mut self) {
        let one = message("bo", common::NOW);
        let stored = self.app.app().archive.run(|h| h.upsert(one, |_, new| new));
        self.time.block_on(stored).unwrap();
    }

    fn messages(&mut self) -> u64 {
        let chat = message("bo", common::NOW).conversation_id;
        let count = self.app.app().archive.run(move |h| h.count(&chat));
        self.time.block_on(count).unwrap()
    }

    fn apply(&mut self) -> Result<(), String> {
        let applied = self.edits.apply();
        self.time.block_on(applied)
    }
}

fn broken(kind: ErrorKind, detail: &str) -> Error {
    Error::new(kind, detail)
}

#[test]
fn it_tells_what_runs_and_what_would() {
    let mut w = World::new();
    w.edits.open();
    w.time.settle();
    let now = w.edits.now();
    assert_eq!(now.running, ("", ConnectionStatus::Online, "Connected"));
    assert_eq!(now.desktop, None);
    assert!(!now.is_changed);
    w.edits.choose("signal-cli");
    let now = w.edits.now();
    assert!(now.is_changed && now.desktop.is_some());
    assert!(now.question.ends_with("Unsent drafts are kept."));
    let says = now.program.unwrap();
    assert_eq!(says.text, "Snowdrop will run the one on your PATH.");
    assert_eq!(now.installed.unwrap().text, "Not downloaded yet.");

    // Going back is no change.
    w.edits.choose("fake");
    assert!(!w.edits.now().is_changed);
    w.edits.choose("signal-cli");
    w.edits.discard();
    assert_eq!(w.edits.now().backend, "fake");
}

#[test]
fn a_path_is_looked_up_once_it_is_typed() {
    let mut w = World::new();
    w.edits.choose("signal-cli");
    for path in ["/o", "/opt/", " /opt/signal-cli "] {
        w.edits.write_path(path);
        w.time.advance(Duration::from_millis(100));
    }
    assert_eq!(w.care.take_asked(), [""; 0]);
    w.time.advance(Duration::from_millis(200));
    assert_eq!(w.care.take_asked(), [r#"locate "/opt/signal-cli""#]);
    let now = w.edits.now();
    assert_eq!(
        now.program.unwrap().text,
        "Snowdrop will run /opt/signal-cli."
    );
    assert_eq!(now.desktop.unwrap().binary_path, " /opt/signal-cli ");

    w.care
        .lost
        .replace(Some(broken(ErrorKind::NotInstalled, "It is not there.")));
    w.edits.write_path("/nowhere");
    w.time.advance(Duration::from_secs(1));
    assert_eq!(w.edits.now().program.unwrap().mood, Mood::Warning);
}

#[test]
fn a_test_tells_what_answered() {
    let mut w = World::new();
    w.edits.choose("signal-cli");
    let try_it = |w: &mut World, probed: Result<Probed, Error>| {
        w.care.probed.once(probed);
        w.edits.test();
        assert_eq!(w.edits.now().probe, Test::Busy);
        w.time.settle();
        let Test::Done(note) = w.edits.now().probe else {
            panic!("it is done")
        };
        (note.mood, note.text)
    };
    let probed = |accounts, version: Option<&str>, source| {
        Ok(Probed {
            accounts,
            version: version.map(str::to_owned),
            source,
        })
    };
    let good = |text: &str| (Mood::Good, text.to_owned());
    assert_eq!(
        try_it(
            &mut w,
            probed(Some(2), Some("0.14.1"), Some(Source::Downloaded))
        ),
        good("signal-cli 0.14.1 (the signal-cli Snowdrop downloaded) works, with 2 accounts.")
    );
    assert_eq!(
        try_it(&mut w, probed(None, None, None)),
        good("The daemon is running.")
    );
    let (tone, text) = try_it(&mut w, probed(Some(0), Some("0.14.1"), None));
    assert_eq!(tone, Mood::Warning);
    assert!(text.starts_with("signal-cli 0.14.1 works, with no account yet:"));
    let (mood, _) = try_it(&mut w, Err(broken(ErrorKind::Unreachable, "")));
    assert_eq!(mood, Mood::Bad);

    // An answer about what was changed meanwhile counts for nothing.
    let answer = w.care.probed.held();
    w.edits.test();
    w.time.settle();
    w.edits.set_mode(DaemonMode::External);
    answer.send(probed(Some(1), None, None)).unwrap();
    w.time.settle();
    assert_eq!(w.edits.now().probe, Test::NotYet);
}

#[test]
fn signal_cli_is_downloaded_again() {
    let mut w = World::new();
    w.care
        .downloads
        .once(Err(broken(ErrorKind::Unreachable, "")));
    w.edits.download();
    assert_eq!(w.edits.now().installed.unwrap().text, "Downloading…");
    w.time.settle();
    assert_eq!(w.edits.now().installed.unwrap().mood, Mood::Bad);
    w.edits.download();
    w.time.settle();
    let now = w.edits.now();
    assert!(now.download == "Re-download" && !now.is_downloading);
    let text = now.installed.unwrap().text;
    assert_eq!(text, "signal-cli 0.14.1 — ~/signal-cli");
    let kept: Option<Installed> = w.care.installed.borrow().clone();
    assert!(kept.is_some());
}

#[test]
fn contacts_are_asked_for_again() {
    let mut w = World::new();
    assert_eq!(w.edits.now().sync, Some(Sync::Idle));
    w.edits.sync();
    assert_eq!(w.edits.now().sync, Some(Sync::Busy));
    w.time.settle();
    assert_eq!(w.edits.now().sync, Some(Sync::Done));
    assert_eq!(w.backend.take_asked(), ["sync contacts"]);
}

#[test]
fn another_account_takes_the_messages_away_first() {
    let mut w = World::new();
    w.with_a_message();
    w.edits.choose("signal-cli");
    w.edits.write_account(" +12025550123 ");
    assert!(w.edits.now().question.contains("clears"));

    // What fails leaves everything as it was, but for the connection.
    w.app.app().archive.script([Step::Fail]);
    let why = w.apply().unwrap_err();
    assert!(why.starts_with("Couldn’t apply the change: the disk is full. Nothing was saved."));
    assert!(why.ends_with("reload and reconnect."));
    assert!(w.edits.is_cut_off() && w.edits.now().is_changed);
    assert_eq!(w.messages(), 1);
    assert_eq!(w.app.stores.settings.get().connection.backend, None);

    w.apply().unwrap();
    assert_eq!(w.messages(), 0);
    let connection = w.app.stores.settings.get().connection.clone();
    assert_eq!(connection.backend.as_deref(), Some("signal-cli"));
    assert_eq!(connection.desktop.account, "+12025550123");
}

#[test]
fn another_program_leaves_the_messages() {
    let mut w = World::new();
    w.with_a_message();
    w.edits.choose("signal-cli");
    w.edits.write_path("/opt/signal-cli");
    w.apply().unwrap();
    assert_eq!(w.messages(), 1);
    assert!(!w.edits.is_cut_off());
}

/// Signed in, with something kept of a chat.
fn signed_in(w: &World) {
    w.app.stores.settings.update(|settings| {
        settings.connection.backend = Some("fake".to_owned());
        settings.connection.account = Some("me".to_owned());
    });
    let chat = ConversationId::group("walks");
    w.app
        .stores
        .local
        .update(|local| local.set_pinned(&chat, true));
}

#[test]
fn signing_out_clears_the_account_and_names_what_is_left() {
    let mut w = World::new();
    w.with_a_message();
    signed_in(&w);
    assert_eq!(Flow::of(&w.app), Flow::Account);
    w.storage.stays.replace(vec!["~/keys: denied".to_owned()]);
    w.storage.take_asked();
    let done = sign_out(&w.app);
    assert_eq!(w.time.block_on(done).unwrap(), ["~/keys: denied"]);
    assert_eq!(w.storage.take_asked(), ["sign out"]);
    let connection = w.app.stores.settings.get().connection.clone();
    assert_eq!((connection.backend, connection.account), (None, None));
    // The Welcome screen waits until the app starts again.
    assert!(w.app.stores.ui.get().signing_out());
    assert_eq!(w.messages(), 0);
    w.time.block_on(restart(&w.app)).unwrap();
    assert_eq!(w.storage.take_asked(), ["restart"]);
}

#[test]
fn a_sign_out_that_fails_leaves_the_user_signed_in() {
    let mut w = World::new();
    w.with_a_message();
    signed_in(&w);
    w.storage
        .broken
        .replace(Some(broken(ErrorKind::Internal, "no luck")));
    let done = sign_out(&w.app);
    assert_eq!(w.time.block_on(done).unwrap_err(), "no luck");
    let connection = w.app.stores.settings.get().connection.clone();
    assert_eq!(connection.backend.as_deref(), Some("fake"));
    assert_eq!(connection.account.as_deref(), Some("me"));
    assert!(!w.app.stores.ui.get().signing_out());
    assert!(w.app.is_saving());
    assert_eq!(w.messages(), 1);
}

#[test]
fn leaving_the_demo_forgets_only_the_choice() {
    let mut w = World::new();
    signed_in(&w);
    let done = leave_demo(&w.app);
    w.time.block_on(done).unwrap();
    let connection = w.app.stores.settings.get().connection.clone();
    assert_eq!(connection.backend, None);
    assert_eq!(connection.account.as_deref(), Some("me"));
    assert_eq!(w.storage.take_asked(), [""; 0]);
}
