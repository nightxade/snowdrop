//! The config folder, watched by the shell, for the settings.

use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use futures_util::future::LocalBoxFuture;
use snowdrop_core::config::{ConfigFile, ConfigFiles, ConfigPath, ConfigSnapshot, WriteOutcome};
use snowdrop_core::{Emitter, Result, Runtime, Task};
use snowdrop_shell::configdir::{
    ConfigService, ConfigSnapshot as Scanned, FileEntry, WriteOutcome as Written,
};
use snowdrop_shell::error::Error as ShellError;

use crate::error::to_core;
use crate::worker::Worker;

fn file(entry: FileEntry) -> ConfigFile {
    ConfigFile {
        text: entry.text,
        raw: entry.raw,
        error: entry.error,
    }
}

fn snapshot(scanned: Scanned) -> ConfigSnapshot {
    let themes = scanned.themes.into_iter();
    ConfigSnapshot {
        config: file(scanned.config),
        css: file(scanned.css),
        themes: themes.map(|(name, entry)| (name, file(entry))).collect(),
    }
}

/// Dropping it ends the watching.
pub struct ConfigFolder {
    worker: Worker,
    service: Arc<ConfigService>,
    changes: Emitter<ConfigSnapshot>,
    _watching: Task,
}

impl fmt::Debug for ConfigFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ConfigFolder")
    }
}

impl ConfigFolder {
    /// Reads the folder and watches it from now on. A change is reported once the files have been
    /// left alone for `quiet`.
    pub fn open(
        runtime: &Runtime,
        worker: Worker,
        folder: PathBuf,
        quiet: Duration,
    ) -> Result<Rc<Self>> {
        let (found, mut news) = unbounded();
        let emit = move |scanned| {
            // Nobody reads any more once the folder is let go of.
            let _ = found.unbounded_send(scanned);
        };
        let service =
            ConfigService::start(folder, quiet, Arc::new(emit)).map_err(|error| to_core(&error))?;
        let changes = Emitter::default();
        let told = changes.clone();
        let watching = runtime.spawn(async move {
            while let Some(scanned) = news.next().await {
                told.emit(&snapshot(scanned));
            }
        });
        Ok(Rc::new(Self {
            worker,
            service: Arc::new(service),
            changes,
            _watching: watching,
        }))
    }

    /// The watching itself, for who has to end it before the folder goes.
    pub fn service(&self) -> Arc<ConfigService> {
        Arc::clone(&self.service)
    }

    fn change(
        &self,
        change: impl FnOnce(&ConfigService) -> Result<Written, ShellError> + Send + 'static,
    ) -> LocalBoxFuture<'static, Result<WriteOutcome>> {
        let service = Arc::clone(&self.service);
        let done = self.worker.block(move || change(&service));
        Box::pin(async move {
            match done.await {
                Ok(Written::Written) => Ok(WriteOutcome::Written),
                Ok(Written::Conflict { current }) => Ok(WriteOutcome::Conflict(file(current))),
                Err(error) => Err(to_core(&error)),
            }
        })
    }
}

impl ConfigFiles for ConfigFolder {
    fn read(&self) -> ConfigSnapshot {
        snapshot(self.service.read())
    }

    fn changes(&self) -> &Emitter<ConfigSnapshot> {
        &self.changes
    }

    fn write(
        &self,
        path: ConfigPath,
        text: String,
        base: Option<String>,
    ) -> LocalBoxFuture<'static, Result<WriteOutcome>> {
        self.change(move |files| files.write(&path.to_string(), &text, base.as_deref()))
    }

    fn remove(
        &self,
        path: ConfigPath,
        base: Option<String>,
    ) -> LocalBoxFuture<'static, Result<WriteOutcome>> {
        self.change(move |files| files.remove(&path.to_string(), base.as_deref()))
    }
}

impl Drop for ConfigFolder {
    fn drop(&mut self) {
        // It waits for the watching thread, so not here.
        let service = Arc::clone(&self.service);
        drop(self.worker.block(move || service.stop()));
    }
}
