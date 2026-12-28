//! The daemon going away and coming back, and what is announced while the user looks elsewhere.

use std::thread::sleep;
use std::time::Duration;

use snowdrop_journey::Node;

use crate::steps::{is_read, open_chat, row_of, shows};
use crate::world::World;

const BANNER: &str = ".sd-connection-banner";

#[test]
fn the_daemon_going_away_shows_the_banner_and_coming_back_clears_it_and_catches_up() {
    let world = World::new();
    let ada = world.contact();
    let mut app = world.open();
    ada.says("before");
    open_chat(&mut app, &ada);
    shows(&mut app, "before");
    world.stop_daemon();
    app.wait_for(BANNER);
    ada.says("while you were away");
    world.start_daemon();
    app.wait_until(BANNER, <[Node]>::is_empty);
    shows(&mut app, "while you were away");
    // A second delivery would come late.
    sleep(Duration::from_millis(1500));
    shows(&mut app, "while you were away");
    shows(&mut app, "before");
}

#[test]
fn a_message_in_another_chat_is_announced_and_one_in_the_chat_we_look_at_is_not() {
    let world = World::new();
    let (ada, bo) = (world.contact(), world.contact());
    let mut app = world.open();
    ada.says("hello");
    open_chat(&mut app, &ada);
    // Until then what comes in is not seen, and announced.
    is_read(&mut app);
    ada.says("seen as it came");
    shows(&mut app, "seen as it came");
    bo.says("in the other chat");
    row_of(&mut app, &bo);
    let desktop = world.computer.desktop();
    desktop.notified("in the other chat");
    // Hers would have been told before.
    assert!(!desktop.has_notified("seen as it came"));
}
