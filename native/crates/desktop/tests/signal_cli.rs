//! Looking after the project's stand-in for signal-cli, through the shell.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use std::sync::Arc;

use common::{Shell, desktop, fake, on_a_window};
use snowdrop_core::error::ErrorKind;
use snowdrop_core::signal_cli::{SignalCliCare, Source};
use snowdrop_core::stores::settings::{DaemonMode, DesktopConnection};
use snowdrop_desktop::SignalCliPrograms;
use snowdrop_shell::signal_cli_install::InstallState;

fn programs(shell: &Shell) -> SignalCliPrograms {
    let downloads = InstallState::new(shell.folder.path().to_owned());
    let (worker, service) = (shell.worker.clone(), Arc::clone(&shell.service));
    SignalCliPrograms::new(
        worker,
        service,
        Arc::new(downloads),
        shell.folder.path(),
        None,
    )
}

#[test]
fn a_program_is_tried_without_running_it_for_good() {
    on_a_window(async |worker| {
        let shell = Shell::new(worker, "{}");
        let programs = programs(&shell);
        let probed = programs.probe(&desktop()).await.unwrap();
        assert_eq!(probed.source, Some(Source::Configured));
        assert!(probed.version.is_some());
        // Only the one that runs can tell.
        assert_eq!(probed.accounts, None);

        let _running = shell.connected().await;
        let probed = programs.probe(&desktop()).await.unwrap();
        assert!(probed.accounts.is_some());
        shell.stop().await;
    });
}

#[test]
fn a_program_is_found_where_the_user_says() {
    on_a_window(async |worker| {
        let shell = Shell::new(worker, "{}");
        let programs = programs(&shell);
        let found = programs.locate(&format!(" {} ", fake())).await.unwrap();
        assert_eq!(found.source, Source::Configured);
        assert!(found.path.ends_with("/signal-cli"));
        let lost = programs.locate("/nowhere/signal-cli").await.unwrap_err();
        assert_ne!(lost.kind, ErrorKind::Internal);
        shell.stop().await;
    });
}

#[test]
fn only_a_daemon_on_this_computer_is_asked() {
    on_a_window(async |worker| {
        let shell = Shell::new(worker, "{}");
        let elsewhere = DesktopConnection {
            mode: DaemonMode::External,
            external_url: "http://192.0.2.1:8080".to_owned(),
            ..desktop()
        };
        let refused = programs(&shell).probe(&elsewhere).await.unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Config);
        shell.stop().await;
    });
}

#[test]
fn it_knows_what_it_would_download() {
    on_a_window(async |worker| {
        let shell = Shell::new(worker, "{}");
        let programs = programs(&shell);
        assert_eq!(programs.installed().await, None);
        let release = programs.release().unwrap();
        assert!(release.project.starts_with("https://github.com/"));
        // There is none to give up.
        programs.cancel_install();
        shell.stop().await;
    });
}
