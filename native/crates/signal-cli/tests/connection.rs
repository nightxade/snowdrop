//! Connecting, staying connected, and what stops when a connection ends.

#![allow(
    clippy::needless_pass_by_value,
    reason = "fixtures read better by value"
)]

mod fake;

use fake::*;
use serde_json::{Value, json};
use snowdrop_core::backend::{ChatBackend, Event, Feature};
use snowdrop_core::{Error, ErrorKind, Outcome};
use snowdrop_domain::conversation::ConnectionStatus;
use snowdrop_signal_cli::storage_keys::BROUGHT_OVER_KEY;
use snowdrop_signal_cli::{Values, transport::StreamState};

#[test]
fn connecting_subscribes_before_the_groups_are_listed_and_picks_the_account() {
    let mut kit = kit();
    let fake = kit.fake.clone();
    kit.fake.on_with("listGroups", move |_| {
        assert_eq!(fake.streams.get(), 1, "the stream is open first");
        Reply::Result(json!([]))
    });
    kit.connect().expect("connects");
    assert_eq!(kit.backend.status(), ConnectionStatus::Connecting);
    kit.open();
    assert_eq!(kit.backend.status(), ConnectionStatus::Online);
    assert_eq!(
        kit.fake.subscriptions.borrow().as_slice(),
        [(Some(ME.to_owned()), String::new())]
    );
    assert_eq!(kit.selected.borrow().as_slice(), [ME]);
    assert_eq!(kit.fake.last("listGroups"), json!({ "account": ME }));
    assert_eq!(kit.fake.last("version"), Value::Null);
    assert!(kit.fake.methods().contains(&"listContacts".to_owned()));
    let features = kit.backend.features();
    assert!(features.has(Feature::Groups) && features.has(Feature::ReadSync));
    assert!(kit.take_events().contains(&Event::FeaturesChanged));
}

#[test]
fn features_follow_the_version_and_what_the_transport_carries() {
    let mut old = kit();
    old.fake
        .reply("version", Reply::Error(-32601, "no such method"));
    old.connect()
        .expect("a daemon without `version` still connects");
    assert!(!old.backend.features().has(Feature::ReadSync));
    assert!(old.backend.features().has(Feature::Pins));

    let mut quiet = kit();
    quiet.fake.quiet.set(true);
    quiet.connect().expect("connects");
    let features = quiet.backend.features();
    assert!(!features.has(Feature::CatchingUpSignal) && !features.has(Feature::OrderedCatchingUp));
    assert!(features.has(Feature::ReadSync));
}

#[test]
fn the_wanted_account_is_picked_among_several_and_else_the_first() {
    let rows = json!([
        { "number": "+15550999", "aci": BOB },
        { "number": MY_NUMBER, "aci": ME },
    ]);
    for (wanted, id) in [(Some(MY_NUMBER), MY_NUMBER), (Some(ME), ME), (None, BOB)] {
        let fake = Fake::default();
        defaults(&fake);
        fake.on("listAccounts", rows.clone());
        let mut kit = kit_of(fake, wanted);
        kit.connect().expect("connects");
        assert_eq!(kit.selected.borrow().as_slice(), [id]);
        assert_eq!(kit.fake.last("listGroups"), json!({ "account": id }));
    }
}

#[test]
fn a_daemon_of_one_account_needs_to_be_told_which_and_gets_no_account_parameter() {
    let mut without = kit();
    without
        .fake
        .reply("listAccounts", Reply::Error(-32601, "no"));
    let error = without.connect().expect_err("which account?");
    assert_eq!(error.kind, ErrorKind::AccountRequired);
    assert_eq!(without.backend.status(), ConnectionStatus::Error);

    let fake = Fake::default();
    defaults(&fake);
    fake.reply("listAccounts", Reply::Error(-32601, "no"));
    let mut kit = kit_of(fake, Some(MY_NUMBER));
    kit.connect().expect("connects");
    assert_eq!(kit.fake.last("listGroups"), Value::Null);
    assert_eq!(kit.fake.subscriptions.borrow()[0].0, None);
}

#[test]
fn an_account_that_does_not_load_is_asked_for_again_with_restarts() {
    let fake = Fake::default();
    defaults(&fake);
    fake.on("listAccounts", json!([]));
    let mut kit = kit_of(fake, Some(MY_NUMBER));
    let error = kit.connect().expect_err("never loads");
    assert_eq!(error.kind, ErrorKind::AccountUnavailable);
    assert_eq!(kit.fake.count("listAccounts"), 5);
    assert_eq!(kit.fake.restarts.get(), 4);

    let fake = Fake::default();
    defaults(&fake);
    fake.on("listAccounts", json!([]));
    let mut none = kit_of(fake, None);
    let error = none.connect().expect_err("nothing linked");
    assert_eq!(error.kind, ErrorKind::NoAccount);
    assert_eq!(none.fake.count("listAccounts"), 1);
}

#[test]
fn a_refused_account_is_said_to_be_refused() {
    let fake = Fake {
        relink: Some(FakeRelink::default()),
        ..Fake::default()
    };
    defaults(&fake);
    fake.reply("listGroups", Reply::Error(-1, "nope"));
    fake.relink.as_ref().expect("set").refused.set(true);
    let mut kit = kit_of(fake, Some(MY_NUMBER));
    let error = kit.connect().expect_err("refused");
    assert_eq!(error.kind, ErrorKind::AccountRefused);
    assert_eq!(kit.backend.status(), ConnectionStatus::Error);
}

#[test]
fn a_refusal_found_while_connected_is_reported_once() {
    let fake = Fake {
        relink: Some(FakeRelink::default()),
        ..Fake::default()
    };
    defaults(&fake);
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    kit.pass(31);
    assert!(!kit.take_events().contains(&Event::AccountRefused));
    kit.fake.relink.as_ref().expect("set").refused.set(true);
    kit.pass(200);
    let told = kit.take_events();
    let told = told.iter().filter(|e| **e == Event::AccountRefused);
    assert_eq!(told.count(), 1);
}

#[test]
fn a_failed_connect_leaves_nothing_running() {
    let mut kit = kit();
    kit.fake
        .reply("listGroups", Reply::Fail(ErrorKind::Unreachable));
    let error = kit.connect().expect_err("no groups, no connection");
    assert_eq!(error.kind, ErrorKind::Unreachable);
    assert_eq!(kit.fake.streams.get(), 0);
    assert_eq!(kit.backend.status(), ConnectionStatus::Error);
    assert!(!kit.backend.features().has(Feature::ReadSync));
    kit.forget();
    kit.pass(3600);
    assert_eq!(kit.fake.methods(), Vec::<String>::new());
    let error = kit
        .run(|b| async move { b.me().await })
        .expect_err("not connected");
    assert_eq!(error.kind, ErrorKind::NoAccount);
}

#[test]
fn a_connect_given_up_on_leaves_nothing_running() {
    let mut kit = kit();
    kit.fake.reply("listGroups", Reply::Never);
    let backend = kit.backend.clone();
    let task = kit.time.runtime.spawn(async move {
        let _ = backend.connect().await;
    });
    kit.time.settle();
    assert_eq!((kit.fake.streams.get(), kit.fake.open.get()), (1, 1));
    drop(task);
    kit.time.settle();
    assert_eq!((kit.fake.streams.get(), kit.fake.open.get()), (0, 0));
    assert_eq!(kit.backend.status(), ConnectionStatus::Offline);
    kit.forget();
    kit.pass(3600);
    assert_eq!(kit.fake.methods(), Vec::<String>::new());
    // And it can be done again.
    kit.fake.on("listGroups", json!([]));
    kit.connect().expect("connects");
}

#[test]
fn connects_at_the_same_time_are_one_and_a_later_one_only_hurries_the_stream() {
    let mut kit = kit();
    kit.fake.reply(
        "listGroups",
        Reply::After(50, Box::new(Reply::Result(json!([])))),
    );
    let both = kit.run(|b| async move { futures_join(b.connect(), b.connect()).await });
    assert!(both.0.is_ok() && both.1.is_ok());
    assert_eq!(kit.fake.count("listAccounts"), 1);
    kit.connect().expect("already there");
    assert_eq!(kit.fake.hurried.get(), 1);
    assert_eq!(kit.fake.subscriptions.borrow().len(), 1);
}

async fn futures_join<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    let (mut first, mut second) = (None, None);
    std::future::poll_fn(move |context| {
        if first.is_none()
            && let std::task::Poll::Ready(done) = a.as_mut().poll(context)
        {
            first = Some(done);
        }
        if second.is_none()
            && let std::task::Poll::Ready(done) = b.as_mut().poll(context)
        {
            second = Some(done);
        }
        if first.is_some() && second.is_some() {
            std::task::Poll::Ready((first.take().expect("done"), second.take().expect("done")))
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}

#[test]
fn disconnecting_stops_everything() {
    let mut kit = connected();
    kit.fake.reply("listContacts", Reply::Never);
    // A message from a stranger asks for a contact listing in ten seconds.
    kit.receive(text(ALICE, NOW, "hi"), "c1");
    kit.run(|b| async move { b.disconnect().await })
        .expect("disconnects");
    assert_eq!(kit.fake.streams.get(), 0);
    assert_eq!(kit.fake.open.get(), 0);
    assert_eq!(kit.backend.status(), ConnectionStatus::Offline);
    assert!(!kit.backend.features().has(Feature::ReadSync));
    kit.forget();
    kit.pass(3600);
    assert_eq!(kit.fake.methods(), Vec::<String>::new());
    assert_eq!(kit.take_events(), []);
}

#[test]
fn a_disconnect_waits_for_the_connect_under_way() {
    let mut kit = kit();
    kit.fake.reply(
        "listGroups",
        Reply::After(50, Box::new(Reply::Result(json!([])))),
    );
    let backend = kit.backend.clone();
    let task = kit.time.runtime.spawn(async move {
        backend.connect().await.expect("connects");
    });
    kit.time.settle();
    kit.run(|b| async move { b.disconnect().await })
        .expect("disconnects");
    assert_eq!(kit.fake.streams.get(), 0);
    assert_eq!(kit.backend.status(), ConnectionStatus::Offline);
    drop(task);
}

#[test]
fn the_stream_says_how_the_connection_is() {
    let mut kit = connected();
    kit.open();
    kit.state(StreamState::Waiting { attempt: 1 });
    assert_eq!(kit.backend.status(), ConnectionStatus::Connecting);
    kit.state(StreamState::Waiting { attempt: 2 });
    assert_eq!(kit.backend.status(), ConnectionStatus::Offline);
    kit.state(StreamState::Connecting { attempt: 3 });
    assert_eq!(kit.backend.status(), ConnectionStatus::Offline);
    kit.open();
    kit.take_events();
    kit.open();
    assert_eq!(kit.take_events(), [], "only changes are told");
}

#[test]
fn a_stream_that_gives_up_starts_over_with_the_next_connect() {
    let mut kit = connected();
    kit.open();
    let gave_up = Error::new(ErrorKind::ConnectionLost, "gone");
    kit.state(StreamState::Failed(gave_up));
    assert_eq!(kit.backend.status(), ConnectionStatus::Error);
    assert_eq!(kit.fake.streams.get(), 0);
    kit.connect().expect("starts over");
    assert_eq!(kit.fake.subscriptions.borrow().len(), 2);
    assert_eq!(kit.fake.streams.get(), 1);
    assert_eq!(kit.fake.hurried.get(), 0);
}

#[test]
fn a_call_says_whether_it_may_have_happened() {
    let chat = snowdrop_domain::ConversationId::direct(&ALICE.into());
    let send = |kit: &mut Kit| {
        let chat = chat.clone();
        kit.run(|b| async move {
            let text = snowdrop_core::backend::OutgoingText {
                body: "hi".into(),
                ranges: Vec::new(),
                files: Vec::new(),
                custom_emoji: Vec::new(),
                preview: None,
            };
            b.send(snowdrop_core::backend::SendInput {
                chat,
                content: snowdrop_core::backend::OutgoingContent::Text(text),
                quote: None,
            })
            .await
        })
        .expect_err("fails")
    };
    let cases = [
        (Reply::Never, ErrorKind::Timeout, Outcome::MaybeSent),
        (
            Reply::Raw(json!("?")),
            ErrorKind::Protocol,
            Outcome::MaybeSent,
        ),
        (
            Reply::Raw(json!({})),
            ErrorKind::Protocol,
            Outcome::MaybeSent,
        ),
        (
            Reply::Result(json!({})),
            ErrorKind::InvalidResponse,
            Outcome::MaybeSent,
        ),
        (
            Reply::Fail(ErrorKind::InvalidResponse),
            ErrorKind::InvalidResponse,
            Outcome::MaybeSent,
        ),
        (
            Reply::Error(-5, "slow down"),
            ErrorKind::RateLimited,
            Outcome::NotSent,
        ),
    ];
    let mut kit = connected();
    for (reply, kind, outcome) in cases {
        kit.fake.reply("send", reply);
        let error = send(&mut kit);
        assert_eq!((error.kind, error.outcome), (kind, outcome));
    }
    assert_eq!(kit.fake.open.get(), 0, "a timed out request is dropped");
    // Without `mutating`, an unreadable reply says nothing was done.
    kit.fake.reply("trust", Reply::Raw(json!({})));
    let error = kit
        .run(|b| async move { b.approve_identity(&ALICE.into()).await })
        .expect_err("fails");
    assert_eq!(error.outcome, Outcome::NotSent);
}

#[test]
fn a_call_that_goes_on_past_a_disconnect_ends() {
    let mut kit = connected();
    kit.fake.reply(
        "sendSyncRequest",
        Reply::After(100, Box::new(Reply::Result(json!({})))),
    );
    let (backend, got) = (kit.backend.clone(), std::rc::Rc::default());
    let into: std::rc::Rc<std::cell::RefCell<Option<Result<(), ErrorKind>>>> =
        std::rc::Rc::clone(&got);
    let task = kit.time.runtime.spawn(async move {
        let answer = backend.sync_contacts().await;
        into.replace(Some(answer.map_err(|e| e.kind)));
    });
    kit.time.settle();
    kit.run(|b| async move { b.disconnect().await })
        .expect("disconnects");
    kit.pass(1);
    assert_eq!(*got.borrow(), Some(Err(ErrorKind::Aborted)));
    drop(task);
}

#[test]
fn a_call_is_given_up_on_at_its_own_deadline() {
    let mut kit = connected();
    kit.fake.reply("trust", Reply::Never);
    let before = kit.time.runtime.now();
    kit.run(|b| async move { b.approve_identity(&ALICE.into()).await })
        .expect_err("no answer");
    assert_eq!(kit.time.runtime.now() - before, 30_000);
}

#[test]
fn a_list_waits_five_seconds_for_the_names_once_for_everyone() {
    let fake = Fake::default();
    defaults(&fake);
    fake.reply("listContacts", Reply::Never);
    let mut kit = kit_of(fake, None);
    kit.connect().expect("connects");
    let before = kit.time.runtime.now();
    kit.run(|b| async move { b.me().await }).expect("answers");
    assert_eq!(kit.time.runtime.now() - before, 5_000);
    kit.run(|b| async move { b.me().await }).expect("answers");
    assert_eq!(kit.time.runtime.now() - before, 5_000, "no second wait");
}

#[test]
fn who_forces_a_listing_under_way_gets_one_more_that_all_share() {
    let mut kit = connected();
    kit.fake.reply(
        "listGroups",
        Reply::After(100, Box::new(Reply::Result(json!([])))),
    );
    kit.fake.calls.borrow_mut().clear();
    let tasks: Vec<_> = (0..3)
        .map(|_| {
            let backend = kit.backend.clone();
            let task = kit.time.runtime.spawn(async move {
                backend.sync_contacts().await.expect("lists");
            });
            kit.time.settle();
            task
        })
        .collect();
    assert_eq!(kit.fake.count("listGroups"), 1);
    kit.pass(1);
    assert_eq!(kit.fake.count("listGroups"), 2);
    drop(tasks);
}

#[test]
fn an_account_the_app_before_knew_by_its_number_goes_by_it_here_too() {
    for (known_as, id) in [(MY_NUMBER, MY_NUMBER), (ME, ME), ("+15550999", ME)] {
        let mut kit = kit();
        kit.values.set(BROUGHT_OVER_KEY, known_as);
        kit.fake
            .on("finishLink", json!({ "number": MY_NUMBER, "aci": ME }));
        kit.run(|b| async move { b.finish_link("sgnl://x", "Desk").await })
            .expect("links");
        kit.connect().expect("connects");
        assert_eq!(kit.selected.borrow().as_slice(), [id, id]);
        assert_eq!(kit.fake.last("listGroups"), json!({ "account": id }));
    }
}
