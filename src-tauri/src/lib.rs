//! Snowdrop's desktop shell (Tauri v2): one window running the web UI, and
//! the signal-cli connection the UI drives through a handful of commands.
//! See docs/agents/DESKTOP.md.

pub mod aead;
#[cfg(target_os = "linux")]
mod appimage;
pub mod applog;
pub mod attachment_scratch;
pub mod cancel;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod configdir;
pub mod core_dumps;
pub mod daemon_switch;
pub mod error;
pub mod export_crypto;
pub mod event_journal;
pub mod events;
pub mod external;
#[cfg(target_os = "linux")]
pub mod gtk_clipboard_guard;
pub mod jsonrpc;
pub mod keyslots;
pub mod link_preview;
pub mod logfile;
pub mod mic_gate;
pub mod native_build;
pub mod navigation;
pub mod notifications;
pub mod paste_gate;
pub mod perf;
pub mod process;
pub mod redact;
pub mod rpc_guard;
pub mod secrets;
pub mod service;
pub mod signal_cli_install;
pub mod startup;
pub mod storage;
#[cfg(all(test, target_os = "linux"))]
mod test_bus;
pub mod tray;
pub mod vault;
pub mod vault_bridge;
pub mod webview_privacy;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

use crate::events::HeldEvent;
use crate::service::{EventSink, Paths, Service, StreamState};
use crate::signal_cli_install::InstallState;

/// Event names the UI listens to (src/platform/tauri/TauriTransport.ts).
pub const EVENT_RECEIVE: &str = "signal-cli://event";
pub const EVENT_STATE: &str = "signal-cli://state";
/// Download progress for the first-run signal-cli install (`signal_cli_install.rs`).
pub const EVENT_INSTALL_PROGRESS: &str = "signal-cli-install-progress";
/// The close handshake (docs/agents/ENCRYPTION.md, "signal-cli vault"): emitted at
/// the main window's `CloseRequested`, which this module intercepts and
/// prevents so the frontend gets a chance to flush its own last write first.
/// Answered by the `app_close_ready` command.
pub const EVENT_FLUSH_BEFORE_CLOSE: &str = "snowdrop://flush-before-close";
/// How long the close handshake waits for `app_close_ready` before exiting
/// anyway — a frontend that never answers (crashed, stuck, or simply absent
/// in a test harness) must never make the app unclosable.
const CLOSE_FALLBACK: Duration = Duration::from_secs(3);

/// Where signal-cli's data and log live (shown on the About page).
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub log_file: Option<PathBuf>,
}

/// Deduplicates the close handshake's two possible triggers — the frontend
/// answering `app_close_ready`, or [`CLOSE_FALLBACK`] firing first — so only
/// the first one actually exits the app.
pub struct CloseGate(AtomicBool);

impl CloseGate {
    fn new() -> Self {
        Self(AtomicBool::new(false))
    }

    /// `true` only the first time this is called.
    pub fn fire(&self) -> bool {
        self.0.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

struct WebviewSink(AppHandle);

impl EventSink for WebviewSink {
    fn event(&self, event: &HeldEvent) {
        if let Err(error) = self.0.emit_to("main", EVENT_RECEIVE, event) {
            log::warn!("couldn't forward a signal-cli event: {error}");
        }
    }

    fn state(&self, state: &StreamState) {
        let _ = self.0.emit_to("main", EVENT_STATE, state);
    }

    fn notice(&self, title: &str, body: &str) {
        show_notice(&self.0, title, body);
    }
}

/// A desktop notification from the shell itself, for what was asked for on the command line; also logged.
fn show_notice(app: &AppHandle, title: &str, body: &str) {
    log::info!("{title}: {body}");
    #[cfg(target_os = "linux")]
    {
        let notifications = app.state::<Arc<notifications::Notifications>>().inner().clone();
        let (title, body) = (title.to_owned(), body.to_owned());
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(error) = notifications.show("snowdrop-switch".into(), title, body) {
                log::warn!("couldn't show a notification: {error}");
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

/// Shows, un-minimizes and focuses the main window — single-instance
/// relaunch (below) and the tray's "Show Snowdrop"/left-click (`tray.rs`)
/// all land here. Always shows; never hides (see `tray.rs`'s
/// `toggle_or_focus` for the hide-aware variant tray left-click uses).
pub(crate) fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// `snowdrop --safe`: start without imported themes, Custom CSS and plugins, so a
/// broken one can always be removed or turned off. The page reads it as `?safe=1`, the
/// same switch the browser build uses.
pub const SAFE_MODE_FLAG: &str = "--safe";

/// Whether `args` (the process arguments) ask for safe mode.
pub fn wants_safe_mode<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter().any(|a| a.as_ref() == SAFE_MODE_FLAG)
}

/// `url` with its query replaced by `safe=1`.
fn safe_mode_url(mut url: url::Url) -> url::Url {
    url.set_query(Some("safe=1"));
    url
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
    }
}

/// Loads the main window's page again in safe mode (unsaved state is
/// flushed on `pagehide`, as on any reload).
fn open_in_safe_mode(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    match window.url() {
        Ok(url) => {
            if let Err(e) = window.navigate(safe_mode_url(url)) {
                log::warn!("couldn't open safe mode: {e}");
            }
        }
        Err(e) => log::warn!("couldn't open safe mode: {e}"),
    }
}

/// Starts the close handshake (docs/agents/ENCRYPTION.md, "signal-cli vault"):
/// emits [`EVENT_FLUSH_BEFORE_CLOSE`] and arms [`CLOSE_FALLBACK`], same as a
/// normal window close. Also used by the tray menu's "Quit Snowdrop"
/// (`tray.rs`), which must always actually quit regardless of the
/// close-to-tray setting — unlike the window's own close button, which may
/// just hide it instead (see the `CloseRequested` handler below).
pub(crate) fn begin_quit(window: &tauri::WebviewWindow, gate: Arc<CloseGate>) {
    if let Err(e) = window.emit(EVENT_FLUSH_BEFORE_CLOSE, ()) {
        log::warn!("couldn't notify the frontend before closing: {e}");
    }
    let handle = window.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(CLOSE_FALLBACK).await;
        if gate.fire() {
            log::warn!("snowdrop: the frontend never answered the close handshake; exiting anyway.");
            handle.exit(0);
        }
    });
}

/// See `appimage::run_as_warmup_child_if_requested`: must be called at the
/// very top of `main()`, before Tauri or anything else starts. A no-op on
/// platforms without the `appimage` module (only built for Linux).
pub fn maybe_run_as_gstreamer_warmup_child() {
    #[cfg(target_os = "linux")]
    appimage::run_as_warmup_child_if_requested();
}

pub fn run() {
    startup::begin();
    #[cfg(target_os = "linux")]
    {
        appimage::fix_gstreamer_scanner();
        appimage::fix_gstreamer_registry();
        // Referenced so the linker keeps it; build.rs exports it from the binary.
        std::hint::black_box(gtk_clipboard_guard::gtk_clipboard_request_targets as *const ());
    }
    let app = tauri::Builder::default()
        // First, so a second launch hands over before anything else starts.
        // A relaunch shows the window, unless it too asked to start in the
        // tray (e.g. an autostart entry firing while Snowdrop already runs).
        // A relaunch with `--safe` reloads the running window in safe mode.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if wants_safe_mode(&argv) {
                open_in_safe_mode(app);
            }
            // Only a fresh start switches: nothing may be running on the account while it changes hands.
            if daemon_switch::Switch::from_args(&argv).is_some() {
                show_notice(app, "Snowdrop did not switch", "Quit Snowdrop first (tray icon, Quit), then start it again with that option.");
            }
            if !tray::wants_start_in_tray(&argv) {
                focus_main(app);
            }
        }))
        .plugin(tauri_plugin_notification::init())
        .manage(Arc::new(notifications::Notifications::default()))
        .plugin(tauri_plugin_opener::init())
        // The main webview never leaves the app (`navigation.rs`).
        .plugin(navigation::plugin())
        // Voice notes: the microphone, once, right after a real click or key
        // press; nothing else is ever granted (`mic_gate.rs`).
        .on_permission_request(|webview, kind| {
            #[cfg(target_os = "linux")]
            {
                use tauri::Manager;
                match webview.try_state::<Arc<mic_gate::MicGate>>() {
                    Some(gate) => mic_gate::decide(kind, &gate, std::time::Instant::now()),
                    None => tauri::webview::PermissionResponse::Deny,
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (webview, kind);
                tauri::webview::PermissionResponse::Default
            }
        })
        .setup(|app| {
            // First thing: `app_log_dir()` needs the `AppHandle`, which
            // doesn't exist before `.setup()` runs, so this is as early as
            // the app-wide logger can be installed. Every `log::` call
            // before this point (none, today) would otherwise go nowhere,
            // same as before this logger existed at all.
            let log_file = app.path().app_log_dir().ok().map(|d| d.join("snowdrop.log"));
            if let Some(log_file) = log_file.clone() {
                applog::install(log_file);
            }
            // Kick off the GStreamer registry warm-up now that the logger
            // exists to report it (see `appimage::warm_registry_in_background`;
            // no-op outside an AppImage).
            #[cfg(target_os = "linux")]
            appimage::warm_registry_in_background();
            let handle = app.handle().clone();
            // signal-cli keeps Snowdrop's own data (linked account, keys) apart
            // from any signal-cli you use on the command line.
            let app_data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&app_data_dir)?;
            // Holds a downloaded signal-cli and (below) its own data dir; no
            // other local account should be able to read either.
            config::secure_dir(&app_data_dir)?;
            // One-time move of any signal-cli install left at the pre-fix
            // location (`<app_data_dir>/signal-cli/<version>/`), which used
            // to share a folder with signal-cli's own data dir — see
            // `signal_cli_install`'s module docs. Best-effort: a failure here
            // just means the next download re-fetches it.
            if let Err(e) = signal_cli_install::migrate_old_installs(&app_data_dir) {
                log::warn!("signal-cli-install: couldn't migrate an old install to its new location: {e}");
            }
            // Best-effort cleanup of the stale window-state file left behind
            // by the now-removed `tauri_plugin_window_state` plugin: on
            // tiling compositors it restored a "maximized" flag the
            // compositor itself had set for tiling purposes, which made the
            // window come back maximized and cover other tiles.
            if let Ok(config_dir) = app.path().app_config_dir() {
                let _ = std::fs::remove_file(config_dir.join(".window-state.json"));
            }
            let signal_cli_data_override = std::env::var_os("SNOWDROP_SIGNAL_CLI_DATA");
            let data_dir = signal_cli_data_override.clone().map(PathBuf::from).unwrap_or(app_data_dir.join("signal-cli"));
            let paths = Paths {
                app_data_dir: app_data_dir.clone(),
                data_dir: data_dir.clone(),
                bundled: config::bundled_sidecar(),
            };
            app.manage(AppPaths { data_dir, log_file: log_file.clone() });

            // The storage state machine (docs/agents/ENCRYPTION.md): its own lock,
            // its own keys.json, held behind a std Mutex since every command
            // that touches it is a brief, synchronous critical section.
            // The plain, watched config tier (`configdir.rs`): `$XDG_CONFIG_HOME/snowdrop`.
            // Without a resolvable folder the window keeps everything in encrypted storage.
            let config_root = configdir::config_root();
            let config_service = config_root.clone().and_then(|root| {
                let events = app.handle().clone();
                let emit: configdir::Emit = Arc::new(move |snapshot| {
                    if let Err(error) = events.emit_to("main", configdir::EVENT_CONFIG_CHANGED, &snapshot) {
                        log::warn!("couldn't forward a config change: {error}");
                    }
                });
                match configdir::ConfigService::start(root, configdir::DEBOUNCE, emit) {
                    Ok(service) => Some(Arc::new(service)),
                    Err(error) => {
                        log::warn!("the config folder isn't being watched: {error}");
                        None
                    }
                }
            });
            app.manage(commands::ConfigTier(config_service.clone()));
            let mut storage_paths = storage::StoragePaths::new(app_data_dir.clone(), log_file, signal_cli_data_override.is_some());
            if let Some(root) = config_root {
                storage_paths = storage_paths.with_config_dir(root);
            }
            let mut storage_service =
                storage::StorageService::new(storage_paths, secrets::KeyringStore::new(), Box::new(vault::resolve_runtime_dir));
            storage_service.setup()?;
            startup::mark("storage setup done");

            // The signal-cli vault bridge (docs/agents/ENCRYPTION.md, "signal-cli
            // vault"; task 4b): reaches the storage service it's managed
            // alongside only through two closures, so `vault_bridge` stays
            // independent of `storage::StorageService`'s own shape. Managed
            // as `Mutex<StorageService>` below, same as before this task;
            // these closures look it up lazily through the `AppHandle`
            // rather than capturing it directly, so nothing here has to
            // change how commands.rs reaches it.
            let vault_disabled = signal_cli_data_override.is_some();
            let handle_for_unlock = handle.clone();
            let is_unlocked: vault_bridge::IsUnlocked = Box::new(move || {
                handle_for_unlock.state::<std::sync::Mutex<storage::StorageService>>().lock().expect("storage lock").webcache_key().is_some()
            });
            let handle_for_parts = handle.clone();
            let take_session_parts: vault_bridge::TakeSessionParts = Box::new(move || {
                handle_for_parts.state::<std::sync::Mutex<storage::StorageService>>().lock().expect("storage lock").vault_session_parts()
            });
            let (vault, vault_rx) = vault_bridge::VaultBridge::new(vault_disabled, is_unlocked, take_session_parts);
            tauri::async_runtime::spawn(vault_bridge::run_sync_loop(vault.clone(), vault_rx));

            let service = Service::new(paths, Arc::new(WebviewSink(handle)), vault.clone());
            // Before anything can start the backend.
            if let Some(switch) = daemon_switch::Switch::from_args(&std::env::args().collect::<Vec<_>>()) {
                service.request_switch(switch);
            }

            // Erase hook (docs/agents/ENCRYPTION.md, "Erase"): stop signal-cli, then
            // discard the vault session *without* a final sync — erasing
            // can't be allowed to re-create what it just deleted — before
            // `storage::StorageService::erase_all` deletes the vault and
            // runtime dirs itself.
            let service_for_erase = service.clone();
            let vault_for_erase = vault.clone();
            storage_service.add_on_erase(move || {
                // The config folder is deleted next: stop watching it first.
                if let Some(config) = &config_service {
                    config.stop();
                }
                service_for_erase.forget_last_connect();
                tauri::async_runtime::block_on(service_for_erase.stop_backend());
                vault_for_erase.discard();
            });

            // Where a big file waits on its way to signal-cli (`attachment_scratch.rs`): in RAM, emptied now (a
            // crash leaves files behind) and again at exit. Without a RAM-backed folder there is none, and the
            // webview sends a file inline instead.
            let scratch = match vault::resolve_outgoing_dir() {
                Ok(root) => {
                    let scratch = attachment_scratch::AttachmentScratch::new(root);
                    match scratch.prepare() {
                        Ok(()) => Some(Arc::new(scratch)),
                        Err(error) => {
                            log::warn!("attachment scratch: not available ({})", error.message);
                            None
                        }
                    }
                }
                Err(error) => {
                    log::info!("attachment scratch: not available ({})", error.message);
                    None
                }
            };
            app.manage(commands::ScratchState(scratch));
            app.manage(service);
            app.manage(std::sync::Mutex::new(storage_service));
            app.manage(Arc::new(InstallState::new(app_data_dir)));
            app.manage(Arc::new(CloseGate::new()));
            // See `tray::init`'s own doc comment for why this never panics
            // or fails `setup()` even with no usable tray host. (`handle`
            // was already moved into `WebviewSink` above; `app.handle()`
            // borrows a fresh one.)
            app.manage(Arc::new(std::sync::Mutex::new(tray::init(app.handle()))));
            app.manage(Arc::new(tray::CloseToTray::new()));
            // The window is created hidden (tauri.conf.json) and shown here,
            // unless started with `--start-in-tray` and a tray exists.
            let args = std::env::args().collect::<Vec<_>>();
            if wants_safe_mode(&args) {
                open_in_safe_mode(app.handle());
            }
            let start_in_tray = tray::wants_start_in_tray(&args);
            if start_in_tray && tray::available(app.handle()) {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    if !tray::appears(tray::is_shown).await {
                        log::warn!("snowdrop: --start-in-tray ignored: there is no system tray to start in.");
                        show_main_window(&handle);
                    }
                });
            } else {
                if start_in_tray {
                    log::warn!("snowdrop: --start-in-tray ignored: there is no system tray to start in.");
                }
                show_main_window(app.handle());
            }
            // Everything the vault bridge reaches through `AppHandle` is
            // managed now. Try the same silent keyring unlock the webview's
            // first `storage_status` would (it only runs that ~2 s later, once
            // the bundle has booted), then — storage open and an account
            // linked last time — start signal-cli while the webview is still
            // loading. A passphrase-only or locked keyring stays locked here;
            // the unlock commands pre-spawn once it opens
            // (`commands::kick_prespawn`).
            let handle_for_prespawn = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let handle = handle_for_prespawn.clone();
                let opened = tauri::async_runtime::spawn_blocking(move || {
                    let storage = handle.state::<std::sync::Mutex<storage::StorageService>>();
                    storage::silent_unlock(storage.inner());
                    let state = storage.lock().expect("storage lock").current_status().state;
                    state == "unlocked"
                })
                .await
                .unwrap_or(false);
                if opened {
                    startup::mark("storage opened by the shell");
                }
                handle_for_prespawn.state::<Arc<Service>>().inner().clone().prespawn().await;
            });
            let paste_gate = Arc::new(paste_gate::PasteGate::default());
            app.manage(paste_gate.clone());
            let mic_gate = Arc::new(mic_gate::MicGate::default());
            app.manage(mic_gate.clone());
            webview_privacy::configure_main_window(app.handle(), paste_gate, mic_gate);
            startup::mark("setup complete");
            Ok(())
        })
        .on_window_event(|window, event| {
            // Only the main window runs the close handshake; nothing else
            // (e.g. a future secondary window) should delay or prevent exit.
            if window.label() != "main" {
                return;
            }
            let WindowEvent::CloseRequested { api, .. } = event else { return };
            api.prevent_close();
            let handle = window.app_handle();
            // `begin_quit` takes a `WebviewWindow` (it's also called from the
            // tray menu, which only ever has one of those to hand); this
            // handler's own `window` is the plain `Window` half.
            let Some(window) = handle.get_webview_window("main") else { return };
            let gate = handle.state::<Arc<CloseGate>>().inner().clone();
            let (has_icon, close_to_tray) = (tray::available(handle), tray::close_to_tray(handle));
            // Asking the desktop can take a moment: not on the window's thread.
            tauri::async_runtime::spawn(async move {
                match tray::close_decision(has_icon && tray::is_shown().await, close_to_tray) {
                    tray::CloseAction::Hide => {
                        let _ = window.hide();
                    }
                    tray::CloseAction::Quit => begin_quit(&window, gate),
                }
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::clipboard_read_files,
            commands::notification_show,
            commands::notification_close,
            commands::signal_cli_connect,
            commands::signal_cli_restart,
            commands::signal_cli_account_refused,
            commands::signal_cli_relink_begin,
            commands::signal_cli_relink_complete,
            commands::signal_cli_relink_cancel,
            commands::signal_cli_request,
            commands::signal_cli_subscribe,
            commands::signal_cli_cancel,
            commands::signal_cli_unsubscribe,
            commands::signal_cli_ack,
            commands::signal_cli_probe,
            commands::signal_cli_locate,
            commands::signal_cli_pinned_release,
            commands::signal_cli_install_status,
            commands::signal_cli_install,
            commands::signal_cli_install_cancel,
            commands::desktop_info,
            commands::open_external,
            commands::link_preview_fetch,
            commands::attachment_scratch_write,
            commands::attachment_scratch_remove,
            commands::storage_keyring_status,
            commands::storage_status,
            commands::storage_setup,
            commands::storage_unlock,
            commands::storage_create_recovery,
            commands::storage_confirm_recovery,
            commands::storage_remove_recovery,
            commands::storage_set_passphrase,
            commands::storage_enroll_keyring,
            commands::storage_webcache_key,
            commands::storage_export_encrypt,
            commands::storage_erase_all,
            commands::storage_sign_out,
            commands::app_restart,
            commands::app_close_ready,
            commands::app_set_unread,
            commands::app_set_close_to_tray,
            commands::frontend_log,
            commands::log_set_verbose,
            commands::log_recent,
            commands::log_open_folder,
            commands::config_tier_read,
            commands::config_tier_write,
            commands::config_tier_remove,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Snowdrop");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Nothing staged outlives the app (a send in flight loses its file, and was being stopped anyway).
            if let Some(scratch) = app.state::<commands::ScratchState>().0.as_ref() {
                scratch.sweep();
            }
            // Stop signal-cli with the app (closing stdin lets it save first).
            let service = app.state::<Arc<Service>>().inner().clone();
            // Bounded: the window is already gone, so a stuck shutdown would
            // only leave a process nobody can see, holding the instance lock.
            // Stopping signal-cli and the vault's final sync each get their
            // own budget, so a slow stop can't cut the final sync short.
            tauri::async_runtime::block_on(service.shutdown_within(EXIT_BACKEND_BUDGET));
        }
    });
}

/// Longest the Exit handler waits for signal-cli to stop (its own grace
/// period plus the kill and reap waits fit inside it). The vault's final sync
/// that follows is bounded separately, by `vault_bridge`'s shutdown budget.
const EXIT_BACKEND_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_mode_only_with_the_exact_flag() {
        assert!(wants_safe_mode(&["snowdrop", "--safe"]));
        assert!(wants_safe_mode(&["snowdrop", "--start-in-tray", "--safe"]));
        assert!(!wants_safe_mode(&["snowdrop"]));
        assert!(!wants_safe_mode(&["snowdrop", "--safe=1", "safe"]));
    }

    #[test]
    fn safe_mode_url_replaces_the_query_and_keeps_the_page() {
        let url = url::Url::parse("http://tauri.localhost/index.html?x=1#top").unwrap();
        assert_eq!(
            safe_mode_url(url).as_str(),
            "http://tauri.localhost/index.html?safe=1#top"
        );
        let plain = url::Url::parse("tauri://localhost").unwrap();
        assert_eq!(safe_mode_url(plain).query(), Some("safe=1"));
    }
}
