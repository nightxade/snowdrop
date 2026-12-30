//! What is there once in a run, whatever the window shows: the threads, the folders, the storage
//! and signal-cli.

use std::cell::Cell;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use snowdrop_app::connections::Connection;
use snowdrop_app::old_app::keep_records;
use snowdrop_core::archive::Archive;
use snowdrop_core::config::{ConfigFiles, ConfigPath, WriteOutcome, settings_in};
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::old_app::{Brought, Copied};
use snowdrop_core::records::{KeptRecords, Records};
use snowdrop_core::storage::{Methods, Unlock};
use snowdrop_core::stores::settings::Settings;
use snowdrop_core::{Runtime, signal_cli::SignalCliCare};
use snowdrop_crypto::Key32;
use snowdrop_desktop::{
    ConfigFolder, Feed, OldStorage, SignalCli, SignalCliPrograms, Worker, reports, to_core,
};
use snowdrop_history::History;
use snowdrop_shell::app_id::{AppDirs, AppId, Env};
use snowdrop_shell::attachment_scratch::AttachmentScratch;
use snowdrop_shell::daemon_switch::Switch;
use snowdrop_shell::old_app::{self as shell_old_app, OldConfig};
use snowdrop_shell::secrets::KeyringStore;
use snowdrop_shell::service::Service;
use snowdrop_shell::signal_cli_install::InstallState;
use snowdrop_shell::storage::StorageService;
use snowdrop_shell::vault_bridge::{VaultBridge, run_sync_loop};
use snowdrop_shell::{applog, config, configdir, control, vault};
use tokio::runtime;

use crate::previews;

/// How long signal-cli gets to save and stop at the end. The window is gone by then: nobody would
/// see a program that hangs.
const STOPPING: Duration = Duration::from_secs(10);

pub type AppStorage = Arc<Mutex<StorageService<KeyringStore>>>;

pub struct Basis {
    /// Until the end.
    threads: Cell<Option<runtime::Runtime>>,
    pub worker: Worker,
    pub dirs: AppDirs,
    pub storage: AppStorage,
    pub service: Arc<Service>,
    pub feed: Rc<Feed>,
    /// `None` where the folder can't be used: the settings are then stored with everything else.
    pub config: Option<Rc<ConfigFolder>>,
    downloads: Arc<InstallState>,
    scratch: Option<Arc<AttachmentScratch>>,
}

impl fmt::Debug for Basis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Basis").finish_non_exhaustive()
    }
}

fn io(error: impl fmt::Display) -> Error {
    Error::new(ErrorKind::Io, error.to_string())
}

/// Where a large file waits on its way to signal-cli, emptied of what a crash left there. Without
/// it files go to signal-cli inside the request.
fn scratch(app: &AppId) -> Option<Arc<AttachmentScratch>> {
    let prepared = vault::resolve_outgoing_dir(app).and_then(|folder| {
        let scratch = AttachmentScratch::new(folder);
        scratch.prepare().map(|()| Arc::new(scratch))
    });
    match prepared {
        Ok(scratch) => Some(scratch),
        Err(error) => {
            log::info!("files go to signal-cli without a stop: {}", error.message);
            None
        }
    }
}

fn watched(
    runtime: &Runtime,
    worker: &Worker,
    folder: Option<PathBuf>,
) -> Option<Rc<ConfigFolder>> {
    let opened = ConfigFolder::open(runtime, worker.clone(), folder?, configdir::DEBOUNCE);
    match opened {
        Ok(folder) => Some(folder),
        Err(error) => {
            log::error!("the config folder can't be used, the settings stay encrypted: {error}");
            None
        }
    }
}

/// Keeps signal-cli's account encrypted while it is not in use. It reaches the storage only
/// through what it is given here.
fn keep_vault(
    storage: &AppStorage,
    is_outside: bool,
    threads: &runtime::Handle,
) -> Arc<VaultBridge> {
    let (looks, takes) = (Arc::downgrade(storage), Arc::downgrade(storage));
    let is_unlocked = move || {
        looks.upgrade().is_some_and(|storage| {
            let storage = storage.lock().unwrap_or_else(PoisonError::into_inner);
            storage.webcache_key().is_some()
        })
    };
    let take = move || {
        let storage = takes.upgrade().ok_or_else(|| {
            let kind = snowdrop_shell::error::ErrorKind::Aborted;
            snowdrop_shell::error::Error::new(kind, "Snowdrop is closing.")
        })?;
        let mut storage = storage.lock().unwrap_or_else(PoisonError::into_inner);
        storage.vault_session_parts()
    };
    let (vault, asked) = VaultBridge::new(is_outside, Box::new(is_unlocked), Box::new(take));
    threads.spawn(run_sync_loop(Arc::clone(&vault), asked));
    vault
}

impl Basis {
    pub fn new(runtime: &Runtime, switch: Option<Switch>) -> Result<Self> {
        let app = AppId::native();
        let dirs = AppDirs::resolve(&app, &Env::current(&app))
            .ok_or_else(|| io("there is no home folder"))?;
        applog::install(dirs.log_file.clone());
        applog::log_panics();
        std::fs::create_dir_all(&dirs.data_dir).map_err(io)?;
        // Nobody else on this computer has a use for what is in it.
        config::secure_dir(&dirs.data_dir).map_err(|error| to_core(&error))?;

        let threads = runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(io)?;
        let worker = Worker::new(threads.handle().clone());
        let config = watched(runtime, &worker, dirs.config_dir.clone());

        let ram = app.clone();
        let paths = dirs
            .storage_paths()
            .with_databases(databases(&dirs.data_dir));
        let mut storage = StorageService::new(
            paths,
            KeyringStore::new(&app),
            Box::new(move || vault::resolve_runtime_dir(&ram)),
        );
        storage.setup().map_err(|error| to_core(&error))?;
        let storage = Arc::new(Mutex::new(storage));
        let is_outside = dirs.signal_cli_data_overridden;
        let vault = keep_vault(&storage, is_outside, threads.handle());

        let (sink, reports) = reports();
        let service = Service::new(dirs.service_paths(), sink, Arc::clone(&vault));
        if let Some(switch) = switch {
            service.request_switch(switch);
        }
        control::register_erase_hook(
            &mut storage.lock().unwrap_or_else(PoisonError::into_inner),
            Arc::clone(&service),
            vault,
            config.as_ref().map(|folder| folder.service()),
            threads.handle().clone(),
        );
        Ok(Self {
            worker,
            storage,
            service,
            feed: Feed::new(runtime, reports),
            config,
            downloads: Arc::new(InstallState::new(dirs.data_dir.clone())),
            scratch: scratch(&app),
            dirs,
            threads: Cell::new(Some(threads)),
        })
    }

    /// The settings as far as they can be read while the storage is closed.
    pub fn look(&self) -> Settings {
        let folder = self.config.as_ref();
        folder.map_or_else(Settings::default, |folder| settings_in(&folder.read()))
    }

    /// The app's own small records, once the storage is open.
    pub async fn open_records(&self, runtime: &Runtime) -> Result<KeptRecords> {
        let storage = Arc::clone(&self.storage);
        let path = records_path(&self.dirs.data_dir);
        let opened = self
            .worker
            .block(move || History::open(path, &key(&storage)?).map_err(Error::from));
        KeptRecords::read(runtime, Archive::on_a_thread(opened.await?)?).await
    }

    /// The user's own account first: the demo is only for looking around.
    pub fn connections(&self) -> Rc<[Box<dyn Connection>]> {
        let storage = Arc::clone(&self.storage);
        let path = messages_path(&self.dirs.data_dir);
        let account = SignalCli {
            worker: self.worker.clone(),
            service: Arc::clone(&self.service),
            feed: Rc::clone(&self.feed),
            scratch: self.scratch.clone(),
            thumbnailer: Some(previews::thumbnailer(&self.worker)),
            history: Rc::new(move || Ok(History::open(&path, &key(&storage)?)?)),
        };
        let demo = snowdrop_app::connections::Demo(snowdrop_demo::Options::default());
        Rc::new([Box::new(account), Box::new(demo)])
    }

    /// The web app's data on this computer, wherever that would be.
    fn old_storage(&self) -> Option<OldStorage<KeyringStore>> {
        let env = Env::current(&AppId::native());
        let app = shell_old_app::OldApp::resolve(&env)?;
        Some(OldStorage::new(
            self.worker.clone(),
            app,
            shell_old_app::keyring(),
        ))
    }

    /// The ways to unlock the old app's data, if there is some and this app has no messages yet.
    pub async fn look_for_old_app(&self) -> Option<Methods> {
        let ways = self.old_storage()?.ways().await?;
        let storage = Arc::clone(&self.storage);
        let path = messages_path(&self.dirs.data_dir);
        let is_empty = self.worker.block(move || {
            let usable = key(&storage).and_then(|key| Ok(History::open(path, &key)?.is_empty()?));
            usable.unwrap_or_else(|error| {
                log::warn!("the history can't be looked at: {error}");
                false
            })
        });
        is_empty.await.then_some(ways)
    }

    /// Copies what the old app has into `records`, the config folder and the history, which
    /// nobody may have open. The history comes last: until then nothing has begun.
    pub async fn bring_over(
        &self,
        records: &dyn Records,
        with: Option<Unlock>,
        on_progress: impl Fn(Copied),
    ) -> Result<Brought> {
        let missing = || Error::new(ErrorKind::Io, "The old Snowdrop is gone.");
        let old = self.old_storage().ok_or_else(missing)?;
        let copy = arriving_path(&self.dirs.data_dir);
        let key = key(&self.storage)?;
        let taken = old.read(with, copy.clone(), key, on_progress).await?;
        if let Some(folder) = &self.config {
            keep_config(&**folder, taken.config).await?;
        }
        keep_records(records, taken.records).await?;
        old.finish(copy, messages_path(&self.dirs.data_dir)).await?;
        Ok(Brought {
            messages: taken.moved.messages,
            waiting: taken.moved.waiting,
            unreadable: taken.moved.unreadable,
        })
    }

    pub fn signal_cli(&self) -> Rc<dyn SignalCliCare> {
        Rc::new(SignalCliPrograms::new(
            self.worker.clone(),
            Arc::clone(&self.service),
            Arc::clone(&self.downloads),
            &self.dirs.signal_cli_data_dir,
            Some(&self.dirs.log_file),
        ))
    }

    /// Lets signal-cli save and stop. The last thing to do.
    pub fn end(&self) {
        if let Some(scratch) = &self.scratch {
            // A send that is still under way was being stopped anyway.
            scratch.sweep();
        }
        if let Some(threads) = self.threads.take() {
            threads.block_on(self.service.shutdown_within(STOPPING));
            // Nothing left on them is worth waiting for.
            threads.shutdown_background();
        }
    }
}

/// The old app's look and shortcuts, in place of what this one started with.
async fn keep_config(files: &dyn ConfigFiles, old: OldConfig) -> Result<()> {
    let now = files.read();
    let mut wanted = vec![
        (ConfigPath::Config, old.config, now.config.raw),
        (ConfigPath::Css, old.css, now.css.raw),
    ];
    for (name, text) in old.themes {
        let there = now.themes.get(&name).and_then(|file| file.raw.clone());
        wanted.push((ConfigPath::Theme(name), Some(text), there));
    }
    for (path, text, there) in wanted {
        let Some(text) = text.filter(|text| Some(text) != there.as_ref()) else {
            continue;
        };
        if let WriteOutcome::Conflict(_) = files.write(path, text, there).await? {
            // Someone writes it right now. It is theirs.
            log::info!("a config file changed while the old one was brought over: it stays");
        }
    }
    Ok(())
}

fn records_path(data: &Path) -> PathBuf {
    data.join("records.db")
}

fn messages_path(data: &Path) -> PathBuf {
    data.join("messages.db")
}

/// Where the messages of the old app are gathered before they are all there.
fn arriving_path(data: &Path) -> PathBuf {
    data.join("messages.arriving.db")
}

/// What the storage's key opens, and goes with it.
fn databases(data: &Path) -> Vec<PathBuf> {
    vec![records_path(data), messages_path(data), arriving_path(data)]
}

/// The key of what the app itself keeps on this computer.
fn key(storage: &AppStorage) -> Result<Key32> {
    let storage = storage.lock().unwrap_or_else(PoisonError::into_inner);
    let key = storage.webcache_key();
    key.and_then(|key| Key32::from_slice(&key))
        .ok_or_else(|| Error::new(ErrorKind::StorageLocked, "Unlock local storage first."))
}
