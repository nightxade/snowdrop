//! Link again (`src/relink.rs`): what counts as refused, and what the vault holds after linking the same account,
//! another one, or giving up. signal-cli is the Node fake, which writes the files a link leaves; the real pair is
//! driven against a local server. Skipped when `node` isn't installed.

// Carried over from the Tauri shell: a failed step should end the test, and style lints are left alone.
#![allow(clippy::unwrap_used, clippy::pedantic)]

use snowdrop_shell::config::ConnectConfig;
use snowdrop_shell::error::{Error, ErrorKind};
use snowdrop_shell::events::HeldEvent;
use snowdrop_shell::service::{EventSink, Paths, Service, StreamState, Timeouts};
use snowdrop_shell::storage::VaultSessionParts;
use snowdrop_shell::vault::{InstanceLock, VAULT_ID_LEN, Vault};
use snowdrop_shell::vault_bridge::VaultBridge;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const KEY: [u8; 32] = [5; 32];
const ID: [u8; VAULT_ID_LEN] = [6; VAULT_ID_LEN];
const NUMBER: &str = "+15550001";
const ACI: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "99999999-9999-4999-8999-999999999999";

macro_rules! require_node {
    () => {
        if !std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            eprintln!("skipped: node isn't installed");
            return;
        }
    };
}

fn fake() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts/fake-signal-cli/signal-cli")
        .canonicalize()
        .unwrap()
        .display()
        .to_string()
}

fn config() -> ConnectConfig {
    ConnectConfig::Spawn {
        binary_path: Some(fake()),
        account: None,
    }
}

fn list() -> String {
    format!(
        r#"{{"accounts":[{{"path":"123456","environment":"LIVE","number":"{NUMBER}","uuid":"{ACI}"}}],"version":2}}"#
    )
}

struct Quiet;

impl EventSink for Quiet {
    fn event(&self, _: &HeldEvent) {}
    fn state(&self, _: &StreamState) {}
    fn notice(&self, _: &str, _: &str) {}
}

fn open_vault(root: &Path) -> Vault {
    Vault::open(
        &root.join("vault"),
        snowdrop_shell::aead::Key32::from_slice(&KEY).unwrap(),
        ID,
    )
    .unwrap()
}

fn case_daemon(root: &Path) -> PathBuf {
    root.join("app-data/bin/snowdrop-daemon/snowdrop-daemon")
}

struct Case {
    root: PathBuf,
    service: Arc<Service>,
    vault: Arc<VaultBridge>,
}

impl Case {
    /// A vault holding `files`, with the fake set to link `links` (an ACI).
    async fn new(name: &str, files: &[(&str, &str)], links: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("relink-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let seed = root.join("seed");
        for (path, contents) in files {
            std::fs::create_dir_all(seed.join(path).parent().unwrap()).unwrap();
            std::fs::write(seed.join(path), contents).unwrap();
        }
        open_vault(&root).sync(&seed).unwrap();
        let app_data = root.join("app-data");
        let lock = InstanceLock::acquire(&app_data).unwrap();
        let parts = Mutex::new(Some((open_vault(&root), root.join("runtime"), lock)));
        let take: snowdrop_shell::vault_bridge::TakeSessionParts =
            Box::new(move || -> Result<VaultSessionParts, Error> {
                Ok(parts.lock().unwrap().take().expect("parts once"))
            });
        let (vault, _rx) = VaultBridge::new(false, Box::new(|| true), take);
        let service = Service::with_timeouts(
            Paths {
                app_data_dir: app_data,
                data_dir: root.join("unused"),
                bundled: None,
            },
            Arc::new(Quiet),
            Timeouts {
                start: Duration::from_secs(10),
                first_answer: Duration::from_secs(10),
                ..Timeouts::default()
            },
            vault.clone(),
        );
        let daemon = case_daemon(&root);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(
            &daemon,
            format!(
                "#!/bin/sh\nFAKE_SIGNAL_CLI_REFUSED=1 exec \"{}\" \"$@\"\n",
                fake()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&daemon, std::fs::Permissions::from_mode(0o755)).unwrap();
        let case = Self {
            root,
            service,
            vault,
        };
        case.service.connect(config()).await.unwrap();
        // The fake reads this; it is not one of the directories the vault keeps.
        let fake_json =
            format!(r#"{{"links":{{"number":"{NUMBER}","uuid":"{links}","path":"123456"}}}}"#);
        std::fs::write(case.root.join("runtime/fake.json"), fake_json).unwrap();
        case
    }

    fn runtime(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.root.join("runtime").join(path)).ok()
    }

    /// What the vault would restore now.
    fn committed(&self, path: &str) -> Option<String> {
        let restored = self.root.join("restored");
        let _ = std::fs::remove_dir_all(&restored);
        std::fs::create_dir_all(&restored).unwrap();
        open_vault(&self.root).restore(&restored, |_| true).unwrap();
        std::fs::read_to_string(restored.join(path)).ok()
    }

    async fn link(&self) {
        for method in ["startLink", "finishLink"] {
            let reply = self
                .service
                .request(method, None, Duration::from_secs(10))
                .await
                .unwrap();
            assert!(reply.get("error").is_none(), "{reply}");
        }
    }

    async fn end(self) {
        self.service.shutdown().await;
        drop(self.vault);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn refused_account() -> Vec<(&'static str, String)> {
    vec![
        ("data/accounts.json", list()),
        ("data/123456", r#"{"registered":false}"#.into()),
        ("data/123456.d/account.dat", "contacts and marks".into()),
    ]
}

async fn case(name: &str, files: &[(&str, String)], links: &str) -> Case {
    let files: Vec<(&str, &str)> = files.iter().map(|(p, c)| (*p, c.as_str())).collect();
    Case::new(name, &files, links).await
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_signal_cli_marked_unregistered_counts_as_refused() {
    require_node!();
    let linked = vec![
        ("data/accounts.json", list()),
        ("data/123456", r#"{"registered":true}"#.into()),
    ];
    let it = case("linked", &linked, ACI).await;
    // Loaded or not, reachable or not: as long as signal-cli has not marked it, it is not refused.
    assert!(!it.service.account_refused(NUMBER).await.unwrap());
    assert!(!it.service.account_refused("+15559999").await.unwrap());
    assert!(it.service.relink_begin(config(), NUMBER).await.is_err());
    // What a running signal-cli writes when the server rejects it.
    std::fs::write(
        it.root.join("runtime/data/123456"),
        r#"{"registered":false}"#,
    )
    .unwrap();
    assert!(it.service.account_refused(NUMBER).await.unwrap());
    assert!(it.service.account_refused(ACI).await.unwrap());
    it.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_account_is_not_refused() {
    require_node!();
    let it = case("unreadable", &[("data/accounts.json", list())], ACI).await;
    assert!(!it.service.account_refused(NUMBER).await.unwrap());
    it.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn linking_the_same_account_again_keeps_its_directory() {
    require_node!();
    let it = case("same", &refused_account(), ACI).await;
    it.service.relink_begin(config(), NUMBER).await.unwrap();
    // A connect (the app's own retry) must not take the child away from the link.
    assert_eq!(
        it.service.connect(config()).await.unwrap_err().kind,
        ErrorKind::Aborted
    );
    it.link().await;
    assert_eq!(
        it.runtime("data/123456").unwrap(),
        r#"{"registered":false}"#,
        "not touched before the check"
    );
    assert!(it.service.relink_complete().await.unwrap().same_account);
    for at in [Case::runtime, Case::committed] {
        assert_eq!(at(&it, "data/123456").unwrap(), r#"{"registered":true}"#);
        assert_eq!(
            at(&it, "data/123456.d/account.dat").unwrap(),
            "contacts and marks"
        );
    }
    assert!(!it.root.join("runtime/relink").exists());
    it.service.connect(config()).await.unwrap();
    assert!(!it.service.account_refused(NUMBER).await.unwrap());
    it.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_account_is_thrown_away() {
    require_node!();
    let it = case("other", &refused_account(), OTHER).await;
    it.service.relink_begin(config(), NUMBER).await.unwrap();
    it.link().await;
    assert!(!it.service.relink_complete().await.unwrap().same_account);
    for at in [Case::runtime, Case::committed] {
        assert_eq!(at(&it, "data/123456").unwrap(), r#"{"registered":false}"#);
        assert!(at(&it, "data/accounts.json").unwrap().contains(ACI));
        assert!(!at(&it, "data/accounts.json").unwrap().contains(OTHER));
    }
    assert!(!it.root.join("runtime/relink").exists());
    it.service.connect(config()).await.unwrap();
    assert!(
        it.service.account_refused(NUMBER).await.unwrap(),
        "and it can be tried again"
    );
    it.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn giving_up_changes_nothing() {
    require_node!();
    let it = case("cancel", &refused_account(), ACI).await;
    it.service.relink_begin(config(), NUMBER).await.unwrap();
    it.service
        .request("startLink", None, Duration::from_secs(10))
        .await
        .unwrap();
    it.service.relink_cancel().await;
    assert_eq!(
        it.runtime("data/123456").unwrap(),
        r#"{"registered":false}"#
    );
    assert!(!it.root.join("runtime/relink").exists());
    it.service.connect(config()).await.unwrap();
    it.end().await;
}

/// A `data/` that snowdrop-daemon runs, for the refused account.
fn daemon_files() -> Vec<(&'static str, String)> {
    let daemon_list = format!(
        r#"{{"version":1,"accounts":[{{"path":"ab","importedFrom":"123456","number":"{NUMBER}","aci":"{ACI}"}}]}}"#
    );
    vec![
        (
            "data/accounts.json",
            r#"{"accounts":[],"version":2}"#.to_owned(),
        ),
        // signal-cli's old copy, which it must never run on again.
        ("data/123456", r#"{"registered":true}"#.into()),
        ("data/123456.d/account.dat", "stale".into()),
        ("data/daemon/accounts.json", daemon_list),
        ("data/daemon/ab.json", "the daemon's store".into()),
        ("data/signal-cli-before-daemon/accounts.json", list()),
    ]
}

/// Linking stops the daemon, the only one who could say again that the account is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_account_can_be_tried_again_after_giving_up_or_another_account() {
    require_node!();
    let it = case("daemon-again", &daemon_files(), OTHER).await;
    it.service.relink_begin(config(), NUMBER).await.unwrap();
    it.service.relink_cancel().await;
    it.service
        .relink_begin(config(), NUMBER)
        .await
        .expect("after giving up");
    it.link().await;
    assert!(!it.service.relink_complete().await.unwrap().same_account);
    it.service
        .relink_begin(config(), NUMBER)
        .await
        .expect("after another account");
    it.service.relink_cancel().await;
    assert!(
        !it.service.account_refused("+15559999").await.unwrap(),
        "only the one that was refused"
    );
    assert_eq!(
        it.runtime("data/daemon/ab.json").unwrap(),
        "the daemon's store"
    );
    it.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_account_goes_back_to_signal_cli_with_its_folders_set_aside() {
    require_node!();
    // The daemon is the same fake, answering as the daemon does for a refused account.
    let it = case("daemon", &daemon_files(), ACI).await;
    it.service.relink_begin(config(), NUMBER).await.unwrap();
    assert_eq!(
        it.runtime("relink/data/123456"),
        None,
        "links into an empty directory"
    );
    it.link().await;
    assert!(it.service.relink_complete().await.unwrap().same_account);
    for at in [Case::runtime, Case::committed] {
        assert_eq!(at(&it, "data/daemon/accounts.json"), None);
        assert_eq!(at(&it, "data/signal-cli-before-daemon/accounts.json"), None);
        assert_eq!(at(&it, "data/123456.d/account.dat"), None);
    }
    let aside = std::fs::read_dir(it.root.join("runtime/data/before-relink"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let aside = format!("data/before-relink/{}", aside.to_str().unwrap());
    assert_eq!(
        it.committed(&format!("{aside}/daemon/ab.json")).unwrap(),
        "the daemon's store"
    );
    assert_eq!(
        it.committed(&format!("{aside}/123456.d/account.dat"))
            .unwrap(),
        "stale"
    );
    assert!(
        it.committed(&format!("{aside}/signal-cli-before-daemon/accounts.json"))
            .is_some()
    );
    it.end().await;
}
