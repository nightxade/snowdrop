//! The child-process manager and the service against the fake signal-cli
//! (scripts/fake-signal-cli/signal-cli, a Node script speaking jsonRpc on
//! stdio), and external-daemon mode against a tiny in-process HTTP daemon.
//! Tests that need the fake are skipped when `node` isn't installed.

// Carried over from the Tauri shell: a failed step should end the test, and style lints are left alone.
#![allow(clippy::unwrap_used, clippy::pedantic)]

use serde_json::{Value, json};
use snowdrop_shell::config::ConnectConfig;
use snowdrop_shell::error::{Error, ErrorKind};
use snowdrop_shell::events::HeldEvent;
use snowdrop_shell::process::{Backoff, ProcessOptions, ProcessState, RpcProcess};
use snowdrop_shell::service::{EventSink, Paths, Prespawn, Service, StreamState, Timeouts};
use snowdrop_shell::startup::{LastConnect, LastConnectFile};
use snowdrop_shell::vault_bridge::VaultBridge;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

/// A `log::Log` that just remembers every record, so
/// `process::drain_stderr`'s routing of signal-cli's stderr through the
/// `log` crate (target `signal-cli`) can be checked without going through
/// the real app-wide logger (`applog`, which this test binary never
/// installs — that's `applog`'s own unit tests' job). Installed once, since
/// `log::set_logger` only accepts one logger per process and every test in
/// this file shares one.
struct CapturingLogger(Mutex<Vec<String>>);

static CAPTURE: OnceLock<CapturingLogger> = OnceLock::new();

impl log::Log for CapturingLogger {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        self.0.lock().unwrap().push(format!(
            "{}|{}|{}",
            record.target(),
            record.level(),
            record.args()
        ));
    }
    fn flush(&self) {}
}

fn capturing_logger() -> &'static CapturingLogger {
    let logger = CAPTURE.get_or_init(|| CapturingLogger(Mutex::new(Vec::new())));
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        log::set_max_level(log::LevelFilter::Trace);
        let _ = log::set_logger(logger);
    });
    logger
}

fn fake() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts/fake-signal-cli/signal-cli")
        .canonicalize()
        .unwrap()
}

fn have_node() -> bool {
    std::process::Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

macro_rules! require_node {
    () => {
        if !have_node() {
            eprintln!("skipped: node isn't installed");
            return;
        }
    };
}

/// Inside the target directory (never signal-cli's real data in ~/.local/share).
fn temp_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("snowdrop-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fast_backoff() -> Backoff {
    Backoff {
        initial: Duration::from_millis(50),
        max: Duration::from_millis(200),
        stable_after: Duration::from_secs(60),
    }
}

async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<HeldEvent>>,
    states: Mutex<Vec<StreamState>>,
}

impl EventSink for Recorder {
    fn event(&self, event: &HeldEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
    fn state(&self, state: &StreamState) {
        self.states.lock().unwrap().push(state.clone());
    }
}

impl Recorder {
    fn messages(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .map(|e| {
                e.data
                    .pointer("/envelope/dataMessage/message")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned()
            })
            .collect()
    }
}

fn spawn_config() -> ConnectConfig {
    ConnectConfig::Spawn {
        binary_path: Some(fake().display().to_string()),
        account: None,
    }
}

fn service(dir: &Path, recorder: Arc<Recorder>) -> Arc<Service> {
    Service::with_timeouts(
        Paths {
            app_data_dir: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            bundled: None,
        },
        recorder,
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        VaultBridge::disabled(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn process_matches_responses_and_forwards_notifications() {
    require_node!();
    let dir = temp_dir("process");
    let logger = capturing_logger();
    let notes = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
    let sink = notes.clone();
    let process = RpcProcess::start(
        ProcessOptions {
            program: fake(),
            fallback: None,
            args: snowdrop_shell::config::spawn_args(&dir, None),
            envs: Vec::new(),
            current_dir: None,
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
        },
        Arc::new(move |m, p| sink.lock().unwrap().push((m, p))),
        Arc::new(|_| {}),
    );
    process.wait_running(Duration::from_secs(10)).await.unwrap();
    // Concurrent requests come back matched to the right callers.
    let (a, b, c) = tokio::join!(
        process.request("listAccounts", None, Duration::from_secs(10)),
        process.request("version", None, Duration::from_secs(10)),
        process.request("nope", None, Duration::from_secs(10)),
    );
    assert_eq!(a.unwrap()["result"][0]["number"], "+15550001");
    assert_eq!(b.unwrap()["result"]["version"], "0.0.0-fake");
    assert_eq!(c.unwrap()["error"]["code"], -32601);
    let mut params = serde_json::Map::new();
    params.insert("account".into(), json!("+15550001"));
    let sub = process
        .request("subscribeReceive", Some(&params), Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(sub["result"], 0);
    eventually("two notifications", || notes.lock().unwrap().len() == 2).await;
    let (method, params) = notes.lock().unwrap()[0].clone();
    assert_eq!(method, "receive");
    assert_eq!(params["subscription"], 0);
    assert_eq!(params["result"]["account"], "+15550001");
    assert_eq!(process.pending_count(), 0);
    // stderr was routed through the log crate at target "signal-cli".
    eventually("stderr reached the logger", || {
        logger
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.starts_with("signal-cli|") && l.contains("fake signal-cli started"))
    })
    .await;
    process.shutdown().await;
    assert_eq!(process.state(), ProcessState::Stopped);
    assert_eq!(
        process
            .request("version", None, Duration::from_secs(1))
            .await
            .unwrap_err()
            .kind,
        ErrorKind::Unreachable
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn process_restarts_after_a_crash() {
    require_node!();
    let dir = temp_dir("restart");
    std::fs::write(dir.join("fake.json"), r#"{"crashAfter":1}"#).unwrap();
    let states = Arc::new(Mutex::new(Vec::<ProcessState>::new()));
    let sink = states.clone();
    let process = RpcProcess::start(
        ProcessOptions {
            program: fake(),
            fallback: None,
            args: snowdrop_shell::config::spawn_args(&dir, None),
            envs: Vec::new(),
            current_dir: None,
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
        },
        Arc::new(|_, _| {}),
        Arc::new(move |s| sink.lock().unwrap().push(s.clone())),
    );
    assert_eq!(
        process.wait_running(Duration::from_secs(10)).await.unwrap(),
        1
    );
    process
        .request("version", None, Duration::from_secs(10))
        .await
        .unwrap();
    eventually("a restart", || {
        states
            .lock()
            .unwrap()
            .iter()
            .any(|s| matches!(s, ProcessState::Running { generation: 2 }))
    })
    .await;
    assert!(
        states
            .lock()
            .unwrap()
            .iter()
            .any(|s| matches!(s, ProcessState::Restarting { attempt: 1, .. }))
    );
    process.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn process_runs_in_the_directory_it_is_given() {
    require_node!();
    let dir = temp_dir("process-cwd");
    let cwd = temp_dir("process-cwd-run");
    let process = RpcProcess::start(
        ProcessOptions {
            program: fake(),
            fallback: None,
            args: snowdrop_shell::config::spawn_args(&dir, None),
            envs: Vec::new(),
            current_dir: Some(cwd.clone()),
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
        },
        Arc::new(|_, _| {}),
        Arc::new(|_| {}),
    );
    process.wait_running(Duration::from_secs(10)).await.unwrap();
    let reply = process
        .request("cwd", None, Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(
        PathBuf::from(reply["result"]["cwd"].as_str().unwrap()),
        cwd.canonicalize().unwrap()
    );
    process.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_program_is_reported_not_retried() {
    let dir = temp_dir("missing");
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder);
    let config = ConnectConfig::Spawn {
        binary_path: Some("/nonexistent/signal-cli".into()),
        account: None,
    };
    let error = svc.connect(config).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotInstalled);
    assert!(error.message.contains("Install signal-cli"));
    // An invalid account never reaches the command line.
    let bad = ConnectConfig::Spawn {
        binary_path: Some(fake().display().to_string()),
        account: Some("--help".into()),
    };
    assert_eq!(svc.connect(bad).await.unwrap_err().kind, ErrorKind::Config);
}

#[tokio::test(flavor = "multi_thread")]
async fn service_delivers_events_with_resumable_cursors() {
    require_node!();
    let dir = temp_dir("service");
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder.clone());
    let info = svc.connect(spawn_config()).await.unwrap();
    assert_eq!(info.version.as_deref(), Some("0.0.0-fake"));
    let run = svc
        .subscribe(Some("+15550001".into()), String::new())
        .await
        .unwrap();
    eventually("two events", || recorder.events.lock().unwrap().len() == 2).await;
    assert_eq!(recorder.messages(), ["fake message 1", "fake message 2"]);
    let cursors: Vec<String> = recorder
        .events
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.cursor.clone())
        .collect();
    assert_eq!(cursors, [format!("{run}:1"), format!("{run}:2")]);
    assert!(recorder.states.lock().unwrap().contains(&StreamState::Open));

    // The UI stored the first; a reloaded webview resumes after it.
    svc.acknowledge(&cursors[0]);
    recorder.events.lock().unwrap().clear();
    svc.subscribe(Some("+15550001".into()), cursors[0].clone())
        .await
        .unwrap();
    assert_eq!(recorder.messages(), ["fake message 2"]);
    // A cursor from another run replays what's still held, never a guess.
    recorder.events.lock().unwrap().clear();
    svc.subscribe(Some("+15550001".into()), "oldrun:99".into())
        .await
        .unwrap();
    assert_eq!(recorder.messages(), ["fake message 2"]);
    svc.acknowledge(&cursors[1]);
    recorder.events.lock().unwrap().clear();
    svc.subscribe(Some("+15550001".into()), String::new())
        .await
        .unwrap();
    assert!(recorder.events.lock().unwrap().is_empty());

    // Requests go through; subscriptions stay Snowdrop's business.
    let reply = svc
        .request("listAccounts", None, Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(
        reply["result"][0]["aci"],
        "11111111-1111-4111-8111-111111111111"
    );
    assert_eq!(
        svc.request("subscribeReceive", None, Duration::from_secs(1))
            .await
            .unwrap_err()
            .kind,
        ErrorKind::Config
    );
    // Reconnecting with the same settings keeps the running child.
    let pid = std::fs::read_to_string(dir.join("fake.pid")).unwrap();
    svc.connect(spawn_config()).await.unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("fake.pid")).unwrap(), pid);

    // Exit stops signal-cli.
    svc.shutdown().await;
    let proc = PathBuf::from(format!("/proc/{}", pid.trim()));
    eventually("signal-cli to exit", || !proc.exists()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_forces_a_fresh_process_even_when_connect_would_reuse_it() {
    require_node!();
    let dir = temp_dir("force-restart");
    // Simulates signal-cli's MultiAccountManager dropping the only account
    // after a transient failure checking it against the server on startup
    // (AccountCheckException): it answers, but with zero accounts, and (per
    // signal-cli's own behaviour) would never pick the account up on its own
    // without a fresh process.
    std::fs::write(dir.join("fake.json"), r#"{"accounts":[]}"#).unwrap();
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder);
    svc.connect(spawn_config()).await.unwrap();
    let empty = svc
        .request("listAccounts", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(empty["result"], Value::Array(vec![]));
    let pid = std::fs::read_to_string(dir.join("fake.pid")).unwrap();

    // An ordinary reconnect with the same settings keeps the same (still
    // account-less) child — this is the bug: nothing about `connect` alone
    // ever gives signal-cli another chance to load the account.
    svc.connect(spawn_config()).await.unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("fake.pid")).unwrap(), pid);
    let still_empty = svc
        .request("listAccounts", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(still_empty["result"], Value::Array(vec![]));

    // The account is now loadable (the hiccup passed); `restart` is the only
    // thing that gives the fake (standing in for signal-cli) a fresh process
    // to notice.
    std::fs::write(
        dir.join("fake.json"),
        r#"{"accounts":[{"number":"+15550001","aci":"11111111-1111-4111-8111-111111111111"}]}"#,
    )
    .unwrap();
    svc.restart(spawn_config()).await.unwrap();
    assert_ne!(
        std::fs::read_to_string(dir.join("fake.pid")).unwrap(),
        pid,
        "restart should spawn a new process"
    );
    let reply = svc
        .request("listAccounts", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(reply["result"][0]["number"], "+15550001");

    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn service_resubscribes_after_a_restart() {
    require_node!();
    let dir = temp_dir("resubscribe");
    // version, subscribeReceive, listAccounts → crash; the restart delivers again.
    std::fs::write(dir.join("fake.json"), r#"{"crashAfter":3,"messages":1}"#).unwrap();
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder.clone());
    svc.connect(spawn_config()).await.unwrap();
    svc.subscribe(None, String::new()).await.unwrap();
    eventually("the first event", || {
        recorder.events.lock().unwrap().len() == 1
    })
    .await;
    let _ = svc
        .request("listAccounts", None, Duration::from_secs(5))
        .await;
    eventually("an event from the restarted child", || {
        recorder.events.lock().unwrap().len() >= 2
    })
    .await;
    let states = recorder.states.lock().unwrap().clone();
    assert!(
        states
            .iter()
            .any(|s| matches!(s, StreamState::Waiting { .. })),
        "{states:?}"
    );
    assert_eq!(states.last(), Some(&StreamState::Open), "{states:?}");
    svc.shutdown().await;
}

/// A restarted child whose first `subscribeReceive` fails: the renewal is
/// retried (with backoff) until it works, instead of leaving the stream
/// "waiting" for good.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_resubscribe_after_a_restart_is_retried() {
    require_node!();
    let dir = temp_dir("resubscribe-retry");
    // version, subscribeReceive, listAccounts → crash; on the second start the
    // first subscribeReceive is refused, the next one works.
    std::fs::write(
        dir.join("fake.json"),
        r#"{"crashAfter":3,"messages":1,"failFirstSubscribeFromStart":2}"#,
    )
    .unwrap();
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder.clone());
    svc.connect(spawn_config()).await.unwrap();
    svc.subscribe(None, String::new()).await.unwrap();
    eventually("the first event", || {
        recorder.events.lock().unwrap().len() == 1
    })
    .await;
    let _ = svc
        .request("listAccounts", None, Duration::from_secs(5))
        .await;
    eventually("an event from the restarted child", || {
        recorder.events.lock().unwrap().len() >= 2
    })
    .await;
    let states = recorder.states.lock().unwrap().clone();
    let failed_at = states.iter().position(|s| matches!(s, StreamState::Waiting { reason, .. } if reason.contains("subscribeReceive failed")));
    assert!(
        failed_at.is_some(),
        "the refused renewal should have been reported: {states:?}"
    );
    assert_eq!(states.last(), Some(&StreamState::Open), "{states:?}");
    svc.shutdown().await;
}

/// A request that is never answered (a `finishLink` waiting for a scan) must
/// not hold shutdown up: stdin closes at once and signal-cli exits.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_does_not_wait_for_a_request_that_is_never_answered() {
    require_node!();
    let dir = temp_dir("shutdown-held-request");
    std::fs::write(dir.join("fake.json"), r#"{"hang":["finishLink"]}"#).unwrap();
    let svc = service(&dir, Arc::new(Recorder::default()));
    svc.connect(spawn_config()).await.unwrap();
    let held = {
        let svc = svc.clone();
        tokio::spawn(async move {
            svc.request("finishLink", None, Duration::from_secs(60))
                .await
        })
    };
    // Let the request reach the child.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let pid = std::fs::read_to_string(dir.join("fake.pid")).unwrap();

    let started = Instant::now();
    // The grace period is 2 s; anything near the request's 60 s is the bug.
    tokio::time::timeout(Duration::from_secs(6), svc.shutdown())
        .await
        .expect("shutdown waited for the open request");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "shutdown took {:?}",
        started.elapsed()
    );
    let proc = PathBuf::from(format!("/proc/{}", pid.trim()));
    eventually("signal-cli to exit", || !proc.exists()).await;
    // The caller is released with an error rather than left hanging.
    let result = tokio::time::timeout(Duration::from_secs(5), held)
        .await
        .expect("the held request was never released")
        .unwrap();
    assert!(result.is_err());
}

/// Quitting (or erasing) while signal-cli is still starting stops it at once;
/// it doesn't wait for the start to finish behind the `active` lock.
#[tokio::test(flavor = "multi_thread")]
async fn stop_backend_cancels_a_connect_that_is_still_starting() {
    require_node!();
    let dir = temp_dir("stop-mid-start");
    // The first answer comes after 20 s, far longer than this test allows.
    std::fs::write(dir.join("fake.json"), r#"{"delayMs":{"version":20000}}"#).unwrap();
    let svc = service(&dir, Arc::new(Recorder::default()));
    let connecting = {
        let svc = svc.clone();
        tokio::spawn(async move { svc.connect(spawn_config()).await })
    };
    eventually("signal-cli to be spawned", || starts(&dir) == 1).await;
    // Past the spawn, into the wait for the first answer.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let pid = std::fs::read_to_string(dir.join("fake.pid")).unwrap();

    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(6), svc.stop_backend())
        .await
        .expect("stop_backend waited for the start");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stop_backend took {:?}",
        started.elapsed()
    );
    let result = tokio::time::timeout(Duration::from_secs(5), connecting)
        .await
        .expect("the connect never returned")
        .unwrap();
    assert!(result.is_err(), "a stopped connect must not report success");
    let proc = PathBuf::from(format!("/proc/{}", pid.trim()));
    eventually("signal-cli to exit", || !proc.exists()).await;
}

fn service_with_grace(dir: &Path, grace: Duration) -> Arc<Service> {
    Service::with_timeouts(
        Paths {
            app_data_dir: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        Timeouts {
            backoff: fast_backoff(),
            grace,
            ..Timeouts::default()
        },
        VaultBridge::disabled(),
    )
}

/// A child that ignores the stdin close is killed once the grace period is
/// over: shutdown takes about that long, and leaves no process.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_ignores_stdin_close_is_killed_after_the_grace_period() {
    require_node!();
    let dir = temp_dir("kill-after-grace");
    std::fs::write(dir.join("fake.json"), r#"{"ignoreStdinClose":true}"#).unwrap();
    let svc = service_with_grace(&dir, Duration::from_millis(800));
    svc.connect(spawn_config()).await.unwrap();
    let pid = std::fs::read_to_string(dir.join("fake.pid")).unwrap();
    let proc = PathBuf::from(format!("/proc/{}", pid.trim()));

    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(8), svc.shutdown())
        .await
        .expect("shutdown never finished");
    let took = started.elapsed();
    assert!(
        took >= Duration::from_millis(700),
        "it was killed before the grace period was up: {took:?}"
    );
    assert!(took < Duration::from_secs(5), "shutdown took {took:?}");
    eventually("the child to be gone", || !proc.exists()).await;
}

/// The Exit handler's budget covers stopping signal-cli only: when that
/// overruns, `shutdown_within` gives up on it at the budget (instead of the
/// whole grace period) and still goes on to the vault stage.
#[tokio::test(flavor = "multi_thread")]
async fn shutdown_within_gives_up_on_a_slow_stop_at_its_budget() {
    require_node!();
    let dir = temp_dir("exit-budget");
    std::fs::write(dir.join("fake.json"), r#"{"ignoreStdinClose":true}"#).unwrap();
    // A long grace period, so only the budget can end this early.
    let svc = service_with_grace(&dir, Duration::from_secs(20));
    svc.connect(spawn_config()).await.unwrap();
    let pid = std::fs::read_to_string(dir.join("fake.pid")).unwrap();

    let started = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(8),
        svc.shutdown_within(Duration::from_millis(400)),
    )
    .await
    .expect("shutdown_within ignored its budget");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "took {:?}",
        started.elapsed()
    );
    // Left to stop in the background; clean up so no process outlives the test.
    let _ = std::process::Command::new("kill")
        .arg("-9")
        .arg(pid.trim())
        .status();
}

/// A start that fails (here: cancelled by a stop) hands its error back at
/// once; it doesn't wait out a child that ignores stdin close.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_start_returns_its_error_without_waiting_for_the_child_to_stop() {
    require_node!();
    let dir = temp_dir("failed-start-prompt");
    // Never answers `version`, and won't leave when stdin closes.
    std::fs::write(
        dir.join("fake.json"),
        r#"{"hang":["version"],"ignoreStdinClose":true}"#,
    )
    .unwrap();
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.clone(),
            data_dir: dir.clone(),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(20),
            first_answer: Duration::from_millis(500),
            ..Timeouts::default()
        },
        VaultBridge::disabled(),
    );
    let started = Instant::now();
    let result = svc.connect(spawn_config()).await;
    assert!(result.is_err());
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the error came back after {:?}",
        started.elapsed()
    );
    let pid = std::fs::read_to_string(dir.join("fake.pid")).unwrap();
    let _ = std::process::Command::new("kill")
        .arg("-9")
        .arg(pid.trim())
        .status();
}

/// A minimal signal-cli HTTP daemon: /api/v1/check, /api/v1/rpc and one SSE burst.
fn http_daemon() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let log = log.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                let mut length = 0usize;
                let mut last_event_id = String::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    let lower = header.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap();
                    }
                    if lower.starts_with("last-event-id:") {
                        last_event_id = header.split_once(':').unwrap().1.trim().to_owned();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_owned();
                log.lock()
                    .unwrap()
                    .push(format!("{path} last-event-id={last_event_id}"));
                let reply = |stream: &mut std::net::TcpStream, ty: &str, body: &str| {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                };
                if path == "/api/v1/check" {
                    reply(&mut stream, "text/plain", "");
                } else if path == "/api/v1/rpc" {
                    let request: Value = serde_json::from_slice(&body).unwrap();
                    let result = match request["method"].as_str() {
                        Some("listAccounts") => json!([{ "number": "+15550009", "aci": null }]),
                        _ => json!({ "ok": true }),
                    };
                    reply(
                        &mut stream,
                        "application/json",
                        &json!({ "jsonrpc": "2.0", "result": result, "id": request["id"] })
                            .to_string(),
                    );
                } else if path.starts_with("/api/v1/events") {
                    let events = ":keep-alive\n\nid:7\nevent:receive\ndata:{\"envelope\":{\"dataMessage\":{\"message\":\"over http\"}}}\n\n";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{events}"
                    );
                    std::thread::sleep(Duration::from_millis(300));
                }
            });
        }
    });
    (base, seen)
}

#[tokio::test(flavor = "multi_thread")]
async fn external_daemon_mode_proxies_requests_and_events() {
    let (base, seen) = http_daemon();
    let dir = temp_dir("external");
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder.clone());
    let config = ConnectConfig::External { url: base.clone() };
    let probe = svc.probe(config.clone()).await.unwrap();
    assert_eq!(probe.accounts, Some(1));
    svc.connect(config).await.unwrap();
    let reply = svc
        .request("listGroups", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(reply["result"]["ok"], true);
    svc.subscribe(Some("+15550009".into()), "sse:5".into())
        .await
        .unwrap();
    eventually("an SSE event", || {
        !recorder.events.lock().unwrap().is_empty()
    })
    .await;
    let event = recorder.events.lock().unwrap()[0].clone();
    assert_eq!(event.cursor, "sse:7");
    assert_eq!(
        event.data["envelope"]["dataMessage"]["message"],
        "over http"
    );
    let log = seen.lock().unwrap().clone();
    assert!(
        log.iter()
            .any(|l| l == "/api/v1/events?account=%2B15550009 last-event-id=5"),
        "{log:?}"
    );
    // Not a loopback address: refused before any connection.
    let remote = ConnectConfig::External {
        url: "http://192.0.2.1:8080".into(),
    };
    assert_eq!(
        svc.connect(remote).await.unwrap_err().kind,
        ErrorKind::Config
    );
    svc.shutdown().await;
}

/// The sidecar `tauri-build` copies next to the app binary (target/<profile>/signal-cli).
fn real_signal_cli() -> Option<PathBuf> {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent()?;
    ["debug", "release"]
        .iter()
        .map(|p| target.join(p).join("signal-cli"))
        .find(|p| p.is_file())
}

/// Genuine signal-cli (the pinned native build, fetched by scripts/fetch-signal-cli.mjs)
/// over stdio, in multi-account mode with an empty data directory: no account needed.
#[tokio::test(flavor = "multi_thread")]
async fn real_signal_cli_speaks_json_rpc_over_stdio() {
    let Some(program) = real_signal_cli() else {
        eprintln!(
            "skipped: no bundled signal-cli (run scripts/fetch-signal-cli.mjs and cargo build)"
        );
        return;
    };
    let dir = temp_dir("real");
    let recorder = Arc::new(Recorder::default());
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.clone(),
            data_dir: dir.join("data"),
            bundled: Some(program),
        },
        recorder.clone(),
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(5),
            ..Timeouts::default()
        },
        VaultBridge::disabled(),
    );
    let bundled = ConnectConfig::Spawn {
        binary_path: None,
        account: None,
    };
    let probe = svc.probe(bundled.clone()).await.unwrap();
    assert!(
        probe
            .version
            .as_deref()
            .is_some_and(|v| v.starts_with("0.")),
        "{probe:?}"
    );
    let info = svc.connect(bundled).await.unwrap();
    assert_eq!(info.version, probe.version);
    let accounts = svc
        .request("listAccounts", None, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(accounts["result"], json!([]));
    let unknown = svc
        .request("noSuchMethod", None, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(unknown["error"]["code"], -32601);
    let groups = svc
        .request("listGroups", None, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(groups["error"]["code"], -32602, "{groups}");
    // Subscribing with no accounts still answers (subscription 0), and nothing arrives.
    svc.subscribe(None, String::new()).await.unwrap();
    assert!(recorder.states.lock().unwrap().contains(&StreamState::Open));
    assert!(recorder.events.lock().unwrap().is_empty());
    let started = Instant::now();
    svc.shutdown().await;
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Without a vault the child still doesn't inherit the app's working
/// directory: it runs in the app data dir.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_vault_the_child_runs_in_the_app_data_dir() {
    require_node!();
    let dir = temp_dir("cwd-no-vault");
    std::fs::create_dir_all(dir.join("app-data")).unwrap();
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.join("app-data"),
            data_dir: dir.join("signal-cli-data"),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        VaultBridge::disabled(),
    );
    svc.connect(spawn_config()).await.unwrap();
    let cwd = svc
        .request("cwd", None, Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(
        PathBuf::from(cwd["result"]["cwd"].as_str().unwrap()),
        dir.join("app-data").canonicalize().unwrap()
    );
    svc.shutdown().await;
}

/// One pre-populated vault plus the `(Vault, PathBuf, InstanceLock)` triple a
/// real `StorageService::vault_session_parts()` would hand over — built
/// straight from `Vault`/`InstanceLock`, so this test never needs a real
/// `StorageService` or keyring. Mirrors `vault_bridge`'s own unit test
/// fixture, kept here too since it exercises the vault through a real
/// `Service` and the fake signal-cli rather than in isolation.
fn vault_fixture(dir: &Path) -> snowdrop_shell::storage::VaultSessionParts {
    use snowdrop_shell::aead::Key32;
    use snowdrop_shell::vault::{InstanceLock, VAULT_ID_LEN, Vault};
    let vault = Vault::open(&dir.join("vault"), Key32::random(), [1u8; VAULT_ID_LEN]).unwrap();
    let lock = InstanceLock::acquire(&dir.join("app-data")).unwrap();
    (vault, dir.join("runtime"), lock)
}

/// End to end through a real `Service`: a managed child spawns against the
/// vault's runtime dir (not `paths.data_dir`), and `shutdown` stops it
/// *before* the vault's final sync and wipe — if it stopped the other way
/// round, the still-running fake signal-cli would still hold `fake.pid` open
/// in the runtime dir while the vault wiped it out from under it.
#[tokio::test(flavor = "multi_thread")]
async fn vault_backed_service_spawns_into_the_runtime_dir_and_stops_signal_cli_before_wiping_it() {
    require_node!();
    let dir = temp_dir("vault-backed");
    let parts = Mutex::new(Some(vault_fixture(&dir)));
    let (vault, vault_rx) = VaultBridge::new(
        false,
        Box::new(|| true),
        Box::new(move || {
            parts
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| Error::new(ErrorKind::StorageLocked, "taken"))
        }),
    );
    tokio::spawn(snowdrop_shell::vault_bridge::run_sync_loop(
        vault.clone(),
        vault_rx,
    ));

    let recorder = Arc::new(Recorder::default());
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.clone(),
            data_dir: dir.join("plaintext-should-not-be-used"),
            bundled: None,
        },
        recorder,
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        vault,
    );
    svc.connect(spawn_config()).await.unwrap();
    // It also runs there, so a crash dump (JVM `hs_err_pid*.log`, GraalVM
    // `svm_err_*.md`) lands in RAM and not in the app's own working directory.
    let cwd = svc
        .request("cwd", None, Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(
        PathBuf::from(cwd["result"]["cwd"].as_str().unwrap()),
        dir.join("runtime").canonicalize().unwrap()
    );
    // The managed child's pid file landed in the vault's runtime dir, never
    // in the plaintext fallback (docs/agents/ENCRYPTION.md: "Snowdrop never lets
    // its folder exist on disk in plaintext").
    assert!(dir.join("runtime/fake.pid").exists());
    assert!(!dir.join("plaintext-should-not-be-used").exists());
    let pid = std::fs::read_to_string(dir.join("runtime/fake.pid")).unwrap();

    svc.shutdown().await;
    // Stopped, before the runtime dir was wiped out from under it: if the
    // vault had wiped first, this would either still find the process alive
    // or (worse) have raced a still-running signal-cli writing to a
    // directory that was disappearing underneath it.
    assert!(
        !PathBuf::from(format!("/proc/{}", pid.trim())).exists(),
        "signal-cli must have exited before shutdown returns"
    );
    assert!(
        !dir.join("runtime").exists(),
        "the runtime dir must be wiped only after signal-cli stopped"
    );
}

/// A service whose vault already holds two attachments and a preview, none of them in the runtime dir: what a
/// launch finds after they were synced earlier. `settings` is the fake's `fake.json`.
async fn service_with_old_attachments(
    dir: &Path,
    settings: &str,
) -> (Arc<Service>, Arc<VaultBridge>) {
    let (sealed, runtime, lock) = vault_fixture(dir);
    let seed = dir.join("seed");
    std::fs::create_dir_all(seed.join("attachments")).unwrap();
    for name in ["gone.jpg", "gone.jpg.preview", "kept.jpg"] {
        std::fs::write(seed.join("attachments").join(name), name).unwrap();
    }
    sealed.sync(&seed).unwrap();
    let parts = Mutex::new(Some((sealed, runtime, lock)));
    let (vault, _rx) = VaultBridge::new(
        false,
        Box::new(|| true),
        Box::new(move || {
            parts
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| Error::new(ErrorKind::StorageLocked, "taken"))
        }),
    );
    let runtime = vault.spawn_config_dir(dir).unwrap();
    std::fs::write(runtime.join("fake.json"), settings).unwrap();
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.to_path_buf(),
            data_dir: dir.join("unused"),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        vault.clone(),
    );
    svc.connect(spawn_config()).await.unwrap();
    (svc, vault)
}

/// Which of the vault's attachments can still be brought back.
fn restorable(vault: &VaultBridge, dir: &Path) -> Vec<&'static str> {
    ["gone.jpg", "gone.jpg.preview", "kept.jpg"]
        .into_iter()
        .filter(|name| {
            vault.ensure_attachment(name).unwrap();
            dir.join("runtime/attachments").join(name).exists()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_attachment_also_removes_the_vaults_copy_of_one_not_in_ram() {
    require_node!();
    let dir = temp_dir("delete-old-attachment");
    let (svc, vault) = service_with_old_attachments(&dir, "{}").await;
    let params = serde_json::json!({ "ids": ["gone.jpg"] })
        .as_object()
        .cloned();
    let reply = svc
        .request("deleteAttachments", params, Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(reply["result"]["deleted"], 1);
    vault.commit_now().unwrap();
    assert_eq!(restorable(&vault, &dir), ["kept.jpg"]);
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_attachment_deletion_keeps_the_vaults_copy() {
    require_node!();
    let dir = temp_dir("delete-refused");
    let (svc, vault) = service_with_old_attachments(&dir, r#"{"refuseDelete":true}"#).await;
    let params = serde_json::json!({ "ids": ["gone.jpg"] })
        .as_object()
        .cloned();
    let reply = svc
        .request("deleteAttachments", params, Duration::from_secs(10))
        .await
        .unwrap();
    assert!(reply.get("error").is_some());
    vault.commit_now().unwrap();
    assert_eq!(
        restorable(&vault, &dir),
        ["gone.jpg", "gone.jpg.preview", "kept.jpg"]
    );
    svc.shutdown().await;
}

/// One run of the app on the vault in `dir`, the same one each time, with a signal-cli that delivers `messages`.
async fn run_on(dir: &Path, messages: usize) -> (Arc<Service>, Arc<VaultBridge>, Arc<Recorder>) {
    use snowdrop_shell::aead::Key32;
    use snowdrop_shell::vault::{InstanceLock, VAULT_ID_LEN, Vault};
    let vault = Vault::open(
        &dir.join("vault"),
        Key32::from_slice(&[7; 32]).unwrap(),
        [1u8; VAULT_ID_LEN],
    )
    .unwrap();
    let parts = Mutex::new(Some((
        vault,
        dir.join("runtime"),
        InstanceLock::acquire(&dir.join("app-data")).unwrap(),
    )));
    let (vault, _rx) = VaultBridge::new(
        false,
        Box::new(|| true),
        Box::new(move || {
            parts
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| Error::new(ErrorKind::StorageLocked, "taken"))
        }),
    );
    let runtime = vault.spawn_config_dir(dir).unwrap();
    std::fs::write(
        runtime.join("fake.json"),
        format!(r#"{{"messages":{messages}}}"#),
    )
    .unwrap();
    let recorder = Arc::new(Recorder::default());
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.to_path_buf(),
            data_dir: dir.join("unused"),
            bundled: None,
        },
        recorder.clone(),
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        vault.clone(),
    );
    svc.connect(spawn_config()).await.unwrap();
    svc.subscribe(Some("+15550001".into()), "another-run:5".into())
        .await
        .unwrap();
    (svc, vault, recorder)
}

fn texts(recorder: &Recorder) -> Vec<String> {
    let events = recorder.events.lock().unwrap();
    events
        .iter()
        .filter(|e| e.kind == "receive")
        .map(|e| {
            e.data["envelope"]["dataMessage"]["message"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

/// signal-cli has told the server it has these messages, so nobody sends them again.
#[tokio::test(flavor = "multi_thread")]
async fn messages_the_ui_had_not_stored_come_back_after_the_app_is_killed() {
    const NAME: &str = "messages_the_ui_had_not_stored_come_back_after_the_app_is_killed";
    require_node!();
    if let Some(dir) = std::env::var_os("SNOWDROP_TEST_KILLED_APP") {
        // The app that gets killed: this same test, as a process of its own.
        let dir = PathBuf::from(dir);
        let (svc, _vault, recorder) = run_on(&dir, 3).await;
        eventually("the messages", || {
            recorder.events.lock().unwrap().len() == 3
        })
        .await;
        let first = recorder.events.lock().unwrap()[0].cursor.clone();
        svc.acknowledge(&first);
        std::fs::write(dir.join("ready"), "").unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
        return;
    }
    let dir = temp_dir("killed-unstored");
    let mut app = std::process::Command::new(std::env::current_exe().unwrap())
        .args([NAME, "--exact"])
        .env("SNOWDROP_TEST_KILLED_APP", &dir)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let ready = dir.join("ready");
    eventually("the app to have the messages", || ready.exists()).await;
    app.kill().unwrap(); // SIGKILL
    app.wait().unwrap();

    let (svc, _vault, recorder) = run_on(&dir, 0).await;
    assert_eq!(texts(&recorder), ["fake message 2", "fake message 3"]);
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_the_ui_had_not_stored_come_back_after_quitting() {
    require_node!();
    let dir = temp_dir("quit-unstored");
    let (svc, vault, recorder) = run_on(&dir, 3).await;
    eventually("the messages", || {
        recorder.events.lock().unwrap().len() == 3
    })
    .await;
    let first = recorder.events.lock().unwrap()[0].cursor.clone();
    svc.acknowledge(&first);
    svc.shutdown().await;
    assert!(
        !dir.join("runtime").exists(),
        "nothing readable is left behind"
    );
    drop((svc, vault));

    let (svc, _vault, recorder) = run_on(&dir, 0).await;
    assert_eq!(texts(&recorder), ["fake message 2", "fake message 3"]);
    svc.shutdown().await;
}

/// Regression test for a real deadlock between `Service::connect` and
/// `storage_erase_all`/`storage_sign_out`: `connect` holds `Service`'s
/// `active` lock while calling into the vault bridge, which locks
/// `storage::StorageService`'s own mutex to resolve the spawn dir; the erase
/// hook (stop signal-cli, discard the vault) used to run *under* that same
/// storage mutex and calls back into `Service::stop_backend`, which needs
/// `active` — two locks, opposite order, two threads. `storage.rs` now
/// splits erase/sign-out into `begin_*`/`finish_*` so the hooks run with no
/// lock held on storage (see `storage::StorageService::begin_erase`); this
/// wires up a real `Service` (fake signal-cli), `VaultBridge` and
/// `StorageService` the way `lib.rs` does in production, and proves a
/// concurrent `connect` and erase both finish rather than one hanging
/// forever on the other.
#[tokio::test(flavor = "multi_thread")]
async fn connect_and_erase_run_concurrently_without_deadlocking() {
    require_node!();
    let dir = temp_dir("connect-erase-deadlock");

    let storage_paths =
        snowdrop_shell::storage::StoragePaths::new(dir.join("app-data"), None, false);
    std::fs::create_dir_all(&storage_paths.app_data_dir).unwrap();
    let runtime_dir = dir.join("runtime");
    let resolver: snowdrop_shell::storage::RuntimeDirResolver = Box::new(move || {
        std::fs::create_dir_all(&runtime_dir)
            .map_err(|e| snowdrop_shell::error::Error::new(ErrorKind::Internal, e.to_string()))?;
        Ok(runtime_dir.clone())
    });
    let mut storage_service = snowdrop_shell::storage::StorageService::new(
        storage_paths,
        Arc::new(snowdrop_shell::secrets::FakeStore::new()),
        resolver,
    );
    storage_service.setup().unwrap();
    storage_service
        .setup_new(snowdrop_shell::storage::SetupMode::Keyring, None)
        .unwrap();
    let storage = Arc::new(Mutex::new(storage_service));

    let storage_for_unlock = storage.clone();
    let is_unlocked: snowdrop_shell::vault_bridge::IsUnlocked =
        Box::new(move || storage_for_unlock.lock().unwrap().webcache_key().is_some());
    let storage_for_parts = storage.clone();
    let take_session_parts: snowdrop_shell::vault_bridge::TakeSessionParts =
        Box::new(move || storage_for_parts.lock().unwrap().vault_session_parts());
    let (vault, vault_rx) = VaultBridge::new(false, is_unlocked, take_session_parts);
    tokio::spawn(snowdrop_shell::vault_bridge::run_sync_loop(
        vault.clone(),
        vault_rx,
    ));

    let recorder = Arc::new(Recorder::default());
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.clone(),
            data_dir: dir.join("plaintext-should-not-be-used"),
            bundled: None,
        },
        recorder,
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        vault.clone(),
    );

    // Mirrors `lib.rs`'s own erase hook: stop signal-cli, then discard the
    // vault without a final sync.
    storage.lock().unwrap().add_on_erase({
        let svc = svc.clone();
        let vault = vault.clone();
        move || {
            tokio::runtime::Handle::current().block_on(svc.stop_backend());
            vault.discard();
        }
    });

    let connect_svc = svc.clone();
    let connect = tokio::spawn(async move { connect_svc.connect(spawn_config()).await });

    let erase_storage = storage.clone();
    let erase = tokio::task::spawn_blocking(move || -> Result<(), snowdrop_shell::error::Error> {
        let prep = erase_storage.lock().unwrap().begin_erase("ERASE")?;
        for hook in &prep.hooks {
            hook();
        }
        erase_storage.lock().unwrap().finish_erase(prep)?;
        Ok(())
    });

    tokio::time::timeout(Duration::from_secs(10), async {
        let (connect_result, erase_result) = tokio::join!(connect, erase);
        // Either may lose the race on its own merits (e.g. `connect` racing
        // a vault that's about to be discarded), but neither must hang or
        // panic.
        connect_result.unwrap().ok();
        erase_result.unwrap().unwrap();
    })
    .await
    .expect("connect and erase must both finish without deadlocking");
}

// ── Pre-spawn: starting signal-cli ahead of the frontend's own connect ──

fn starts(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("fake.starts"))
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

fn pid(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("fake.pid")).unwrap()
}

fn record(linked: bool) -> LastConnect {
    LastConnect {
        binary_path: Some(fake().display().to_string()),
        linked,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spawn_connect_is_remembered_and_listing_an_account_marks_it_linked() {
    require_node!();
    let dir = temp_dir("prespawn-persist");
    let svc = service(&dir, Arc::new(Recorder::default()));
    let file = LastConnectFile::new(&dir);
    assert_eq!(file.load(), None);

    svc.connect(spawn_config()).await.unwrap();
    assert_eq!(
        file.load(),
        Some(record(false)),
        "connected, but nothing says an account is linked yet"
    );

    svc.request("listAccounts", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(file.load(), Some(record(true)));

    // Naming an account (a phone number) is never written down: the record goes instead.
    let named = ConnectConfig::Spawn {
        binary_path: Some(fake().display().to_string()),
        account: Some("+15550001".into()),
    };
    svc.connect(named).await.unwrap();
    assert_eq!(file.load(), None);
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_that_disappears_is_no_longer_linked() {
    require_node!();
    let dir = temp_dir("prespawn-unlinked");
    std::fs::write(dir.join("fake.json"), r#"{"accounts":[]}"#).unwrap();
    let svc = service(&dir, Arc::new(Recorder::default()));
    LastConnectFile::new(&dir).save(&record(true));
    svc.connect(spawn_config()).await.unwrap();
    svc.request("listAccounts", None, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(LastConnectFile::new(&dir).load(), Some(record(false)));
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_external_connect_clears_the_record() {
    require_node!();
    let dir = temp_dir("prespawn-external");
    LastConnectFile::new(&dir).save(&record(true));
    let (url, _seen) = http_daemon();
    let svc = service(&dir, Arc::new(Recorder::default()));
    svc.connect(ConnectConfig::External { url }).await.unwrap();
    assert_eq!(LastConnectFile::new(&dir).load(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn prespawn_only_runs_for_a_linked_account_with_storage_open() {
    require_node!();
    // No record at all (onboarding, or a first launch).
    let dir = temp_dir("prespawn-none");
    let svc = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(svc.prespawn().await, Prespawn::Skipped);
    assert_eq!(starts(&dir), 0);

    // Connected before, but no account was ever linked.
    LastConnectFile::new(&dir).save(&record(false));
    assert_eq!(svc.prespawn().await, Prespawn::Skipped);
    assert_eq!(starts(&dir), 0);

    // Linked, but storage is locked (or needs setup): never spawn.
    LastConnectFile::new(&dir).save(&record(true));
    let locked = Service::with_timeouts(
        Paths {
            app_data_dir: dir.clone(),
            data_dir: dir.clone(),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        VaultBridge::new(
            false,
            Box::new(|| false),
            Box::new(|| Err(Error::new(ErrorKind::StorageLocked, "locked"))),
        )
        .0,
    );
    assert_eq!(locked.prespawn().await, Prespawn::Skipped);
    assert_eq!(starts(&dir), 0);

    // Linked and open: starts. (Once the lock is a no-op, same as `service`.)
    assert_eq!(svc.prespawn().await, Prespawn::Started);
    assert_eq!(starts(&dir), 1);
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_prespawn_is_silent_and_the_real_connect_still_reports() {
    let dir = temp_dir("prespawn-fails");
    let missing = LastConnect {
        binary_path: Some(dir.join("no-such-signal-cli").display().to_string()),
        linked: true,
    };
    LastConnectFile::new(&dir).save(&missing);
    let svc = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(svc.prespawn().await, Prespawn::Failed);
    // Same error a connect without any pre-spawn gets.
    let error = svc
        .connect(missing.prespawn_config().unwrap())
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Config);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_reuses_the_prespawned_child() {
    require_node!();
    let dir = temp_dir("prespawn-reuse");
    LastConnectFile::new(&dir).save(&record(true));
    let svc = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(svc.prespawn().await, Prespawn::Started);
    let pre = pid(&dir);
    svc.connect(spawn_config()).await.unwrap();
    assert_eq!(pid(&dir), pre);
    assert_eq!(starts(&dir), 1);
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_different_config_replaces_the_prespawned_child() {
    require_node!();
    let dir = temp_dir("prespawn-replace");
    LastConnectFile::new(&dir).save(&record(true));
    let svc = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(svc.prespawn().await, Prespawn::Started);
    let pre = pid(&dir);
    let other = ConnectConfig::Spawn {
        binary_path: Some(fake().display().to_string()),
        account: Some("+15550001".into()),
    };
    svc.connect(other).await.unwrap();
    assert_ne!(pid(&dir), pre);
    assert_eq!(starts(&dir), 2);
    assert!(
        !PathBuf::from(format!("/proc/{}", pre.trim())).exists(),
        "the replaced child must have stopped"
    );
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connect_racing_a_prespawn_shares_one_child() {
    require_node!();
    for (round, connect_first) in [false, true].into_iter().enumerate() {
        let dir = temp_dir(&format!("prespawn-race-{round}"));
        LastConnectFile::new(&dir).save(&record(true));
        let svc = service(&dir, Arc::new(Recorder::default()));
        let (a, b) = (svc.clone(), svc.clone());
        let pre = tokio::spawn(async move { a.prespawn().await });
        if connect_first {
            // Let the connect take the lock first.
            let connect = tokio::spawn(async move { b.connect(spawn_config()).await });
            tokio::time::sleep(Duration::from_millis(1)).await;
            connect.await.unwrap().unwrap();
        } else {
            tokio::time::sleep(Duration::from_millis(1)).await;
            b.connect(spawn_config()).await.unwrap();
        }
        pre.await.unwrap();
        assert_eq!(
            starts(&dir),
            1,
            "one signal-cli, however the two interleaved"
        );
        let reply = svc
            .request("version", None, Duration::from_secs(5))
            .await
            .unwrap();
        assert!(reply["result"]["version"].is_string());
        svc.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn erase_and_sign_out_stop_a_prespawned_child_and_nothing_starts_after() {
    require_node!();
    let dir = temp_dir("prespawn-erase");
    LastConnectFile::new(&dir).save(&record(true));
    let svc = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(svc.prespawn().await, Prespawn::Started);
    let pre = pid(&dir);
    assert!(PathBuf::from(format!("/proc/{}", pre.trim())).exists());

    // The same two calls `lib.rs`'s erase hook (shared by sign-out) makes.
    svc.forget_last_connect();
    svc.stop_backend().await;
    assert!(
        !PathBuf::from(format!("/proc/{}", pre.trim())).exists(),
        "the pre-spawned child must have stopped"
    );
    assert_eq!(LastConnectFile::new(&dir).load(), None);

    // Even a record written again afterwards can't start one in this process.
    LastConnectFile::new(&dir).save(&record(true));
    assert_eq!(svc.prespawn().await, Prespawn::Skipped);
    assert_eq!(starts(&dir), 1);
}

// ─── Native build with the Java build as its fallback ───────────────────

/// Installs fake builds the way `scripts/build-signal-cli.sh --install` lays them out under `app`:
/// the Java build (a wrapper around the node fake) and a native one running `native_script`, which
/// appends a line to `starts` every time it starts. Returns the file counting native starts.
/// The native build is opt-in (`SNOWDROP_SIGNAL_CLI_NATIVE`). Set once for the whole test
/// process and never cleared, so tests running in parallel never see it flip; tests that install
/// no native build are unaffected by it.
#[cfg(unix)]
fn opt_in_native() {
    // SAFETY: every test reads and writes the environment through std, which
    // locks it; the value only ever changes from unset to "1".
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var(snowdrop_shell::native_build::NATIVE_ENV, "1");
    }
}

#[cfg(unix)]
fn install_fake_builds(app: &Path, native_script: &str, provenance: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let write_exec = |path: &Path, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        wait_until_executable(path);
    };
    let probe = "[ -n \"$STAND_IN_PROBE\" ] && exit 0";
    write_exec(
        &app.join("bin/signal-cli-history/bin/signal-cli"),
        &format!("#!/bin/sh\n{probe}\nexec '{}' \"$@\"\n", fake().display()),
    );
    let starts = app.join("native.starts");
    write_exec(
        &app.join("bin/signal-cli-history-native/signal-cli"),
        &format!(
            "#!/bin/sh\n{probe}\necho started >> '{}'\n{native_script}\n",
            starts.display()
        ),
    );
    std::fs::write(
        app.join("bin/signal-cli-history-native/PROVENANCE.txt"),
        provenance,
    )
    .unwrap();
    starts
}

#[cfg(unix)]
fn native_starts(starts: &Path) -> usize {
    std::fs::read_to_string(starts).map_or(0, |text| text.lines().count())
}

#[cfg(unix)]
const AUTO: ConnectConfig = ConnectConfig::Spawn {
    binary_path: None,
    account: None,
};

/// What a native build that can't run here (a missing libsignal_jni.so, an older glibc) does: it
/// prints why and exits before answering anything.
#[cfg(unix)]
const NATIVE_EXITS_EARLY: &str = "echo \"Can't load library: signal_jni\" >&2\nexit 1";

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_native_build_that_exits_before_answering_falls_back_to_java_and_is_remembered() {
    opt_in_native();
    require_node!();
    let dir = temp_dir("native-exits");
    let starts = install_fake_builds(&dir, NATIVE_EXITS_EARLY, "Built: 1\n");
    let logger = capturing_logger();

    let svc = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(
        svc.locate(None).unwrap().source,
        snowdrop_shell::config::BinarySource::PatchedNative
    );
    let info = svc.connect(AUTO).await.unwrap();

    // The Java build answered (the node fake's version line), and the app says so.
    assert_eq!(info.version.as_deref(), Some("0.0.0-fake"));
    let running = info.binary.unwrap();
    assert_eq!(
        running.source,
        snowdrop_shell::config::BinarySource::Patched
    );
    assert!(running.path.ends_with("signal-cli-history/bin/signal-cli"));
    assert_eq!(native_starts(&starts), 1);
    // Logged by category only; nothing the process printed.
    let lines = logger.0.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .any(|l| l
                .contains("|WARN|signal-cli native build failed (exited before its first reply)")),
        "{lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("signal_jni") && l.contains("WARN|signal-cli native build failed"))
    );

    // Remembered for this exact build: the next launch never starts it, and Settings shows the Java build.
    svc.shutdown().await;
    let next = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(
        next.locate(None).unwrap().source,
        snowdrop_shell::config::BinarySource::Patched
    );
    next.connect(AUTO).await.unwrap();
    assert_eq!(
        native_starts(&starts),
        1,
        "the failed native build isn't retried"
    );
    next.shutdown().await;

    // A newly installed native build is tried again.
    install_fake_builds(&dir, NATIVE_EXITS_EARLY, "Built: 2\n");
    let fresh = service(&dir, Arc::new(Recorder::default()));
    assert_eq!(
        fresh.locate(None).unwrap().source,
        snowdrop_shell::config::BinarySource::PatchedNative
    );
    fresh.connect(AUTO).await.unwrap();
    assert_eq!(native_starts(&starts), 2);
    fresh.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_native_build_that_never_answers_falls_back_to_java() {
    opt_in_native();
    require_node!();
    let dir = temp_dir("native-hangs");
    let logger = capturing_logger();
    let starts = install_fake_builds(&dir, "exec sleep 30", "Built: 1\n");
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.clone(),
            data_dir: dir.clone(),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        Timeouts {
            first_answer: Duration::from_millis(700),
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        VaultBridge::disabled(),
    );
    let info = svc.connect(AUTO).await.unwrap();
    assert_eq!(info.version.as_deref(), Some("0.0.0-fake"));
    assert_eq!(
        info.binary.unwrap().source,
        snowdrop_shell::config::BinarySource::Patched
    );
    let lines = logger.0.lock().unwrap().clone();
    let why: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("native build"))
        .collect();
    assert_eq!(native_starts(&starts), 1, "{why:?}");
    svc.shutdown().await;
    assert_eq!(
        svc.locate(None).unwrap().source,
        snowdrop_shell::config::BinarySource::Patched,
        "remembered"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_native_build_that_dies_with_a_native_image_error_falls_back_to_java() {
    opt_in_native();
    require_node!();
    let dir = temp_dir("native-fault");
    // Answers the first request, then hits an unregistered reflection access on the second and dies.
    let script = r#"read first
echo '{"jsonrpc":"2.0","result":{"version":"0.14.8-snowdrop-history.23"},"id":1}'
read second
echo "org.graalvm.nativeimage.MissingReflectionRegistrationError: The program tried to reflectively access x" >&2
exit 1"#;
    install_fake_builds(&dir, script, "Built: 1\n");
    let svc = service(&dir, Arc::new(Recorder::default()));
    let info = svc.connect(AUTO).await.unwrap();
    assert_eq!(info.version.as_deref(), Some("0.14.8-snowdrop-history.23"));
    assert_eq!(
        info.binary.unwrap().source,
        snowdrop_shell::config::BinarySource::PatchedNative
    );

    // The second request is the one that kills it; the app moves on to the Java build.
    let first = svc.request("version", None, Duration::from_secs(10)).await;
    assert!(first.is_err(), "the dying process can't answer");
    // Requests in the gap before the Java build is up fail like in any restart; the next one works.
    let mut reply = None;
    for _ in 0..200 {
        match svc.request("version", None, Duration::from_secs(10)).await {
            Ok(r) => {
                reply = Some(r);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    let reply = reply.expect("the Java build never answered");
    assert_eq!(
        reply.pointer("/result/version").and_then(Value::as_str),
        Some("0.0.0-fake")
    );
    // Once the Java build has answered, the failure is remembered.
    eventually("the failure to be remembered", || {
        svc.locate(None)
            .is_ok_and(|b| b.source == snowdrop_shell::config::BinarySource::Patched)
    })
    .await;
    svc.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_ordinary_restart_of_a_working_native_build_is_not_a_failure() {
    opt_in_native();
    require_node!();
    let dir = temp_dir("native-restart");
    // Answers, then exits cleanly on the next request (a restart after wake, say): no error output.
    let script = r#"read first
echo '{"jsonrpc":"2.0","result":{"version":"0.14.8-snowdrop-history.23"},"id":1}'
read second
exit 0"#;
    let starts = install_fake_builds(&dir, script, "Built: 1\n");
    let svc = service(&dir, Arc::new(Recorder::default()));
    svc.connect(AUTO).await.unwrap();
    let _ = svc.request("version", None, Duration::from_secs(10)).await;
    eventually("the native build to be started again", || {
        native_starts(&starts) >= 2
    })
    .await;
    assert_eq!(
        svc.locate(None).unwrap().source,
        snowdrop_shell::config::BinarySource::PatchedNative,
        "not remembered as failed"
    );
    svc.shutdown().await;
    assert_eq!(
        service(&dir, Arc::new(Recorder::default()))
            .locate(None)
            .unwrap()
            .source,
        snowdrop_shell::config::BinarySource::PatchedNative
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_user_supplied_binary_wins_over_both_patched_builds() {
    require_node!();
    let dir = temp_dir("native-configured");
    let starts = install_fake_builds(&dir, NATIVE_EXITS_EARLY, "Built: 1\n");
    let svc = service(&dir, Arc::new(Recorder::default()));
    let info = svc.connect(spawn_config()).await.unwrap();
    assert_eq!(
        info.binary.unwrap().source,
        snowdrop_shell::config::BinarySource::Configured
    );
    assert_eq!(native_starts(&starts), 0);
    svc.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn probing_a_native_build_that_cannot_run_checks_the_java_build_instead() {
    opt_in_native();
    require_node!();
    let dir = temp_dir("native-probe");
    install_fake_builds(&dir, NATIVE_EXITS_EARLY, "Built: 1\n");
    let svc = service(&dir, Arc::new(Recorder::default()));
    let probe = svc.probe(AUTO).await.unwrap();
    assert_eq!(probe.version.as_deref(), Some("0.0.0-fake"));
    assert_eq!(
        probe.binary.unwrap().source,
        snowdrop_shell::config::BinarySource::Patched
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_native_program_falls_back_at_the_process_level() {
    opt_in_native();
    require_node!();
    let dir = temp_dir("native-missing");
    let confirmed = Arc::new(Mutex::new(Vec::new()));
    let sink = confirmed.clone();
    let process = RpcProcess::start(
        ProcessOptions {
            program: PathBuf::from("/nonexistent/native/signal-cli"),
            fallback: Some(snowdrop_shell::process::Fallback {
                program: fake(),
                on_confirmed: Arc::new(move |reason| sink.lock().unwrap().push(reason)),
            }),
            args: snowdrop_shell::config::spawn_args(&dir, None),
            envs: Vec::new(),
            current_dir: None,
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
        },
        Arc::new(|_, _| {}),
        Arc::new(|_| {}),
    );
    let reply = process
        .request_first("version", None, Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(
        reply.pointer("/result/version").and_then(Value::as_str),
        Some("0.0.0-fake")
    );
    assert_eq!(process.running_program(), fake());
    assert_eq!(
        *confirmed.lock().unwrap(),
        vec![snowdrop_shell::native_build::FailureReason::SpawnFailed]
    );
    process.shutdown().await;
}

/// The real thing, when `scripts/build-signal-cli.sh --native` has produced both builds: laid out
/// the way `--install` does (the Java build linked in, the native build copied so one file can be
/// removed from it), the native build runs and answers; with its `libsignal_jni.so` gone it can't,
/// and Snowdrop ends up on the Java build without anything being asked of the user.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn real_native_build_falls_back_to_the_real_java_build_when_it_cannot_load_its_library() {
    opt_in_native();
    use snowdrop_shell::config::BinarySource;
    let patches = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../patches/signal-cli");
    let (native, java) = (
        patches.join("dist-native/signal-cli"),
        patches.join("dist/signal-cli"),
    );
    if !native.join("signal-cli").is_file() || !java.join("bin/signal-cli").is_file() {
        eprintln!(
            "skipped: no built native and Java signal-cli (run scripts/build-signal-cli.sh --native)"
        );
        return;
    }
    let java = java.canonicalize().unwrap();
    let app = temp_dir("real-native");
    let bin = app.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(&java, bin.join("signal-cli-history")).unwrap();
    let installed_native = bin.join("signal-cli-history-native");
    assert!(
        std::process::Command::new("cp")
            .arg("-a")
            .arg(&native)
            .arg(&installed_native)
            .status()
            .unwrap()
            .success()
    );

    let svc = || {
        Service::with_timeouts(
            Paths {
                app_data_dir: app.clone(),
                data_dir: app.join("data"),
                bundled: None,
            },
            Arc::new(Recorder::default()),
            Timeouts {
                backoff: fast_backoff(),
                grace: Duration::from_secs(10),
                ..Timeouts::default()
            },
            VaultBridge::disabled(),
        )
    };
    let auto = ConnectConfig::Spawn {
        binary_path: None,
        account: None,
    };

    // Installed layout, intact: the native build.
    let first = svc();
    assert_eq!(
        first.locate(None).unwrap().source,
        BinarySource::PatchedNative
    );
    let native_info = first.connect(auto.clone()).await.unwrap();
    assert_eq!(
        native_info.binary.as_ref().unwrap().source,
        BinarySource::PatchedNative
    );
    let native_version = native_info.version.clone().unwrap();
    assert!(
        native_version.contains("snowdrop-history"),
        "{native_version}"
    );
    let accounts = first
        .request("listAccounts", None, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(accounts["result"], json!([]));
    let started = Instant::now();
    first.shutdown().await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stdin EOF stops the native build promptly"
    );

    // Without its JNI library the native build can't answer.
    std::fs::remove_file(installed_native.join("libsignal_jni.so")).unwrap();
    let second = svc();
    assert_eq!(
        second.locate(None).unwrap().source,
        BinarySource::PatchedNative,
        "nothing is remembered yet"
    );
    let java_info = second.connect(auto.clone()).await.unwrap();
    let running = java_info.binary.unwrap();
    assert_eq!(running.source, BinarySource::Patched);
    assert!(running.path.ends_with("signal-cli-history/bin/signal-cli"));
    // Capabilities read the same from both builds.
    assert_eq!(java_info.version.unwrap(), native_version);
    let accounts = second
        .request("listAccounts", None, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(accounts["result"], json!([]));
    second.shutdown().await;

    // Remembered for that build; the next launch goes straight to Java.
    let third = svc();
    assert_eq!(third.locate(None).unwrap().source, BinarySource::Patched);
    let _ = std::fs::remove_dir_all(&app);
}

// ── Blocking storage work stays off the async workers ──

/// Longest silence a runtime's heartbeat task shows while `work` runs on it:
/// a gap near the length of a blocking call means that call ran on the
/// runtime's own thread instead of a blocking-pool thread.
async fn longest_stall<F: std::future::Future>(work: F) -> (F::Output, Duration) {
    let worst = Arc::new(Mutex::new(Duration::ZERO));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let beat = {
        let (worst, stop) = (worst.clone(), stop.clone());
        tokio::spawn(async move {
            let mut last = Instant::now();
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
                let gap = last.elapsed();
                let mut w = worst.lock().unwrap();
                *w = (*w).max(gap);
                last = Instant::now();
            }
        })
    };
    // Let the heartbeat get going before the work can block anything.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let out = work.await;
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = beat.await;
    let gap = *worst.lock().unwrap();
    (out, gap)
}

/// The vault bridge's closures reach storage (and, behind it, the keyring),
/// so a connect and a pre-spawn must run them on the blocking pool: here a
/// single-threaded runtime, where any blocking call on it freezes the
/// heartbeat for as long as the call takes.
#[tokio::test(flavor = "current_thread")]
async fn connect_and_prespawn_reach_storage_off_the_async_worker() {
    require_node!();
    let dir = temp_dir("blocking-off-worker");
    let parts = Mutex::new(Some(vault_fixture(&dir)));
    let (vault, _rx) = VaultBridge::new(
        false,
        Box::new(|| {
            std::thread::sleep(Duration::from_millis(400));
            true
        }),
        Box::new(move || {
            parts
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| Error::new(ErrorKind::StorageLocked, "taken"))
        }),
    );
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.clone(),
            data_dir: dir.join("plaintext-unused"),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        Timeouts {
            backoff: fast_backoff(),
            grace: Duration::from_secs(2),
            ..Timeouts::default()
        },
        vault,
    );
    LastConnectFile::new(&dir).save(&record(true));

    // `prespawn` asks `ready_to_spawn` (one slow `is_unlocked`), then the start asks again.
    let (outcome, stall) = longest_stall(svc.prespawn()).await;
    assert_eq!(outcome, Prespawn::Started);
    assert!(
        stall < Duration::from_millis(250),
        "storage was reached on the async worker (stalled {stall:?})"
    );
    svc.shutdown().await;
}

/// A stopped subscription ends in signal-cli too (so nothing more is received
/// for nobody), and a later subscribe for the account starts a fresh one.
#[tokio::test(flavor = "multi_thread")]
async fn unsubscribing_ends_the_subscription_and_a_later_subscribe_starts_a_new_one() {
    require_node!();
    let dir = temp_dir("unsubscribe");
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder.clone());
    svc.connect(spawn_config()).await.unwrap();
    let first = svc
        .subscribe_with_token(Some("+15550001".into()), String::new())
        .await
        .unwrap();
    eventually("two events", || recorder.events.lock().unwrap().len() == 2).await;
    let last = recorder.events.lock().unwrap()[1].cursor.clone();

    svc.unsubscribe(Some("+15550001".into()), first.token).await;
    let ended = std::fs::read_to_string(dir.join("fake.unsubscribed"))
        .expect("signal-cli was told to unsubscribe");
    assert_eq!(ended.lines().collect::<Vec<_>>(), ["0"]);

    // Subscribing again is a real new subscription (the old one is gone), so
    // the fake delivers its two messages again.
    recorder.events.lock().unwrap().clear();
    let second = svc
        .subscribe_with_token(Some("+15550001".into()), last)
        .await
        .unwrap();
    eventually("two more events", || {
        recorder.events.lock().unwrap().len() == 2
    })
    .await;
    svc.unsubscribe(Some("+15550001".into()), second.token)
        .await;
    let ended = std::fs::read_to_string(dir.join("fake.unsubscribed")).unwrap();
    assert_eq!(ended.lines().collect::<Vec<_>>(), ["0", "1"]);
    svc.shutdown().await;
}

/// Subscribe (A), subscribe again (B, which reuses the live subscription),
/// then A's stop arrives late: B stays subscribed, signal-cli is never told to
/// unsubscribe, and only B's own stop ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_stop_of_an_older_subscription_does_not_end_the_newer_one() {
    require_node!();
    let dir = temp_dir("unsubscribe-stale");
    let recorder = Arc::new(Recorder::default());
    let svc = service(&dir, recorder.clone());
    svc.connect(spawn_config()).await.unwrap();
    let a = svc
        .subscribe_with_token(Some("+15550001".into()), String::new())
        .await
        .unwrap();
    eventually("two events", || recorder.events.lock().unwrap().len() == 2).await;
    let last = recorder.events.lock().unwrap()[1].cursor.clone();
    let b = svc
        .subscribe_with_token(Some("+15550001".into()), last)
        .await
        .unwrap();
    assert_ne!(a.token, b.token);

    svc.unsubscribe(Some("+15550001".into()), a.token).await;
    assert!(
        !dir.join("fake.unsubscribed").exists(),
        "the stale stop reached signal-cli"
    );

    // B's subscription is still the live one, so its own stop ends exactly it.
    svc.unsubscribe(Some("+15550001".into()), b.token).await;
    let ended = std::fs::read_to_string(dir.join("fake.unsubscribed")).unwrap();
    assert_eq!(ended.lines().collect::<Vec<_>>(), ["0"]);
    svc.shutdown().await;
}

/// A bash stand-in for signal-cli, written into `dir`: runs `before_loop`
/// first, then answers `version` and `listAccounts` until stdin closes. Each
/// start appends a line to `<dir>/spawns`.
fn bash_signal_cli(dir: &Path, before_loop: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    // The configured path has to be named like signal-cli.
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    let path = dir.join("bin").join("signal-cli");
    let script = format!(
        r#"#!/bin/bash
[ -n "$STAND_IN_PROBE" ] && exit 0
echo started >> "{dir}/spawns"
{before_loop}
while IFS= read -r line; do
  id=$(sed -n 's/.*"id":\([0-9]*\).*/\1/p' <<<"$line")
  method=$(sed -n 's/.*"method":"\([^"]*\)".*/\1/p' <<<"$line")
  case "$method" in
    version) echo '{{"jsonrpc":"2.0","result":{{"version":"0.0.0-test"}},"id":'"$id"'}}';;
    listAccounts) echo '{{"jsonrpc":"2.0","result":[],"id":'"$id"'}}';;
    send) ;;
    *) echo '{{"jsonrpc":"2.0","result":null,"id":'"$id"'}}';;
  esac
done
"#,
        dir = dir.display()
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    wait_until_executable(&path);
    path
}

/// Another test's `fork` can briefly hold a copy of the descriptor this file
/// was written through, and executing it then fails with "Text file busy"
/// (ETXTBSY) until that child has exec'd. Runs the script once in a mode where
/// it exits at once, retrying while that is the error, so the service's own
/// spawn never meets it.
fn wait_until_executable(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match std::process::Command::new(path)
            .env("STAND_IN_PROBE", "1")
            .output()
        {
            Err(e) if e.raw_os_error() == Some(26) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(e) => panic!("the signal-cli stand-in can't be run: {e}"),
            Ok(_) => return,
        }
    }
}

/// Startup limits with plenty of slack, for tests that spawn a bash stand-in
/// while the rest of the suite is loading the machine.
fn slack_timeouts() -> Timeouts {
    Timeouts {
        start: Duration::from_secs(60),
        first_answer: Duration::from_secs(120),
        backoff: fast_backoff(),
        grace: Duration::from_secs(5),
    }
}

fn service_with(dir: &Path, timeouts: Timeouts) -> Arc<Service> {
    Service::with_timeouts(
        Paths {
            app_data_dir: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        timeouts,
        VaultBridge::disabled(),
    )
}

fn config_for(program: &Path) -> ConnectConfig {
    ConnectConfig::Spawn {
        binary_path: Some(program.display().to_string()),
        account: None,
    }
}

fn spawn_count(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("spawns"))
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_cli_that_exits_while_starting_says_so_with_its_last_stderr_line_redacted() {
    let dir = temp_dir("exit-at-start");
    let program = bash_signal_cli(
        &dir,
        r#"echo "INFO starting up" >&2
echo "ERROR Config file is in use by another instance +15551230000" >&2
exit 1"#,
    );
    let svc = service_with(&dir, slack_timeouts());
    let error = svc.connect(config_for(&program)).await.unwrap_err();
    // A local child that exited is not a network problem: `internal` is the
    // kind whose copy is "signal-cli ran into an internal problem" and whose
    // own message the UI shows inline.
    assert_eq!(error.kind, ErrorKind::Internal);
    assert!(
        error.message.contains("signal-cli stopped while starting"),
        "{}",
        error.message
    );
    assert!(
        error
            .message
            .contains("Config file is in use by another instance"),
        "{}",
        error.message
    );
    assert!(
        !error.message.contains("15551230000"),
        "the phone number must be redacted: {}",
        error.message
    );
    assert!(
        !error.message.contains("INFO starting up"),
        "only the last line is used: {}",
        error.message
    );
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_stderr_line_in_a_startup_error_is_capped() {
    let dir = temp_dir("exit-at-start-long");
    let program = bash_signal_cli(
        &dir,
        r#"printf 'ERROR %s\n' "$(head -c 5000 /dev/zero | tr '\0' 'x')" >&2
exit 1"#,
    );
    let svc = service(&dir, Arc::new(Recorder::default()));
    let error = svc.connect(config_for(&program)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Internal);
    assert!(
        error.message.contains("signal-cli stopped while starting"),
        "{}",
        error.message
    );
    assert!(
        error.message.chars().count() < 400,
        "{} chars",
        error.message.chars().count()
    );
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_cli_that_exits_without_saying_anything_still_reports_the_start() {
    let dir = temp_dir("exit-at-start-silent");
    let program = bash_signal_cli(&dir, "exit 1");
    let svc = service(&dir, Arc::new(Recorder::default()));
    let error = svc.connect(config_for(&program)).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Internal);
    assert!(
        error.message.contains("signal-cli stopped while starting"),
        "{}",
        error.message
    );
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_and_restart_refuse_once_the_backend_has_been_stopped() {
    let dir = temp_dir("retired");
    let program = bash_signal_cli(&dir, "");
    let svc = service(&dir, Arc::new(Recorder::default()));
    svc.connect(config_for(&program)).await.unwrap();
    assert_eq!(spawn_count(&dir), 1);
    svc.stop_backend().await;

    let connect = svc.connect(config_for(&program)).await.unwrap_err();
    assert_eq!(connect.kind, ErrorKind::Aborted, "{}", connect.message);
    let restart = svc.restart(config_for(&program)).await.unwrap_err();
    assert_eq!(restart.kind, ErrorKind::Aborted, "{}", restart.message);
    assert_eq!(
        spawn_count(&dir),
        1,
        "signal-cli was started again after the backend was stopped"
    );
}

/// A service whose vault bridge is switched off but whose dirty marks can be
/// read from the returned receiver.
fn service_with_dirty_marks(
    dir: &Path,
) -> (Arc<Service>, tokio::sync::mpsc::UnboundedReceiver<()>) {
    let (vault, rx) = VaultBridge::new(
        true,
        Box::new(|| false),
        Box::new(|| Err(Error::new(ErrorKind::StorageLocked, "unused"))),
    );
    let svc = Service::with_timeouts(
        Paths {
            app_data_dir: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            bundled: None,
        },
        Arc::new(Recorder::default()),
        slack_timeouts(),
        vault,
    );
    (svc, rx)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mutating_request_that_timed_out_after_it_was_written_marks_the_vault_dirty() {
    let dir = temp_dir("timeout-marks-dirty");
    let program = bash_signal_cli(&dir, "");
    let (svc, mut dirty) = service_with_dirty_marks(&dir);
    svc.connect(config_for(&program)).await.unwrap();
    assert!(dirty.try_recv().is_err());

    // The stand-in never answers `send`, as a signal-cli that is still busy sending.
    let error = svc
        .request("send", None, Duration::from_millis(300))
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Timeout);
    assert!(
        dirty.try_recv().is_ok(),
        "the send may have been carried out, so the vault has to be synced"
    );
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mutating_request_aborted_after_it_was_written_marks_the_vault_dirty() {
    let dir = temp_dir("abort-marks-dirty");
    let program = bash_signal_cli(&dir, "");
    let (svc, mut dirty) = service_with_dirty_marks(&dir);
    svc.connect(config_for(&program)).await.unwrap();
    assert!(dirty.try_recv().is_err());

    let pending = {
        let svc = svc.clone();
        tokio::spawn(async move {
            svc.request_cancellable(Some("r1-abort"), "send", None, Duration::from_secs(30))
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    svc.cancel_request("r1-abort");
    let error = pending.await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::Aborted);
    assert!(
        dirty.try_recv().is_ok(),
        "the send may have been carried out, so the vault has to be synced"
    );
    svc.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_signal_cli_said_last_is_waited_for_and_outlives_a_restart() {
    let dir = temp_dir("last-words");
    // The first one is gone at once, while its reason is still on its way.
    let program = bash_signal_cli(
        &dir,
        &format!(
            r#"if [ "$(wc -l < "{}/spawns")" = 1 ]; then
  (sleep 0.3; echo "ERROR the reason" >&2) &
  exit 1
fi"#,
            dir.display()
        ),
    );
    let process = RpcProcess::start(
        ProcessOptions {
            program,
            fallback: None,
            args: Vec::new(),
            envs: Vec::new(),
            current_dir: None,
            backoff: fast_backoff(),
            grace: Duration::from_secs(5),
        },
        Arc::new(|_, _| {}),
        Arc::new(|_| {}),
    );
    process.wait_running(Duration::from_secs(60)).await.unwrap();
    assert_eq!(
        process.last_words().await.as_deref(),
        Some("ERROR the reason")
    );
    eventually("another one", || spawn_count(&dir) > 1).await;
    assert_eq!(
        process.last_words().await.as_deref(),
        Some("ERROR the reason")
    );
    process.shutdown().await;
}
