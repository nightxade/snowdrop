//! No core dumps. A crash dump is a copy of the crashed process's memory: decrypted messages, the data key,
//! signal-cli's keys. systemd-coredump (or a plain core file) writes it to disk unencrypted, which is what the vault
//! exists to prevent.

/// Turns core dumps off for this process and everything it starts (signal-cli included). Call it
/// first, before anything is started. Only the soft limit: a developer can still raise it for a child. The system
/// journal keeps its note that a crash happened.
#[allow(unsafe_code)]
pub fn disable() {
    #[cfg(unix)]
    // SAFETY: both calls get a valid pointer to a local `rlimit` that lives across them.
    unsafe {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if libc::getrlimit(libc::RLIMIT_CORE, &raw mut limit) == 0 {
            limit.rlim_cur = 0;
            libc::setrlimit(libc::RLIMIT_CORE, &raw const limit);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn nothing_started_afterwards_can_leave_a_core_dump() {
        super::disable();
        let out = std::process::Command::new("sh")
            .args(["-c", "ulimit -Sc"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "0");
    }
}
