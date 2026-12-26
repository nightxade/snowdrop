//! "Link again": the server refuses this computer's account (the phone removed the device), and it is linked anew
//! without losing anything.
//!
//! Linking happens in a staging directory (`<config>/relink`, outside what the vault saves), so the live directory is
//! not touched until the phone turned out to be on the same account. The new `data/` then takes the old one's place in
//! one `RENAME_EXCHANGE`, so a crash leaves either the old state or the new one, never a mix.
//!
//! An account snowdrop-daemon ran goes back to signal-cli: it links into an empty directory (signal-cli must never run
//! on its old copy, and would rebuild its account list from those files), and everything the old `data/` held is set
//! aside inside the new one. It is kept until sign-out or erase: the daemon's store may hold messages the app never
//! stored, and nothing but this computer has them.

use super::{
    Active, Arc, Backend, ConnectConfig, Duration, Error, ErrorKind, Map, Path, PathBuf,
    ProcessOptions, ProcessState, RpcProcess, Service, SystemTime, UNIX_EPOCH, Value, blocking,
    config, daemon_switch,
};
use serde::Serialize;
use std::path::Component;

const STAGING: &str = "relink";
/// Where an old `data/` of a daemon account is kept, inside the new one. signal-cli reads only files there.
const SET_ASIDE: &str = "before-relink";

/// What [`Service::relink_begin`] set up, until it is completed or cancelled.
pub(crate) struct Relinking {
    config_dir: PathBuf,
    /// The account being linked again: only this one is accepted.
    aci: String,
    from_daemon: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RelinkOutcome {
    pub same_account: bool,
}

fn failed(why: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::Internal, format!("Couldn't link again: {why}"))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// signal-cli's account list: (number, aci, registered) of each entry whose account file can be read.
fn signal_cli_accounts(config_dir: &Path) -> Vec<(String, String, bool)> {
    let data = config_dir.join("data");
    let Some(list) = read_json(&data.join("accounts.json")) else {
        return Vec::new();
    };
    let entries = list["accounts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| {
            let path = entry["path"].as_str()?;
            // A file name inside `data/`, nothing else.
            if !matches!(
                Path::new(path).components().collect::<Vec<_>>()[..],
                [Component::Normal(_)]
            ) {
                return None;
            }
            let account = read_json(&data.join(path))?;
            let registered = account["registered"].as_bool()?;
            let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            Some((text(&entry["number"]), text(&entry["uuid"]), registered))
        })
        .collect()
}

fn daemon_aci(config_dir: &Path, account: &str) -> Option<String> {
    let list = read_json(&config_dir.join("data/daemon/accounts.json"))?;
    let entry = list["accounts"]
        .as_array()?
        .iter()
        .find(|a| a["number"] == account || a["aci"] == account)?;
    entry["aci"].as_str().map(str::to_owned)
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    config::secure_dir(to).map_err(|e| std::io::Error::other(e.message))?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Swaps two directories in one step.
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c =
        |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (a, b) = (c(a)?, c(b)?);
    // SAFETY: both are NUL-terminated strings that live across the call.
    #[allow(unsafe_code)]
    let done = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Removes a staging directory: a cancelled or finished link, or what a crash left.
pub(super) fn clear_staging(config_dir: &Path) {
    match std::fs::remove_dir_all(config_dir.join(STAGING)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("couldn't remove the link staging directory: {e}"),
    }
}

impl Service {
    /// The signal-cli directory, once a start has made it.
    fn config_dir_now(&self) -> Option<PathBuf> {
        if self.vault.is_enabled() {
            self.vault.cached_runtime_dir()
        } else {
            Some(self.paths.data_dir.clone())
        }
    }

    /// Whether the server is known to refuse `account` (a number or ACI). Never true because something could not be
    /// reached, loaded or read: signal-cli writes `registered: false` only when the server rejects its credentials,
    /// and snowdrop-daemon answers "User … is not registered." only then.
    pub async fn account_refused(&self, account: &str) -> Result<bool, Error> {
        if self.relinking.lock().expect("relinking lock").is_some() {
            return Ok(true);
        }
        let Some(config_dir) = self.config_dir_now() else {
            return Ok(false);
        };
        if daemon_switch::backend(&config_dir)? == Backend::Daemon {
            if self.active.lock().await.is_none() {
                return Ok(
                    self.daemon_refused.lock().expect("refused lock").as_deref() == Some(account)
                );
            }
            let mut params = Map::new();
            params.insert("account".into(), Value::String(account.to_owned()));
            let reply = self
                .request("listGroups", Some(params), Duration::from_secs(20))
                .await?;
            let message = reply
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let refused = message.starts_with("User ") && message.ends_with(" is not registered.");
            *self.daemon_refused.lock().expect("refused lock") =
                refused.then(|| account.to_owned());
            return Ok(refused);
        }
        let accounts = signal_cli_accounts(&config_dir);
        let ours: Vec<_> = accounts
            .iter()
            .filter(|(number, aci, _)| number == account || aci == account)
            .collect();
        Ok(!ours.is_empty() && ours.iter().all(|(_, _, registered)| !registered))
    }

    /// Stops the backend and starts signal-cli in a fresh staging directory, ready for `startLink`/`finishLink`.
    /// Refuses unless [`account_refused`](Self::account_refused). Calling it again starts over.
    pub async fn relink_begin(&self, config: ConnectConfig, account: &str) -> Result<(), Error> {
        let ConnectConfig::Spawn { binary_path, .. } = config else {
            return Err(failed("Snowdrop doesn't manage an external signal-cli."));
        };
        let again = self.relinking.lock().expect("relinking lock").is_some();
        if !again && !self.account_refused(account).await? {
            return Err(failed("Signal hasn't refused this computer."));
        }
        let program = self.locate(binary_path.as_deref())?;
        let mut active = self.active.lock().await;
        self.refuse_if_retired()?;
        let previous = self.relinking.lock().expect("relinking lock").take();
        if let Some(old) = active.take() {
            self.stop_active(old).await;
        }
        let config_dir = self
            .config_dir_now()
            .ok_or_else(|| failed("local storage isn't open."))?;
        clear_staging(&config_dir);
        let relinking = if let Some(previous) = previous {
            previous
        } else {
            let from_daemon = daemon_switch::backend(&config_dir)? == Backend::Daemon;
            let aci = if from_daemon {
                daemon_aci(&config_dir, account)
            } else {
                signal_cli_accounts(&config_dir)
                    .into_iter()
                    .find(|(number, aci, _)| number == account || aci == account)
                    .map(|(_, aci, _)| aci)
            };
            let aci = aci
                .filter(|a| !a.is_empty())
                .ok_or_else(|| failed("which account this was isn't recorded."))?;
            Relinking {
                config_dir: config_dir.clone(),
                aci,
                from_daemon,
            }
        };
        let staging = config_dir.join(STAGING);
        std::fs::create_dir_all(&staging).map_err(failed)?;
        config::secure_dir(&staging)?;
        // In place for signal-cli: its contacts and verification marks stay. Never for a daemon's old copy.
        if !relinking.from_daemon {
            let (from, to) = (config_dir.join("data"), staging.join("data"));
            blocking(move || copy_tree(&from, &to).map_err(failed)).await?;
        }
        let options = ProcessOptions {
            program: program.path.clone(),
            fallback: None,
            args: config::spawn_args(&staging, None),
            envs: config::spawn_env(std::env::var_os("MALLOC_ARENA_MAX").as_deref()),
            current_dir: Some(staging),
            backoff: self.timeouts.backoff.clone(),
            grace: self.timeouts.grace,
        };
        let process = Arc::new(RpcProcess::start(
            options,
            Arc::new(|_, _| {}),
            Arc::new(|_: &ProcessState| {}),
        ));
        *self.relinking.lock().expect("relinking lock") = Some(relinking);
        let up = async {
            process.wait_running(self.timeouts.start).await?;
            process
                .request_first("version", None, self.timeouts.first_answer)
                .await
        }
        .await;
        match up {
            Ok(reply) => {
                let version = reply
                    .pointer("/result/version")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                // A config nothing asks for, so no connect ever takes this child for its own.
                let config = ConnectConfig::Spawn {
                    binary_path: Some(STAGING.into()),
                    account: None,
                };
                *active = Some(Active::Child {
                    config,
                    process,
                    binary: program,
                    version,
                });
                Ok(())
            }
            Err(error) => {
                process.shutdown().await;
                self.relinking.lock().expect("relinking lock").take();
                clear_staging(&config_dir);
                Err(error)
            }
        }
    }

    /// After `finishLink`: takes the new link into use if it is the same account, and discards it otherwise.
    pub async fn relink_complete(&self) -> Result<RelinkOutcome, Error> {
        let mut active = self.active.lock().await;
        self.refuse_if_retired()?;
        // Closed before anything of it is read or moved.
        if let Some(old) = active.take() {
            self.stop_active(old).await;
        }
        let relinking = self.relinking.lock().expect("relinking lock").take();
        let Some(relinking) = relinking else {
            return Err(failed("no link is in progress."));
        };
        let config_dir = relinking.config_dir.clone();
        let result = self.install(relinking).await;
        clear_staging(&config_dir);
        result
    }

    async fn install(&self, relinking: Relinking) -> Result<RelinkOutcome, Error> {
        let Relinking {
            config_dir,
            aci,
            from_daemon,
        } = relinking;
        let staging = config_dir.join(STAGING);
        let linked: Vec<String> = signal_cli_accounts(&staging)
            .into_iter()
            .filter(|(_, _, registered)| *registered)
            .map(|(_, aci, _)| aci)
            .collect();
        if linked.is_empty() {
            return Err(failed("signal-cli didn't finish linking."));
        }
        if linked != [aci] {
            return Ok(RelinkOutcome {
                same_account: false,
            });
        }
        let (live, new) = (config_dir.join("data"), staging.join("data"));
        if from_daemon {
            let (old, keep) = (live.clone(), new.join(SET_ASIDE));
            blocking(move || {
                // Each time a new place; earlier ones come along where they are, not nested.
                std::fs::create_dir_all(&keep).map_err(failed)?;
                let earlier = old.join(SET_ASIDE);
                if earlier.is_dir() {
                    copy_tree(&earlier, &keep).map_err(failed)?;
                }
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let into = keep.join(stamp.to_string());
                std::fs::create_dir_all(&into).map_err(failed)?;
                for entry in std::fs::read_dir(&old).map_err(failed)? {
                    let entry = entry.map_err(failed)?;
                    if entry.file_name() == SET_ASIDE {
                        continue;
                    }
                    let target = into.join(entry.file_name());
                    if entry.path().is_dir() {
                        copy_tree(&entry.path(), &target).map_err(failed)?;
                    } else {
                        std::fs::copy(entry.path(), target).map_err(failed)?;
                    }
                }
                Ok(())
            })
            .await?;
        }
        exchange(&live, &new).map_err(failed)?;
        if let Err(error) = self.commit_vault().await {
            // Back to what the vault still holds.
            exchange(&live, &new).map_err(failed)?;
            return Err(error);
        }
        Ok(RelinkOutcome { same_account: true })
    }

    /// Gives up linking again: everything is as it was. A no-op if none is in progress.
    pub async fn relink_cancel(&self) {
        let mut active = self.active.lock().await;
        let relinking = self.relinking.lock().expect("relinking lock").take();
        let Some(relinking) = relinking else { return };
        if let Some(old) = active.take() {
            self.stop_active(old).await;
        }
        clear_staging(&relinking.config_dir);
    }
}
