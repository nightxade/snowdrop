fn main() {
    // See src/gtk_clipboard_guard.rs: WebKitGTK's call must resolve to the binary's definition.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic-symbol=gtk_clipboard_request_targets");
    }
    // An app manifest makes the app's own commands permission-gated like
    // plugin commands: only those listed in capabilities/main.json are callable.
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "clipboard_read_files",
            "notification_show",
            "notification_close",
            "signal_cli_connect",
            "signal_cli_restart",
            "signal_cli_account_refused",
            "signal_cli_relink_begin",
            "signal_cli_relink_complete",
            "signal_cli_relink_cancel",
            "signal_cli_request",
            "signal_cli_cancel",
            "signal_cli_subscribe",
            "signal_cli_unsubscribe",
            "signal_cli_ack",
            "signal_cli_probe",
            "signal_cli_locate",
            "signal_cli_pinned_release",
            "signal_cli_install_status",
            "signal_cli_install",
            "signal_cli_install_cancel",
            "desktop_info",
            "open_external",
            "link_preview_fetch",
            "attachment_scratch_write",
            "attachment_scratch_remove",
            "storage_keyring_status",
            "storage_status",
            "storage_setup",
            "storage_unlock",
            "storage_create_recovery",
            "storage_confirm_recovery",
            "storage_remove_recovery",
            "storage_set_passphrase",
            "storage_enroll_keyring",
            "storage_webcache_key",
            "storage_export_encrypt",
            "storage_erase_all",
            "storage_sign_out",
            "app_restart",
            "app_close_ready",
            "app_set_unread",
            "app_set_close_to_tray",
            "frontend_log",
            "log_set_verbose",
            "log_recent",
            "log_open_folder",
            "config_tier_read",
            "config_tier_write",
            "config_tier_remove",
        ])),
    )
    .expect("failed to run tauri-build");
}
