//! Snowdrop's shell (vault and service) with no window, driven by JSON lines, for end-to-end tests against a local
//! Signal server (snowdrop-daemon, `crates/local-server/tests/signal_server/snowdrop_switch.rs`). The vault key is a
//! constant: never point it at real data.
//!
//! `shell_driver <root> seed <signal-cli dir>` puts a signal-cli directory in a new vault under `<root>`.
//! `shell_driver <root> run <signal-cli> [--switch-to-daemon|--switch-back]` connects, then reads commands from
//! stdin: `{"method":..,"params":..}`, `{"subscribe":"+.."}`, `{"ack":"<cursor>"}`, and for linking a removed
//! device again `{"refused":"+.."}`, `{"relinkBegin":"+.."}`, `{"relinkComplete":true}`, `{"relinkCancel":true}`,
//! `{"connect":true}`. End of input shuts down.

use serde_json::{json, Value};
use snowdrop_lib::aead::Key32;
use snowdrop_lib::config::ConnectConfig;
use snowdrop_lib::daemon_switch::Switch;
use snowdrop_lib::error::Error;
use snowdrop_lib::events::HeldEvent;
use snowdrop_lib::service::{EventSink, Paths, Service, StreamState};
use snowdrop_lib::storage::VaultSessionParts;
use snowdrop_lib::vault::{InstanceLock, Vault, VAULT_ID_LEN};
use snowdrop_lib::vault_bridge::{self, VaultBridge};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn say(line: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

struct Printer;

impl EventSink for Printer {
    fn event(&self, event: &HeldEvent) {
        say(json!({ "event": event }));
    }
    fn state(&self, _: &StreamState) {}
    fn notice(&self, title: &str, body: &str) {
        say(json!({ "notice": format!("{title}: {body}") }));
    }
}

fn open_vault(root: &Path) -> Vault {
    let key = Key32::from_slice(&[7; 32]).expect("32 bytes");
    Vault::open(&root.join("vault"), key, [8; VAULT_ID_LEN]).expect("open the vault")
}

/// The shell's log, the children's stderr included, on our stderr.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {} {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {}
}

#[tokio::main]
async fn main() {
    let _ = log::set_logger(&Stderr).map(|()| log::set_max_level(log::LevelFilter::Info));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(&args[0]);
    if args[1] == "seed" {
        open_vault(&root).sync(Path::new(&args[2])).expect("seed the vault");
        return;
    }
    let signal_cli = args[2].clone();
    let app_data = root.join("app-data");
    let lock = InstanceLock::acquire(&app_data).expect("instance lock");
    let parts = Mutex::new(Some((open_vault(&root), root.join("runtime"), lock)));
    let take: vault_bridge::TakeSessionParts = Box::new(move || -> Result<VaultSessionParts, Error> {
        Ok(parts.lock().expect("parts").take().expect("parts are taken once"))
    });
    let (vault, syncs) = VaultBridge::new(false, Box::new(|| true), take);
    tokio::spawn(vault_bridge::run_sync_loop(vault.clone(), syncs));
    let paths = Paths { app_data_dir: app_data, data_dir: root.join("unused"), bundled: None };
    let service = Service::new(paths, Arc::new(Printer), vault);
    if let Some(switch) = Switch::from_args(&args) {
        service.request_switch(switch);
    }
    let config = ConnectConfig::Spawn { binary_path: Some(signal_cli), account: None };
    match service.connect(config.clone()).await {
        Ok(info) => say(json!({ "connected": info.binary.map(|b| b.path) })),
        Err(error) => say(json!({ "failed": error.message })),
    }

    let (send, mut lines) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    while let Some(line) = lines.recv().await {
        let command: Value = serde_json::from_str(&line).expect("a JSON command");
        let failed = |error: Error| say(json!({ "failed": error.message }));
        if let Some(account) = command["refused"].as_str() {
            match service.account_refused(account).await {
                Ok(refused) => say(json!({ "refused": refused })),
                Err(error) => failed(error),
            }
        } else if let Some(account) = command["relinkBegin"].as_str() {
            match service.relink_begin(config.clone(), account).await {
                Ok(()) => say(json!({ "linking": account })),
                Err(error) => failed(error),
            }
        } else if command["relinkComplete"] == true {
            match service.relink_complete().await {
                Ok(outcome) => say(json!({ "linked": outcome })),
                Err(error) => failed(error),
            }
        } else if command["relinkCancel"] == true {
            service.relink_cancel().await;
            say(json!({ "cancelled": true }));
        } else if command["connect"] == true {
            match service.connect(config.clone()).await {
                Ok(info) => say(json!({ "connected": info.binary.map(|b| b.path) })),
                Err(error) => failed(error),
            }
        } else if let Some(cursor) = command["ack"].as_str() {
            service.acknowledge(cursor);
        } else if let Some(account) = command["subscribe"].as_str() {
            match service.subscribe(Some(account.to_owned()), String::new()).await {
                Ok(_) => say(json!({ "subscribed": account })),
                Err(error) => say(json!({ "failed": error.message })),
            }
        } else if let Some(method) = command["method"].as_str() {
            let params = command["params"].as_object().cloned();
            match service.request(method, params, Duration::from_secs(60)).await {
                Ok(reply) => say(json!({ "reply": reply })),
                Err(error) => say(json!({ "failed": error.message })),
            }
        }
    }
    service.shutdown().await;
}
