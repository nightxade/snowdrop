//! An hour in the demo against the same hour in the TypeScript's: what is said, by whom and when.

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use common::{NOW, golden, plain};
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use snowdrop_core::Runtime;
use snowdrop_core::backend::{
    ChatBackend, Event, GroupChange, NewGroup, OutgoingContent, OutgoingText, ReceiptKind,
    RequestAnswer, SendInput,
};
use snowdrop_core::testing::TestRuntime;
use snowdrop_demo::{DemoBackend, Options};
use snowdrop_domain::conversation::{GroupLinkMode, GroupPermission};
use snowdrop_domain::recipient::RecipientQuery;
use snowdrop_domain::{ContactId, ConversationId};

fn written(event: &Event) -> Option<(&'static str, Value)> {
    Some(match event {
        Event::Status(status) => ("status", json!(status)),
        Event::CaughtUp(_) => ("caughtUp", Value::Null),
        Event::Message { message, .. } => ("message", json!(message)),
        Event::Reaction {
            chat,
            target,
            reaction,
            remove,
            ..
        } => (
            "reaction",
            json!({
                "conversationId": chat,
                "targetAuthorId": target.author,
                "targetSentAt": target.sent_at,
                "reaction": reaction,
                "remove": remove,
            }),
        ),
        Event::Receipt {
            from,
            sent_ats,
            kind,
        } => {
            let kind = match kind {
                ReceiptKind::Delivered => "delivered",
                ReceiptKind::Read => "read",
                ReceiptKind::Viewed => "viewed",
            };
            (
                "receipt",
                json!({ "authorId": from, "sentAts": sent_ats, "type": kind }),
            )
        }
        Event::Typing { chat, who, typing } => (
            "typing",
            json!({ "conversationId": chat, "authorId": who, "typing": typing }),
        ),
        Event::ConversationUpdated(chat) => ("conversationUpdated", json!(chat)),
        Event::ContactUpdated(contact) => ("contactUpdated", json!(contact)),
        _ => return None,
    })
}

fn heard(demo: &DemoBackend, runtime: Runtime) -> (Rc<RefCell<Vec<Value>>>, impl Sized) {
    let seen: Rc<RefCell<Vec<Value>>> = Rc::default();
    let into = Rc::clone(&seen);
    let listening = demo.subscribe(Rc::new(move |event| {
        let Some((name, payload)) = written(event) else {
            return;
        };
        into.borrow_mut()
            .push(plain(json!([runtime.now() - NOW, name, payload])));
    }));
    (seen, listening)
}

#[test]
#[allow(clippy::too_many_lines, reason = "one hour, told once")]
fn a_lively_hour_is_the_typescripts() {
    let mut time = TestRuntime::starting_at(NOW);
    let options = Options {
        seed: 7,
        zone: TimeZone::UTC,
        ..Options::default()
    };
    let demo = DemoBackend::new(time.runtime.clone(), options);
    let (seen, _listening) = heard(&demo, time.runtime.clone());
    let chat = |key: &str| -> ConversationId { demo.world(|w| w.keys[key].clone()) };
    let person = |key: &str| -> ContactId { demo.world(|w| w.people[key].clone()) };
    let say = |key: &str, body: &str| SendInput {
        chat: chat(key),
        content: OutgoingContent::Text(OutgoingText {
            body: body.to_owned(),
            ranges: Vec::new(),
            files: Vec::new(),
            custom_emoji: Vec::new(),
            preview: None,
        }),
        quote: None,
    };

    let there = demo.clone();
    time.block_on(async move { there.connect().await })
        .expect("connected");
    demo.set_lively(true);
    time.advance(Duration::from_secs(600));
    for (key, body) in [("dm-lucia", "climbing?"), ("orchard-eng", "morning")] {
        let (demo, input) = (demo.clone(), say(key, body));
        time.block_on(async move { demo.send(input).await })
            .expect("sent");
    }
    time.advance(Duration::from_secs(30));

    let change = GroupChange {
        title: Some("Orchard".to_owned()),
        description: Some(String::new()),
        add_members: vec![person("wren"), person("bram")],
        remove_members: vec![person("dev"), person("sunniva")],
        add_admins: vec![person("oren"), person("felix")],
        link: Some(GroupLinkMode::On),
        reset_link: true,
        who_sends: Some(GroupPermission::OnlyAdmins),
        ..GroupChange::default()
    };
    let new = NewGroup {
        title: "New one".to_owned(),
        members: vec![person("nan"), demo.world(|w| w.me.clone())],
        avatar: None,
    };
    let (books, orchard, tavi) = (chat("books"), chat("orchard-eng"), chat("dm-tavi"));
    let (dm, group, ines) = (chat("request-dm"), chat("request-group"), person("ines"));
    let there = demo.clone();
    let changes = async move {
        there.set_expire_timer(&books, 3600).await?;
        there.update_group(&orchard, change).await?;
        there.create_group(new).await?;
        there.leave_group(&orchard, &[ines]).await?;
        let stranger = RecipientQuery::Phone("+12025550190".to_owned());
        there.look_up(stranger).await?;
        there.answer_request(&dm, RequestAnswer::Accept).await?;
        for chat in [&group, &tavi] {
            there.set_blocked(chat, true).await?;
            there.set_blocked(chat, false).await?;
        }
        Ok::<_, snowdrop_core::Error>(())
    };
    time.block_on(changes).expect("all of it is allowed");
    time.advance(Duration::from_secs(3000));
    let there = demo.clone();
    time.block_on(async move { there.disconnect().await })
        .expect("disconnected");
    time.advance(Duration::from_secs(600));

    let rows = golden("lively");
    let wanted = rows[0]["output"].as_array().expect("a list");
    let seen = seen.borrow();
    for (i, (got, wanted)) in seen.iter().zip(wanted).enumerate() {
        assert_eq!(got, wanted, "event {i}");
    }
    assert_eq!(seen.len(), wanted.len());
}

#[test]
fn safety_numbers_are_the_typescripts() {
    let mut time = TestRuntime::starting_at(NOW);
    let options = Options {
        seed: 7,
        ..Options::default()
    };
    let demo = DemoBackend::new(time.runtime.clone(), options);
    let there = demo.clone();
    time.block_on(async move { there.connect().await })
        .expect("connected");
    let rows = golden("safety_numbers");
    for row in rows[0]["output"].as_array().expect("a list") {
        let who = demo.world(|w| w.people[row[0].as_str().expect("a key")].clone());
        let mut digits = || {
            let (demo, who) = (demo.clone(), who.clone());
            let number = time.block_on(async move { demo.safety_number(&who).await });
            number.expect("online").map(|n| n.digits)
        };
        let before = digits();
        demo.change_identity(&who);
        assert_eq!(json!([before, digits()]), json!([row[1], row[2]]));
    }
}
