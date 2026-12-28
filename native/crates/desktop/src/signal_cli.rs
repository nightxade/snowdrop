//! Looking after signal-cli, through the shell.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use futures_channel::mpsc;
use futures_util::StreamExt;
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::signal_cli::{
    Installed, Places, Probed, Program, Received, Release, SignalCliCare, Source,
};
use snowdrop_core::stores::settings::DesktopConnection;
use snowdrop_shell::config::{BinarySource, ResolvedBinary};
use snowdrop_shell::redact::redact_home_dir;
use snowdrop_shell::service::Service;
use snowdrop_shell::signal_cli_install::{
    self as install, InstallState, InstallStatus, Progress, ProgressSink,
};

use crate::error::to_core;
use crate::transport::connect_config;
use crate::worker::Worker;

pub struct SignalCliPrograms {
    worker: Worker,
    service: Arc<Service>,
    downloads: Arc<InstallState>,
    places: Places,
}

impl fmt::Debug for SignalCliPrograms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignalCliPrograms")
    }
}

impl SignalCliPrograms {
    /// signal-cli keeps its account in `data`.
    pub fn new(
        worker: Worker,
        service: Arc<Service>,
        downloads: Arc<InstallState>,
        data: &Path,
        log: Option<&Path>,
    ) -> Self {
        let shown = |path: &Path| redact_home_dir(&path.to_string_lossy());
        Self {
            worker,
            service,
            downloads,
            places: Places {
                data: shown(data),
                log: log.map(shown),
            },
        }
    }
}

const fn source(source: BinarySource) -> Source {
    match source {
        BinarySource::Configured => Source::Configured,
        BinarySource::Patched => Source::Patched,
        BinarySource::PatchedNative => Source::PatchedNative,
        BinarySource::Downloaded => Source::Downloaded,
        BinarySource::Bundled => Source::Bundled,
        BinarySource::Path => Source::Path,
    }
}

fn program(binary: &ResolvedBinary) -> Program {
    Program {
        path: redact_home_dir(&binary.path.to_string_lossy()),
        source: source(binary.source),
    }
}

fn installed(status: InstallStatus) -> Option<Installed> {
    Some(Installed {
        version: status.version,
        path: redact_home_dir(&status.path?.to_string_lossy()),
    })
}

#[async_trait(?Send)]
impl SignalCliCare for SignalCliPrograms {
    async fn probe(&self, desktop: &DesktopConnection) -> Result<Probed> {
        let (service, config) = (Arc::clone(&self.service), connect_config(desktop));
        let probed = self
            .worker
            .run(async move { service.probe(config).await })
            .await
            .map_err(|error| to_core(&error))?;
        Ok(Probed {
            accounts: probed.accounts,
            version: probed.version,
            source: probed.binary.map(|binary| source(binary.source)),
        })
    }

    async fn locate(&self, binary_path: &str) -> Result<Program> {
        let given = Some(binary_path.trim().to_owned()).filter(|path| !path.is_empty());
        let service = Arc::clone(&self.service);
        let found = self
            .worker
            .block(move || service.locate(given.as_deref()))
            .await;
        found
            .map(|binary| program(&binary))
            .map_err(|error| to_core(&error))
    }

    async fn installed(&self) -> Option<Installed> {
        let downloads = Arc::clone(&self.downloads);
        let status = self
            .worker
            .block(move || install::status(&downloads.app_data_dir));
        installed(status.await)
    }

    fn release(&self) -> Result<Release> {
        let pinned = install::pinned().map_err(|error| to_core(&error))?;
        Ok(Release {
            version: pinned.version,
            project: pinned.repo,
            size: pinned.download_size_bytes,
        })
    }

    fn places(&self) -> Places {
        self.places.clone()
    }

    async fn install(&self, on_progress: Box<dyn Fn(Received)>) -> Result<Installed> {
        let (send, mut progress) = mpsc::unbounded();
        let sink: ProgressSink = Arc::new(move |Progress { received, total }| {
            // Whoever wanted to know may be gone.
            let _ = send.unbounded_send(Received {
                bytes: received,
                total,
            });
        });
        let downloads = Arc::clone(&self.downloads);
        let done = self
            .worker
            .run(async move { install::install_pinned(&downloads, sink).await });
        // This ends with the download, which holds the other end.
        while let Some(received) = progress.next().await {
            on_progress(received);
        }
        let status = done.await.map_err(|error| to_core(&error))?;
        // It was just put there.
        installed(status).ok_or_else(|| Error::new(ErrorKind::NotInstalled, ""))
    }

    fn cancel_install(&self) {
        self.downloads.cancel();
    }
}
