//! The stories of `oracle/scenarios.golden.ts`, played on this app: after every step it must show
//! and store what the TypeScript's did.

mod common;
mod play;

macro_rules! stories {
    ($($name:ident)*) => {
        $(#[test]
        fn $name() {
            play::play(stringify!($name));
        })*
    };
}

stories! {
    reading
    every_command
    sending
    failing_to_send
    events_out_of_order
    a_bad_connection
    groups
    message_requests
    safety_numbers
    polls_and_pins
    disappearing_messages
    deleted_on_the_phone
    arranging
    a_lively_hour
}
