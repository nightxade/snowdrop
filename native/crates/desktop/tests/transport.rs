//! signal-cli through the shell: its real service, running the project's stand-in for signal-cli.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Heard, Shell, desktop, eventually, on_a_window, quiet};
use serde_json::{Value, json};
use snowdrop_core::error::{ErrorKind, Outcome};
use snowdrop_core::stores::settings::{DaemonMode, DesktopConnection};
use snowdrop_desktop::{Notice, ShellTransport};
use snowdrop_shell::error::ErrorKind as ShellKind;
use snowdrop_shell::service::StreamState as ShellState;
use snowdrop_signal_cli::params::Params;
use snowdrop_signal_cli::transport::{Sink, Stream, Transport};

const ACCOUNT: &str = "+15550001";
const LIMIT: Duration = Duration::from_secs(10);

fn subscribe(to: &ShellTransport, resume_from: &str, sink: Sink) -> Box<dyn Stream> {
    to.subscribe(Some(ACCOUNT.to_owned()), resume_from.to_owned(), sink)
}

fn params(value: Value) -> Option<Params> {
    match value {
        Value::Object(params) => Some(params),
        _ => None,
    }
}

fn external() -> DesktopConnection {
    DesktopConnection {
        mode: DaemonMode::External,
        ..desktop()
    }
}

// Requests

#[test]
fn a_request_brings_the_whole_reply() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let transport = shell.connected().await;
        let reply = transport.request("listAccounts", None, LIMIT).await;
        assert_eq!(reply.unwrap()["result"][0]["number"], ACCOUNT);
        // An error reply is a reply too.
        let reply = transport.request("listGroups", None, LIMIT).await.unwrap();
        assert_eq!(reply["error"]["code"], -32602);
        shell.stop().await;
    });
}

#[test]
fn failures_keep_their_kind_and_what_may_have_happened() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, r#"{"hang":["listContacts"]}"#);
        let missing = DesktopConnection {
            binary_path: "/nowhere/signal-cli".to_owned(),
            ..desktop()
        };
        let error = shell.transport(&missing).check().await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::NotInstalled);
        let early = shell.transport(&desktop());
        let error = early.request("listAccounts", None, LIMIT).await;
        let error = error.unwrap_err();
        assert_eq!(
            (error.kind, error.outcome, error.transient),
            (ErrorKind::Unreachable, Outcome::Unknown, true)
        );
        let transport = shell.connected().await;
        // One that no part of the app may ask for.
        let error = transport.request("unregister", None, LIMIT).await;
        assert_eq!(error.unwrap_err().kind, ErrorKind::Config);
        let (short, asked) = (Duration::from_millis(50), Instant::now());
        let error = transport.request("listContacts", None, short).await;
        let error = error.unwrap_err();
        assert_eq!(
            (error.kind, error.outcome),
            (ErrorKind::Timeout, Outcome::MaybeSent)
        );
        assert!(asked.elapsed() < Duration::from_secs(20));
        shell.stop().await;
    });
}

#[test]
fn a_request_nobody_waits_for_is_stopped_in_the_shell() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, r#"{"hang":["listContacts"]}"#);
        let transport = shell.connected().await;
        let idle = Arc::strong_count(&shell.service);
        let request = transport.request("listContacts", None, Duration::from_secs(600));
        let waited = tokio::time::timeout(Duration::from_millis(100), request).await;
        assert!(waited.is_err());
        // What ran it held the service.
        eventually("the request to stop", || {
            Arc::strong_count(&shell.service) == idle
        })
        .await;
        // The connection is fine.
        let reply = transport.request("listAccounts", None, LIMIT).await;
        assert!(reply.is_ok());
        shell.stop().await;
    });
}

#[test]
fn a_restart_brings_up_another_process() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let transport = shell.connected().await;
        // Checking again keeps the one there is.
        transport.check().await.unwrap();
        assert_eq!(shell.written("fake.starts").lines().count(), 1);
        transport.restart().await.unwrap();
        assert_eq!(shell.written("fake.starts").lines().count(), 2);
        shell.stop().await;
    });
}

// The event stream

#[test]
fn a_subscription_brings_what_arrives_in_order_until_it_is_dropped() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let transport = shell.connected().await;
        let heard = Heard::default();
        let stream = subscribe(&transport, "", heard.sink());
        eventually("the messages", || heard.has("fake message 2")).await;
        eventually("the stream to open", || heard.has("open")).await;
        // The shell may hand on the first message before it says that the stream is open.
        let (open, lines): (Vec<_>, Vec<_>) = heard.take().into_iter().partition(|l| l == "open");
        assert_eq!(lines, ["connecting 0", "fake message 1", "fake message 2"]);
        assert_eq!(open.len(), 1);
        drop(stream);
        eventually("the end of it in signal-cli", || {
            shell.written("fake.unsubscribed") == "0\n"
        })
        .await;
        assert!(heard.take().is_empty());
        shell.stop().await;
    });
}

#[test]
fn what_was_not_stored_comes_again() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let transport = shell.connected().await;
        let heard = Heard::default();
        let _first = subscribe(&transport, "", heard.sink());
        eventually("the messages", || heard.has("fake message 2")).await;
        heard.take();
        let cursors = heard.cursors.take();
        // Each takes over the one before, so that signal-cli has nothing new to say.
        let again = async |resume_from: &str| {
            let stream = subscribe(&transport, resume_from, heard.sink());
            eventually("the stream to open", || heard.has("open")).await;
            (heard.take(), stream)
        };
        let (lines, _second) = again(&cursors[0]).await;
        assert_eq!(lines, ["connecting 0", "fake message 2", "open"]);
        transport.acknowledge(&cursors[0]);
        // From the start, and still not the stored one.
        let (lines, _third) = again("").await;
        assert_eq!(lines, ["connecting 0", "fake message 2", "open"]);
        shell.stop().await;
    });
}

#[test]
fn a_subscription_that_cannot_start_is_tried_again_ever_later() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, r#"{"messages":0}"#);
        let transport = shell.transport(&desktop());
        let heard = Heard::default();
        let stream = subscribe(&transport, "", heard.sink());
        // It is trying already: that does not count for the wait after it.
        stream.reconnect_now();
        let mut waited = Vec::new();
        for _ in 0..7 {
            eventually("the next wait", || shell.held.waits() == 1).await;
            waited.extend(shell.held.release().iter().map(Duration::as_secs));
        }
        assert_eq!(waited, [1, 2, 5, 10, 30, 30, 30]);
        eventually("the next wait", || shell.held.waits() == 1).await;
        let lines = heard.take();
        assert_eq!(
            lines[..4],
            ["connecting 0", "waiting 0", "connecting 1", "waiting 1"]
        );

        // Asked to, it does not wait.
        transport.check().await.unwrap();
        stream.reconnect_now();
        eventually("the stream to open", || heard.has("open")).await;
        shell.stop().await;
    });
}

#[test]
fn one_dropped_while_it_waits_never_tries_again() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let transport = shell.transport(&desktop());
        let heard = Heard::default();
        let stream = subscribe(&transport, "", heard.sink());
        eventually("the wait", || heard.has("waiting 0")).await;
        drop(stream);
        heard.take();
        transport.check().await.unwrap();
        shell.held.release();
        quiet().await;
        assert!(heard.take().is_empty());
        assert!(shell.written("fake.unsubscribed").is_empty());
        shell.stop().await;
    });
}

#[test]
fn one_dropped_while_it_starts_is_ended_in_signal_cli_too() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, r#"{"delayMs":{"subscribeReceive":100}}"#);
        let transport = shell.connected().await;
        let heard = Heard::default();
        let stream = subscribe(&transport, "", heard.sink());
        eventually("the start", || heard.has("connecting 0")).await;
        drop(stream);
        eventually("the end of it", || {
            !shell.written("fake.unsubscribed").is_empty()
        })
        .await;
        assert_eq!(heard.take(), ["connecting 0"]);
        shell.stop().await;
    });
}

#[test]
fn letting_go_of_an_old_subscription_leaves_the_new_one_alone() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, r#"{"messages":0}"#);
        let transport = shell.connected().await;
        let (old, new) = (Heard::default(), Heard::default());
        let first = subscribe(&transport, "", old.sink());
        eventually("the first to open", || old.has("open")).await;
        let _second = subscribe(&transport, "", new.sink());
        eventually("the second to open", || new.has("open")).await;
        drop(first);
        quiet().await;
        assert!(shell.written("fake.unsubscribed").is_empty());
        shell.sink.state(&ShellState::Connecting { attempt: 3 });
        eventually("the news", || new.has("connecting 3")).await;
        assert!(!old.has("connecting 3"));
        shell.stop().await;
    });
}

#[test]
fn the_stream_can_be_dropped_by_who_hears_that_it_failed() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, r#"{"messages":0}"#);
        let transport = shell.connected().await;
        let heard = Heard::default();
        let stream = Rc::new(RefCell::new(None));
        let (sink, held) = (heard.sink(), Rc::clone(&stream));
        let told = heard.clone();
        let subscription = subscribe(
            &transport,
            "",
            Rc::new(move |incoming| {
                sink(incoming);
                if told.has("failed") {
                    held.take();
                }
            }),
        );
        stream.replace(Some(subscription));
        eventually("the stream to open", || heard.has("open")).await;
        let failed = |kind| ShellState::Failed {
            error_kind: kind,
            message: "gone".to_owned(),
        };
        // The user has to unlock first: to the backend that is a matter of settings.
        shell.sink.state(&failed(ShellKind::StorageLocked));
        shell.sink.state(&failed(ShellKind::NotInstalled));
        eventually("the failure", || heard.has("failed")).await;
        quiet().await;
        assert_eq!(heard.failed.get(), Some(ErrorKind::Config));
        assert_eq!(heard.take(), ["connecting 0", "open", "failed"]);
        shell.stop().await;
    });
}

#[test]
fn notices_reach_the_window() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let seen: Rc<RefCell<Vec<Notice>>> = Rc::default();
        let into = Rc::clone(&seen);
        let _watch = shell
            .feed
            .notices()
            .subscribe(move |notice| into.borrow_mut().push(notice.clone()));
        shell.sink.notice("Switched", "It worked.");
        eventually("the notice", || !seen.borrow().is_empty()).await;
        assert_eq!(seen.borrow()[0].title, "Switched");
        assert_eq!(seen.borrow()[0].body, "It worked.");
    });
}

// Files

#[test]
fn a_big_file_waits_in_the_shells_folder() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let transport = shell.connected().await;
        let path = transport.stage(b"a film", "film.mp4").await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a film");
        assert_eq!(transport.read(Path::new(&path)).await.unwrap(), b"a film");
        let send = |file: &str| {
            params(json!({"account": ACCOUNT, "recipient": ["+15550002"], "attachment": [file]}))
        };
        // That path may go to signal-cli, and no other.
        let reply = transport.request("send", send(&path), LIMIT).await;
        assert!(reply.unwrap()["result"].is_object());
        let reply = transport
            .request("send", send("/etc/hostname"), LIMIT)
            .await;
        assert_eq!(reply.unwrap_err().kind, ErrorKind::Config);
        transport.unstage(&path);
        eventually("the file to go", || !Path::new(&path).exists()).await;
        let gone = transport.read(Path::new(&path)).await.unwrap_err();
        assert_eq!(gone.kind, ErrorKind::User);
        shell.stop().await;
    });
}

#[test]
fn another_ones_signal_cli_gets_no_files_and_keeps_its_own() {
    on_a_window(|worker| async {
        let shell = Shell::new(worker, "{}");
        let (ours, other) = (shell.transport(&desktop()), shell.transport(&external()));
        assert_eq!(ours.resume_scope(), "desktop");
        assert_eq!(other.resume_scope(), "desktop-external");
        assert!(ours.relink().is_some() && other.relink().is_none());
        let error = other.stage(b"a film", "film.mp4").await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unsupported);
    });
}
