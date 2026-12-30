//! A session bus of its own, so that nothing here reaches the user's desktop or is reached from it.

use std::io::{self, BufRead, BufReader};
use std::process::{Child, Command, Stdio};

/// Dropping it takes the bus away.
#[derive(Debug)]
pub struct Bus {
    server: Child,
    address: String,
}

impl Bus {
    pub fn start() -> io::Result<Self> {
        let mut server = Command::new("dbus-daemon")
            .arg(concat!(
                "--config-file=",
                env!("CARGO_MANIFEST_DIR"),
                "/src/bus.conf"
            ))
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut address = String::new();
        let told = match server.stdout.take() {
            Some(out) => BufReader::new(out).read_line(&mut address),
            None => Ok(0),
        };
        let bus = Self {
            server,
            address: address.trim().to_owned(),
        };
        told?;
        if bus.address.is_empty() {
            return Err(io::Error::other("the bus did not start"));
        }
        Ok(bus)
    }

    pub fn address(&self) -> &str {
        &self.address
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}
