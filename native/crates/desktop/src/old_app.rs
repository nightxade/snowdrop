//! Reads what the web app kept on this computer.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use futures_util::future::join;
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::old_app::Copied;
use snowdrop_core::storage::{Methods, Unlock};
use snowdrop_crypto::Key32;
use snowdrop_history::{History, HistoryError};
use snowdrop_moving::{Moved, MovingError, Old};
use snowdrop_shell::old_app::{OldApp, OldConfig};
use snowdrop_shell::secrets::{KeyringSlot, SecretStore};
use snowdrop_shell::storage::UnlockMethod;

use crate::{Worker, to_core};

/// The web app's storage. Cheap to clone.
pub struct OldStorage<S: SecretStore> {
    worker: Worker,
    app: OldApp,
    keyring: Arc<KeyringSlot<S>>,
}

impl<S: SecretStore> fmt::Debug for OldStorage<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OldStorage").finish_non_exhaustive()
    }
}

/// What was read there. The history is in a file by then.
#[derive(Debug)]
pub struct Taken {
    /// By their names.
    pub records: BTreeMap<String, String>,
    pub config: OldConfig,
    pub moved: Moved,
}

fn failed(error: &MovingError) -> Error {
    let detail = match error {
        // Newer or older than what is understood: nothing of it is guessed at.
        MovingError::Layout(_) => "The old Snowdrop keeps its data in another way than this app knows. Update the old Snowdrop, start it once, and try again.".to_owned(),
        MovingError::Database(_) => "The old Snowdrop’s data can’t be read.".to_owned(),
        MovingError::History(_) => "The chats can’t be written. The disk may be full.".to_owned(),
    };
    log::error!("bringing over the old app's data failed: {error}");
    Error::new(ErrorKind::Io, detail)
}

/// `file`, and what `SQLite` puts beside it.
fn parts(file: &Path) -> [PathBuf; 3] {
    ["", "-wal", "-shm"].map(|end| {
        let mut name = OsString::from(file);
        name.push(end);
        PathBuf::from(name)
    })
}

/// Removes a history that nobody has open. One that is not there is fine.
fn remove(file: &Path) -> std::io::Result<()> {
    for part in parts(file) {
        match fs::remove_file(part) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Puts the history in `from` where `to` was. Both must be closed.
fn put_in_place(from: &Path, to: &Path) -> std::io::Result<()> {
    let [_, log, _] = parts(from);
    // Closing it wrote the log into the file.
    if fs::metadata(&log).is_ok_and(|log| log.len() > 0) {
        return Err(std::io::Error::other("the copy is still open"));
    }
    remove(to)?;
    fs::rename(from, to)?;
    fs::File::open(to.parent().unwrap_or(Path::new(".")))?.sync_all()
}

impl<S: SecretStore + 'static> OldStorage<S> {
    pub fn new(worker: Worker, app: OldApp, keyring: S) -> Self {
        Self {
            worker,
            app,
            keyring: Arc::new(KeyringSlot::new(keyring)),
        }
    }

    /// The ways to unlock it, if there is anything in it.
    pub fn ways(&self) -> impl Future<Output = Option<Methods>> + use<S> {
        let app = self.app.clone();
        self.worker.block(move || {
            let ways = match app.ways() {
                Ok(ways) => ways?,
                Err(error) => {
                    log::warn!("the old app's key file can't be read: {error}");
                    return None;
                }
            };
            // The files are only looked for: without the key nothing in them says anything.
            let looked = Old::is_there(&app.data_dir);
            looked.then_some(Methods {
                keyring: ways.keyring,
                recovery: ways.recovery,
                passphrase: ways.passphrase,
            })
        })
    }

    /// Reads everything, and writes the history to `copy`, sealed with `key`. What was in `copy`
    /// is gone. After a failure there is no such file.
    pub async fn read(
        &self,
        with: Option<Unlock>,
        copy: PathBuf,
        key: Key32,
        on_progress: impl Fn(Copied),
    ) -> Result<Taken> {
        let (app, keyring) = (self.app.clone(), Arc::clone(&self.keyring));
        let (tell, mut told) = unbounded();
        let reading = self.worker.block(move || {
            let typed = with.as_ref().map(|with| match with {
                Unlock::Recovery(key) => (UnlockMethod::Recovery, key.reveal()),
                Unlock::Passphrase(typed) => (UnlockMethod::Passphrase, typed.reveal()),
            });
            // Held until the end: the web app must not write meanwhile.
            let opened = app.open(&keyring, typed).map_err(|error| to_core(&error))?;
            let taken = take(&app, &opened.key, &copy, &key, move |messages, of| {
                // Nobody has to be listening.
                let _ = tell.unbounded_send(Copied { messages, of });
            });
            if taken.is_err()
                && let Err(error) = remove(&copy)
            {
                log::warn!("a history that was not finished is left: {error}");
            }
            taken.map_err(|error| failed(&error))
        });
        let telling = async {
            while let Some(copied) = told.next().await {
                on_progress(copied);
            }
        };
        join(reading, telling).await.0
    }

    /// Makes the history in `copy` the one in `place`. Nobody may have either of them open.
    pub fn finish(
        &self,
        copy: PathBuf,
        place: PathBuf,
    ) -> impl Future<Output = Result<()>> + use<S> {
        let done = self.worker.block(move || put_in_place(&copy, &place));
        async move {
            done.await.map_err(|error| {
                log::error!("putting the history in its place failed: {error}");
                Error::new(ErrorKind::Io, "The chats can’t be written.")
            })
        }
    }
}

fn take(
    app: &OldApp,
    old_key: &Key32,
    copy: &Path,
    key: &Key32,
    progress: impl FnMut(u64, u64),
) -> Result<Taken, MovingError> {
    let old = Old::open(&app.data_dir, old_key)?;
    let records = old.records()?;
    remove(copy).map_err(HistoryError::from)?;
    let mut history = History::open(copy, key)?;
    let moved = old.copy_history(&mut history, progress)?;
    // Closing it writes its log into it.
    drop(history);
    Ok(Taken {
        records,
        config: app.config(),
        moved,
    })
}
