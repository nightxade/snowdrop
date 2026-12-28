//! What there is to do before there are chats.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::rc::Rc;

use common::app::app_on;
use serde_json::json;
use snowdrop_app::Snowdrop;
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::signal_cli::{Installed, Received};
use snowdrop_core::stores::session::Session;
use snowdrop_core::testing::{FakeBackend, FakeSignalCli, TestRuntime};
use snowdrop_view::setup::{
    Arriving, Download, Next, Setup, account_problem, go_back, how_far, is_chosen, path_problem,
    use_account, use_demo, use_program, use_signal,
};

struct World {
    time: TestRuntime,
    app: Rc<Snowdrop>,
    backend: Rc<FakeBackend>,
    care: Rc<FakeSignalCli>,
}

impl World {
    /// The app runs on signal-cli, which the user chose.
    fn new() -> Self {
        let time = TestRuntime::starting_at(common::NOW);
        let care = Rc::<FakeSignalCli>::default();
        let with = Rc::clone(&care);
        let spaces = json!({"spaces":{},"rail":[]});
        let (app, backend) = app_on(&time, &spaces, [], move |parts| {
            parts.signal_cli = Some(with);
        });
        backend.kind.set("signal-cli");
        app.stores.settings.update(|settings| {
            settings.connection.backend = Some("signal-cli".to_owned());
        });
        Self {
            time,
            app,
            backend,
            care,
        }
    }

    fn fail(&self, kind: ErrorKind) {
        let failed = |session: &mut Session| {
            *session = Session::default();
            session.mark_failed(Error::new(kind, "why"));
        };
        self.app.stores.session.update(failed);
    }

    fn setup(&self) -> Option<Setup> {
        Setup::of(&self.app)
    }
}

#[test]
fn the_first_thing_is_to_choose() {
    let mut w = World::new();
    assert_eq!(w.setup(), None);
    let back = go_back(&w.app);
    w.time.block_on(back).unwrap();
    assert_eq!(w.setup(), Some(Setup::Welcome));
    assert!(!is_chosen(&w.app));
    // Signing out forgets the choice before it is done, and shows how it goes.
    w.app.stores.ui.update(|ui| ui.set_signing_out(true));
    assert_eq!(w.setup(), None);
    w.app.stores.ui.update(|ui| ui.set_signing_out(false));

    let chosen = use_signal(&w.app);
    assert_eq!(w.time.block_on(chosen), Ok(Next::Start));
    assert_eq!((w.setup(), is_chosen(&w.app)), (None, true));
    let chosen = use_demo(&w.app);
    assert_eq!(w.time.block_on(chosen), Ok(Next::StartOver));
}

#[test]
fn signal_cli_says_what_it_lacks() {
    let w = World::new();
    w.fail(ErrorKind::NoAccount);
    assert_eq!(w.setup(), Some(Setup::Link));
    w.fail(ErrorKind::AccountRequired);
    assert_eq!(w.setup(), Some(Setup::Account));
    w.fail(ErrorKind::NotInstalled);
    assert_eq!(w.setup(), Some(Setup::Download));
    // Where the user said it is, there is nothing.
    w.app.stores.settings.update(|settings| {
        settings.connection.desktop.binary_path = "/opt/signal-cli".to_owned();
    });
    assert!(matches!(w.setup(), Some(Setup::Missing(Some(_)))));
    w.fail(ErrorKind::Unreachable);
    assert_eq!(w.setup(), None);
    // The demo lacks nothing.
    w.backend.kind.set("mock");
    w.fail(ErrorKind::NoAccount);
    assert_eq!(w.setup(), None);
}

#[test]
fn a_refused_account_is_linked_again_when_the_user_says_so() {
    let w = World::new();
    w.app.stores.ui.update(|ui| ui.set_relinking(true));
    assert_eq!(w.setup(), Some(Setup::Relink));
}

#[test]
fn a_path_is_a_whole_one() {
    assert_eq!(path_problem("  /usr/bin/signal-cli "), None);
    for path in ["", " ", "signal-cli", "~/signal-cli"] {
        assert!(path_problem(path).is_some(), "{path}");
    }
    let mut w = World::new();
    let used = use_program(&w.app, " /usr/bin/signal-cli ");
    w.time.block_on(used).unwrap();
    let settings = w.app.stores.settings.get();
    assert_eq!(
        settings.connection.desktop.binary_path,
        "/usr/bin/signal-cli"
    );
}

#[test]
fn an_account_is_a_number_or_an_id() {
    let id = "9D0652A3-DCC3-4D11-975F-74D61598733F";
    for account in ["+1 (202) 555-0100", "+12025550100", id] {
        assert_eq!(account_problem(account), None, "{account}");
    }
    for account in [
        "202 555 0100",
        "+12",
        "+1202555010012345",
        "+1202555x",
        &id[1..],
    ] {
        let why = account_problem(account).unwrap();
        assert!(why.starts_with("Use international"), "{account}");
    }
    let why = account_problem("  ").unwrap();
    assert!(why.starts_with("Enter the phone number"));

    let mut w = World::new();
    for (typed, kept) in [
        (" +1 (202) 555-0100", "+12025550100"),
        (id, "9d0652a3-dcc3-4d11-975f-74d61598733f"),
    ] {
        let used = use_account(&w.app, typed);
        w.time.block_on(used).unwrap();
        let settings = w.app.stores.settings.get();
        assert_eq!(settings.connection.account.as_deref(), Some(kept));
    }
}

#[test]
fn signal_cli_is_downloaded_and_the_app_connects_through_it() {
    let mut w = World::new();
    let download = Download::of(&w.app).unwrap();
    let about = download.about();
    assert!(
        about.contains(
            "downloads signal-cli 0.14.1 from github.com/AsamK/signal-cli (about 105 MB)"
        ),
        "{about}"
    );
    let done = w.care.downloads.held();
    download.start();
    download.start();
    w.time.settle();
    assert_eq!(w.care.take_asked(), ["install"]);
    let Arriving::Downloading(received) = *download.now.get() else {
        panic!("it is on its way")
    };
    assert_eq!(how_far(received), "26 MB of 105 MB");
    assert_eq!(how_far(Received::default()), "1 MB");

    let connected = w.backend.connect.held();
    let installed = Installed {
        version: None,
        path: "~/signal-cli".to_owned(),
    };
    done.send(Ok(installed)).unwrap();
    w.time.settle();
    assert_eq!(*download.now.get(), Arriving::Starting);
    let error = Error::new(ErrorKind::Unreachable, "no such file");
    connected.send(Err(error)).unwrap();
    w.time.settle();
    let Arriving::Failed { why, detail } = download.now.get().clone() else {
        panic!("it does not start")
    };
    assert!(!why.is_empty());
    assert_eq!(detail.as_deref(), Some("no such file"));
}

#[test]
fn a_download_can_be_given_up_and_tried_again() {
    let mut w = World::new();
    let download = Download::of(&w.app).unwrap();
    let done = w.care.downloads.held();
    download.start();
    w.time.settle();
    download.cancel();
    assert!(w.care.is_cancelled.get());
    done.send(Err(Error::new(ErrorKind::Aborted, "cancelled")))
        .unwrap();
    w.time.settle();
    assert!(matches!(*download.now.get(), Arriving::Failed { .. }));
    download.start();
    w.time.settle();
    assert_eq!(*download.now.get(), Arriving::Starting);
}
