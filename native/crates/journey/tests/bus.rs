//! The bus of the journeys has nothing to do with the user's.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::process::Command;

use snowdrop_journey::Display;

/// A service the bus could start would run in the user's real session, and could take the place of
/// its own there.
#[test]
fn it_starts_nothing() {
    let display = Display::start(100, 100).unwrap().with_bus().unwrap();
    let answer = Command::new("dbus-send")
        .arg(format!("--bus={}", display.bus().unwrap()))
        .args(["--print-reply=literal", "--dest=org.freedesktop.DBus", "/"])
        .arg("org.freedesktop.DBus.ListActivatableNames")
        .output()
        .unwrap();
    let names = String::from_utf8(answer.stdout).unwrap();
    let names: Vec<&str> = names.split_whitespace().collect();
    assert_eq!(names, ["array", "[", "org.freedesktop.DBus", "]"]);
}
