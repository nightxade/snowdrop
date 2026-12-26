//! The model reads and writes what the TypeScript does.

mod common;

use common::replay;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::{
    ConnectionStatus, Conversation, ConversationView, GroupLinkMode, LocalState,
};
use snowdrop_domain::{Message, Seq};

/// The input is read as `T` and written again.
fn round_trip<T: DeserializeOwned + Serialize>(name: &str) {
    replay(name, |input: &Value| {
        let read: T =
            serde_json::from_value(input.clone()).unwrap_or_else(|e| panic!("{e}: {input}"));
        serde_json::to_value(read).expect("plain data")
    });
}

#[test]
fn the_model_round_trips() {
    round_trip::<Contact>("contact");
    round_trip::<Conversation>("conversation");
    round_trip::<Message>("message");
    round_trip::<LocalState>("local_state");
    round_trip::<ConversationView>("conversation_view");
    round_trip::<ConnectionStatus>("connection_status");
    round_trip::<GroupLinkMode>("group_link_mode");
}

#[test]
fn seqs_are_finite_ordered_numbers() {
    assert_eq!(Seq::new(f64::NAN), None);
    assert_eq!(Seq::new(f64::INFINITY), None);
    let zero = Seq::new(-0.0).expect("finite");
    assert_eq!(zero, Seq::from(0));
    assert!(zero.get().is_sign_positive());
    let placed = Seq::new(2f64.powi(-20)).expect("finite");
    assert!(Seq::from(-1) < zero && zero < placed && placed < Seq::from(1));
    let written = serde_json::to_string(&[Seq::from(-3), placed]).expect("plain data");
    assert_eq!(written, "[-3,9.5367431640625e-7]");
    assert!(serde_json::from_str::<Seq>("1e999").is_err());
}
