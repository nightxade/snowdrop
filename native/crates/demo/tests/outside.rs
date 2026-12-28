//! What a journey can have happen away from the computer.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::NOW;
use serde_json::{Value, json};
use snowdrop_core::backend::{ChatBackend, Event};
use snowdrop_core::testing::TestRuntime;
use snowdrop_core::{ErrorKind, Subscription};
use snowdrop_demo::{DemoBackend, Options, Phone};
use snowdrop_domain::conversation::ConnectionStatus;

struct Here {
    time: TestRuntime,
    demo: DemoBackend,
    heard: Rc<RefCell<Vec<Event>>>,
    _listening: Subscription,
}

impl Here {
    fn new(options: Options) -> Self {
        let mut time = TestRuntime::starting_at(NOW);
        let demo = DemoBackend::new(time.runtime.clone(), options);
        let heard: Rc<RefCell<Vec<Event>>> = Rc::default();
        let into = Rc::clone(&heard);
        let listening = demo.subscribe(Rc::new(move |event| into.borrow_mut().push(event.clone())));
        let connecting = demo.clone();
        time.block_on(async move { connecting.connect().await })
            .unwrap();
        Self {
            time,
            demo,
            heard,
            _listening: listening,
        }
    }

    fn tell(&mut self, what: Value) -> Result<Value, String> {
        let demo = self.demo.clone();
        let what = serde_json::from_value(what).map_err(|e| e.to_string())?;
        self.time.block_on(async move { demo.happens(what).await })
    }

    fn bodies(&self) -> Vec<String> {
        let heard = self.heard.take().into_iter();
        let bodies = heard.filter_map(|event| match event {
            Event::Message { message, .. } => Some(message.body),
            _ => None,
        });
        bodies.collect()
    }
}

#[test]
fn messages_arrive_and_are_changed_and_deleted() {
    let mut here = Here::new(Options::default());
    here.tell(json!({"what": "message", "chat": "dm-priya", "text": "hello", "count": 2}))
        .unwrap();
    assert_eq!(here.bodies(), ["hello 1", "hello 2"]);
    here.tell(json!({"what": "deleted", "chat": "dm-priya", "text": "hello 2"}))
        .unwrap();
    assert!(matches!(here.heard.take()[..], [Event::Deleted { .. }]));
}

#[test]
fn what_makes_no_sense_is_said() {
    let mut here = Here::new(Options::default());
    let nobody = here.tell(json!({"what": "typing", "chat": "nowhere", "typing": true}));
    assert_eq!(nobody.unwrap_err(), "no chat is called nowhere");
    let unsaid = here.tell(json!({"what": "deleted", "chat": "dm-priya", "text": "never said"}));
    assert_eq!(unsaid.unwrap_err(), "nobody said never said");
    assert!(here.tell(json!({"what": "raining"})).is_err());
    assert!(here.tell(json!({"what": "back"})).is_err(), "it never went");
}

#[test]
fn what_happens_while_the_connection_is_lost_is_heard_of_after() {
    let mut here = Here::new(Options::default());
    here.tell(json!({"what": "gone"})).unwrap();
    assert_eq!(here.demo.status(), ConnectionStatus::Offline);
    here.heard.take();
    here.tell(json!({"what": "message", "chat": "dm-priya", "text": "late"}))
        .unwrap();
    assert!(here.heard.take().is_empty());
    let (demo, chat) = (
        here.demo.clone(),
        here.demo.world(|w| w.keys["dm-priya"].clone()),
    );
    let read = here
        .time
        .block_on(async move { demo.mark_read(&chat, &[], false).await });
    assert_eq!(read.unwrap_err().kind, ErrorKind::Unreachable);

    here.tell(json!({"what": "back"})).unwrap();
    let heard = here.heard.borrow().clone();
    let place = |is: fn(&Event) -> bool| heard.iter().position(is).unwrap();
    let online = place(|e| matches!(e, Event::Status(ConnectionStatus::Online)));
    let message = place(|e| matches!(e, Event::Message { .. }));
    let all_there = place(|e| matches!(e, Event::CaughtUp(_)));
    assert!(online < message && message < all_there);
}

#[test]
fn the_end_of_a_catch_up_can_be_held() {
    let here = Here::new(Options {
        holds_catch_up: true,
        ..Options::default()
    });
    let heard = here.heard.take();
    assert!(!heard.iter().any(|e| matches!(e, Event::CaughtUp(_))));
}

#[test]
fn the_phone_knows_its_demo_while_that_is_there() {
    let phone = Phone::default();
    assert!(phone.demo().is_none());
    let here = Here::new(Options {
        phone: phone.clone(),
        ..Options::default()
    });
    assert!(phone.demo().is_some());
    drop(here);
    assert!(phone.demo().is_none(), "it does not hold it");
}
