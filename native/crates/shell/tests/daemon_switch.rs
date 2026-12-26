//! Which program runs on the vault's signal-cli directory, and `--switch-to-daemon` / `--switch-back`.
//! signal-cli is the Node fake; snowdrop-daemon is a shell script that moves the files the way `import` does and
//! otherwise runs the same fake. The real pair is exercised against a local server in the daemon's repository.
//! Skipped when `node` isn't installed.

// Carried over from the Tauri shell: a failed step should end the test, and style lints are left alone.
#![allow(clippy::unwrap_used, clippy::pedantic)]

use snowdrop_shell::config::ConnectConfig;
use snowdrop_shell::daemon_switch::Switch;
use snowdrop_shell::error::{Error, ErrorKind};
use snowdrop_shell::events::HeldEvent;
use snowdrop_shell::process::Backoff;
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
const SIGNAL_CLI_LIST: &str =
    r#"{"accounts":[{"path":"123456","environment":"LIVE"}],"version":2}"#;
const EMPTY_LIST: &str = r#"{"accounts":[],"version":2}"#;
const DAEMON_LIST: &str = r#"{"version":1,"accounts":[{"path":"ab","importedFrom":"123456"}]}"#;

/// Acts on `import` and `import --undo` like the real one, files only. Control files beside it make it misbehave.
const FAKE_DAEMON: &str = r#"#!/bin/sh
here=$(dirname "$0")
dir=$2
echo "$*" >> "$here/calls"
if [ "$1" = --version ]; then echo "snowdrop-daemon 9.9.9"; exit 0; fi
case "$*" in
  *"import --undo"*)
    if [ -e "$here/fail-undo" ]; then echo "snowdrop-daemon: it has connected" >&2; exit 1; fi
    cp "$dir/data/signal-cli-before-daemon/accounts.json" "$dir/data/accounts.json"
    rm -rf "$dir/data/daemon" "$dir/data/signal-cli-before-daemon"
    echo '{"undone":true}' ;;
  *" import")
    if [ -e "$here/fail-import" ]; then echo "snowdrop-daemon: no room" >&2; exit 1; fi
    mkdir -p "$dir/data/daemon" "$dir/data/signal-cli-before-daemon"
    cp "$dir/data/accounts.json" "$dir/data/signal-cli-before-daemon/accounts.json"
    printf '%s' 'DAEMON_LIST' > "$dir/data/daemon/accounts.json"
    if [ -e "$here/unsavable" ]; then echo "not a database" > "$dir/data/daemon/ab.db"; fi
    printf '%s' 'EMPTY_LIST' > "$dir/data/accounts.json"
    echo '{"imported":{}}' ;;
  *)
    if [ -e "$here/fail-start" ]; then exit 3; fi
    exec "FAKE" "$@" ;;
esac
"#;

fn fake() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts/fake-signal-cli/signal-cli")
        .canonicalize()
        .unwrap()
}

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

fn write(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

#[derive(Default)]
struct Recorder {
    notices: Mutex<Vec<String>>,
    cursors: Mutex<Vec<String>>,
    payloads: Mutex<Vec<String>>,
}

impl EventSink for Recorder {
    fn event(&self, event: &HeldEvent) {
        self.payloads.lock().unwrap().push(event.data.to_string());
        self.cursors.lock().unwrap().push(event.cursor.clone());
    }
    fn state(&self, _: &StreamState) {}
    fn notice(&self, title: &str, body: &str) {
        self.notices
            .lock()
            .unwrap()
            .push(format!("{title}: {body}"));
    }
}

/// A vault holding `files`, and a service over it, under the test target directory.
struct Case {
    root: PathBuf,
    service: Arc<Service>,
    vault: Arc<VaultBridge>,
    recorder: Arc<Recorder>,
}

impl Case {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("switch-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let seed = root.join("seed");
        write(&seed.join("data/123456"), "account file");
        for (path, contents) in files {
            write(&seed.join(path), contents);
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
        let recorder = Arc::new(Recorder::default());
        let service = Service::with_timeouts(
            Paths {
                app_data_dir: app_data,
                data_dir: root.join("unused"),
                bundled: None,
            },
            recorder.clone(),
            Timeouts {
                backoff: Backoff {
                    initial: Duration::from_millis(50),
                    max: Duration::from_millis(200),
                    stable_after: Duration::from_secs(60),
                },
                grace: Duration::from_secs(2),
                start: Duration::from_secs(10),
                first_answer: Duration::from_secs(10),
            },
            vault.clone(),
        );
        Self {
            root,
            service,
            vault,
            recorder,
        }
    }

    fn daemon_path(&self) -> PathBuf {
        self.root
            .join("app-data/bin/snowdrop-daemon/snowdrop-daemon")
    }

    fn install_daemon(&self) {
        let script = FAKE_DAEMON
            .replace("DAEMON_LIST", DAEMON_LIST)
            .replace("EMPTY_LIST", EMPTY_LIST)
            .replace("FAKE", &fake().display().to_string());
        write(&self.daemon_path(), &script);
        std::fs::set_permissions(self.daemon_path(), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }

    fn flag(&self, name: &str) {
        write(&self.daemon_path().with_file_name(name), "");
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.daemon_path().with_file_name("calls")).unwrap_or_default()
    }

    async fn connect(&self) -> Result<PathBuf, Error> {
        let config = ConnectConfig::Spawn {
            binary_path: Some(fake().display().to_string()),
            account: None,
        };
        self.service
            .connect(config)
            .await
            .map(|info| info.binary.expect("a child").path)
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

    fn notices(&self) -> String {
        self.recorder.notices.lock().unwrap().join("\n")
    }

    async fn end(self) {
        self.service.shutdown().await;
        drop(self.vault);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn open_vault(root: &Path) -> Vault {
    Vault::open(
        &root.join("vault"),
        snowdrop_shell::aead::Key32::from_slice(&KEY).unwrap(),
        ID,
    )
    .unwrap()
}

const UNSWITCHED: &[(&str, &str)] = &[("data/accounts.json", SIGNAL_CLI_LIST)];
const SWITCHED: &[(&str, &str)] = &[
    ("data/accounts.json", EMPTY_LIST),
    ("data/daemon/accounts.json", DAEMON_LIST),
    (
        "data/signal-cli-before-daemon/accounts.json",
        SIGNAL_CLI_LIST,
    ),
];

#[tokio::test(flavor = "multi_thread")]
async fn without_an_imported_account_signal_cli_runs_as_before() {
    require_node!();
    let case = Case::new("plain", UNSWITCHED);
    case.install_daemon();
    assert_eq!(case.connect().await.unwrap(), fake());
    assert_eq!(case.calls(), "");
    assert_eq!(case.notices(), "");
    case.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_imported_account_runs_the_daemon_with_the_same_arguments() {
    require_node!();
    let case = Case::new("imported", SWITCHED);
    case.install_daemon();
    assert_eq!(case.connect().await.unwrap(), case.daemon_path());
    let expected = format!(
        "--config {} jsonRpc --receive-mode=manual --ignore-stories\n",
        case.root.join("runtime").display()
    );
    assert_eq!(case.calls(), expected);
    // Settings' connection test asks the program that runs, not signal-cli.
    let config = ConnectConfig::Spawn {
        binary_path: None,
        account: None,
    };
    let probed = case.service.probe(config).await.unwrap();
    assert_eq!(probed.version.as_deref(), Some("9.9.9"));
    assert_eq!(probed.binary.unwrap().path, case.daemon_path());
    case.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_imported_account_without_the_daemon_is_an_error_and_signal_cli_stays_off() {
    let case = Case::new("missing", SWITCHED);
    let error = case.connect().await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Config);
    assert!(
        error.message.contains("snowdrop-daemon"),
        "{}",
        error.message
    );
    assert_eq!(case.runtime("data/accounts.json").unwrap(), EMPTY_LIST);
    case.end().await;
}

/// An import killed before it handed the account over leaves a copy that must not outlive signal-cli's next run:
/// once signal-cli drops the account from its list, the copy would count.
#[tokio::test(flavor = "multi_thread")]
async fn leftovers_of_an_unfinished_import_are_removed_before_signal_cli_runs() {
    require_node!();
    let case = Case::new(
        "leftover",
        &[
            ("data/accounts.json", SIGNAL_CLI_LIST),
            ("data/daemon/accounts.json", DAEMON_LIST),
            ("data/daemon/ab.db", ""),
            (
                "data/signal-cli-before-daemon/accounts.json",
                SIGNAL_CLI_LIST,
            ),
        ],
    );
    case.install_daemon();
    assert_eq!(case.connect().await.unwrap(), fake());
    assert!(!case.root.join("runtime/data/daemon").exists());
    assert!(
        !case
            .root
            .join("runtime/data/signal-cli-before-daemon")
            .exists()
    );
    case.end().await;
}

/// The daemon's store is the only copy of an account signal-cli no longer lists. Without the list that names it, it is
/// not a leftover: nothing may delete it, and nothing starts.
#[tokio::test(flavor = "multi_thread")]
async fn a_store_is_never_taken_for_a_leftover_once_signal_cli_has_let_go_of_the_account() {
    for (name, list) in [
        ("list-gone", None),
        ("list-empty", Some(r#"{"version":1,"accounts":[]}"#)),
    ] {
        let mut files = vec![
            ("data/accounts.json", EMPTY_LIST),
            ("data/daemon/ab.db", ""),
        ];
        files.extend(list.map(|l| ("data/daemon/accounts.json", l)));
        let case = Case::new(name, &files);
        case.install_daemon();
        assert!(case.connect().await.is_err(), "{name}");
        assert!(case.runtime("data/daemon/ab.db").is_some(), "{name}");
        case.end().await;
    }
}

/// A daemon that tells one message to be acknowledged, and records what it is sent.
const TELLING_DAEMON: &str = r#"#!/bin/sh
here=$(dirname "$0")
while IFS= read -r line; do
  echo "$line" >> "$here/lines"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"version"'*) echo '{"jsonrpc":"2.0","id":'$id',"result":{"version":"9"}}' ;;
    *'"method":"subscribeReceive"'*)
      echo '{"jsonrpc":"2.0","id":'$id',"result":0}'
      echo '{"jsonrpc":"2.0","method":"receive","params":{"subscription":0,"acknowledgeId":7,"result":{"account":"+1"}}}' ;;
    *) echo '{"jsonrpc":"2.0","id":'$id',"result":{}}' ;;
  esac
done
"#;

#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_is_told_what_the_ui_has_stored() {
    let case = Case::new("acknowledge", SWITCHED);
    write(&case.daemon_path(), TELLING_DAEMON);
    std::fs::set_permissions(case.daemon_path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let lines =
        || std::fs::read_to_string(case.daemon_path().with_file_name("lines")).unwrap_or_default();
    case.connect().await.unwrap();
    case.service
        .subscribe(Some("+1".into()), String::new())
        .await
        .unwrap();
    eventually(|| !case.recorder.cursors.lock().unwrap().is_empty()).await;
    assert!(lines().contains(r#""acknowledge":true"#), "{}", lines());
    assert!(
        !lines().contains("acknowledgeReceive"),
        "not before the UI stored it: {}",
        lines()
    );
    let cursor = case.recorder.cursors.lock().unwrap()[0].clone();
    case.service.acknowledge(&cursor);
    eventually(|| lines().contains("acknowledgeReceive")).await;
    let sent = lines()
        .lines()
        .find(|l| l.contains("acknowledgeReceive"))
        .unwrap()
        .to_owned();
    assert!(
        sent.contains(r#""ids":[7]"#) && sent.contains(r#""account":"+1""#),
        "{sent}"
    );
    // The UI sees the payload signal-cli would give it, without the id.
    assert_eq!(
        *case.recorder.payloads.lock().unwrap(),
        [r#"{"account":"+1"}"#]
    );
    case.end().await;
}

async fn eventually(mut check: impl FnMut() -> bool) {
    for _ in 0..500 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_list_that_cannot_be_read_starts_nothing() {
    // Valid JSON, since the vault does not save a half-written one, but not an account list.
    let case = Case::new(
        "corrupt",
        &[
            ("data/accounts.json", SIGNAL_CLI_LIST),
            ("data/daemon/accounts.json", "{}"),
        ],
    );
    assert!(case.connect().await.is_err());
    assert_eq!(case.runtime("data/daemon/accounts.json").unwrap(), "{}");
    case.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_imports_commits_and_starts_the_daemon() {
    require_node!();
    let case = Case::new("switch", UNSWITCHED);
    case.install_daemon();
    case.service.request_switch(Switch::ToDaemon);
    assert_eq!(case.connect().await.unwrap(), case.daemon_path());
    assert_eq!(
        case.committed("data/daemon/accounts.json").unwrap(),
        DAEMON_LIST
    );
    assert_eq!(case.committed("data/accounts.json").unwrap(), EMPTY_LIST);
    assert!(
        case.notices().contains("now runs on snowdrop-daemon"),
        "{}",
        case.notices()
    );
    case.end().await;
}

async fn assert_still_signal_cli(case: Case, reason: &str) {
    assert_eq!(case.connect().await.unwrap(), fake());
    assert_eq!(case.runtime("data/accounts.json").unwrap(), SIGNAL_CLI_LIST);
    assert_eq!(
        case.committed("data/accounts.json").unwrap(),
        SIGNAL_CLI_LIST
    );
    assert_eq!(case.committed("data/daemon/accounts.json"), None);
    assert!(case.notices().contains(reason), "{}", case.notices());
    case.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_import_changes_nothing_and_says_why() {
    require_node!();
    let case = Case::new("import-fails", UNSWITCHED);
    case.install_daemon();
    case.flag("fail-import");
    case.service.request_switch(Switch::ToDaemon);
    assert_still_signal_cli(case, "no room").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_without_the_daemon_binary_changes_nothing_and_says_why() {
    require_node!();
    let case = Case::new("no-binary", UNSWITCHED);
    case.service.request_switch(Switch::ToDaemon);
    assert_still_signal_cli(case, "snowdrop-daemon").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_the_vault_cannot_save_is_undone() {
    require_node!();
    let case = Case::new("unsavable", UNSWITCHED);
    case.install_daemon();
    case.flag("unsavable");
    case.service.request_switch(Switch::ToDaemon);
    assert_still_signal_cli(case, "couldn't be copied").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_does_not_start_after_the_import_gives_the_account_back() {
    require_node!();
    let case = Case::new("no-start", UNSWITCHED);
    case.install_daemon();
    case.flag("fail-start");
    case.service.request_switch(Switch::ToDaemon);
    assert_still_signal_cli(case, "didn't start").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_back_commits_and_starts_signal_cli() {
    require_node!();
    let case = Case::new("back", SWITCHED);
    case.install_daemon();
    case.service.request_switch(Switch::Back);
    assert_eq!(case.connect().await.unwrap(), fake());
    assert_eq!(
        case.committed("data/accounts.json").unwrap(),
        SIGNAL_CLI_LIST
    );
    assert_eq!(case.committed("data/daemon/accounts.json"), None);
    assert!(
        case.notices().contains("back on signal-cli"),
        "{}",
        case.notices()
    );
    case.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_switch_back_stays_on_the_daemon_and_says_why() {
    require_node!();
    let case = Case::new("back-refused", SWITCHED);
    case.install_daemon();
    case.flag("fail-undo");
    case.service.request_switch(Switch::Back);
    assert_eq!(case.connect().await.unwrap(), case.daemon_path());
    assert_eq!(
        case.committed("data/daemon/accounts.json").unwrap(),
        DAEMON_LIST
    );
    assert!(
        case.notices().contains("it has connected"),
        "{}",
        case.notices()
    );
    case.end().await;
}
