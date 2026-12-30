//! A session bus for tests.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

/// A private session bus for one test: its own `dbus-daemon`, so nothing
/// here can reach (or be reached from) the user's desktop.
pub struct Bus {
    child: Child,
    pub address: String,
}

impl Bus {
    /// None where there is no `dbus-daemon` to start.
    pub fn start() -> Option<Bus> {
        let mut child = Command::new("dbus-daemon")
            .arg(concat!("--config-file=", env!("CARGO_MANIFEST_DIR"), "/src/test-bus.conf"))
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut address = String::new();
        let read = child.stdout.take().map(|out| BufReader::new(out).read_line(&mut address));
        if !matches!(read, Some(Ok(n)) if n > 0) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        Some(Bus { child, address: address.trim().to_owned() })
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A service the bus could start would run in the user's real session, and could take the place of its own there.
#[test]
fn it_starts_nothing() {
    let Some(bus) = Bus::start() else { return };
    let connection = zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap().build().unwrap();
    let names = zbus::blocking::fdo::DBusProxy::new(&connection).unwrap().list_activatable_names().unwrap();
    let names: Vec<&str> = names.iter().map(|name| name.as_str()).collect();
    assert_eq!(names, ["org.freedesktop.DBus"]);
}
