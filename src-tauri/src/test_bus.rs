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
            .args(["--session", "--nofork", "--print-address=1"])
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
