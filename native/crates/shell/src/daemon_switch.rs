//! Which program runs on the signal-cli directory: signal-cli, or snowdrop-daemon once the account was imported into
//! it (docs/agents/DESKTOP.md, "snowdrop-daemon"). Off unless someone started Snowdrop with `--switch-to-daemon`.
//!
//! The rule is the daemon's own (its `sd-link` accounts list): an account in `data/daemon/accounts.json` counts,
//! except one whose import did not finish, which signal-cli's `data/accounts.json` still lists.

use crate::error::{Error, ErrorKind};
use crate::redact::redact;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What Snowdrop was started to do, once, before the backend first starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// `--switch-to-daemon`
    ToDaemon,
    /// `--switch-back`
    Back,
}

impl Switch {
    pub fn from_args<S: AsRef<str>>(args: &[S]) -> Option<Self> {
        args.iter().find_map(|a| match a.as_ref() {
            "--switch-to-daemon" => Some(Self::ToDaemon),
            "--switch-back" => Some(Self::Back),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    SignalCli,
    Daemon,
}

/// Where the daemon is expected. Nothing puts it there; a person does.
pub fn daemon_binary(app_data_dir: &Path) -> PathBuf {
    app_data_dir
        .join("bin")
        .join("snowdrop-daemon")
        .join("snowdrop-daemon")
}

const IMPORT_TIMEOUT: Duration = Duration::from_secs(120);

fn read_json(path: &Path) -> Result<Option<Value>, Error> {
    let unreadable = |why: String| {
        Error::new(
            ErrorKind::Internal,
            format!("Couldn't read {}: {why}", path.display()),
        )
    };
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| unreadable("not JSON".into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(unreadable(e.to_string())),
    }
}

fn has_store(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|all| {
        all.flatten()
            .any(|e| e.path().extension().is_some_and(|x| x == "db"))
    })
}

/// Fails rather than guesses: the wrong answer runs signal-cli on an account the daemon has taken further.
pub fn backend(config_dir: &Path) -> Result<Backend, Error> {
    let data = config_dir.join("data");
    let list = read_json(&data.join("daemon").join("accounts.json"))?;
    let signal_cli = read_json(&data.join("accounts.json"))?;
    let accounts = match &list {
        Some(list) => list["accounts"]
            .as_array()
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Internal,
                    "snowdrop-daemon's account list isn't as expected.",
                )
            })?
            .as_slice(),
        None => &[],
    };
    if accounts.is_empty() {
        let held = signal_cli
            .as_ref()
            .and_then(|l| l["accounts"].as_array())
            .is_some_and(|all| !all.is_empty());
        // Not an unfinished import, during which signal-cli still lists the account: maybe the only copy there is.
        if !held && has_store(&data.join("daemon")) {
            return Err(Error::new(
                ErrorKind::Internal,
                "snowdrop-daemon's account list is missing, but its account isn't. Nothing was started or changed.",
            ));
        }
        return Ok(Backend::SignalCli);
    }
    let listed = |path: &str| {
        signal_cli
            .as_ref()
            .and_then(|l| l["accounts"].as_array())
            .is_some_and(|all| all.iter().any(|a| a["path"].as_str() == Some(path)))
    };
    let counts = accounts
        .iter()
        .any(|a| !a["importedFrom"].as_str().is_some_and(listed));
    Ok(if counts {
        Backend::Daemon
    } else {
        Backend::SignalCli
    })
}

/// Before signal-cli runs: removes what an unfinished import left, which would count as soon as signal-cli dropped
/// the account from its list. Only call it when [`backend`] says signal-cli.
pub fn clear_leftovers(config_dir: &Path) -> Result<(), Error> {
    for name in ["daemon", "signal-cli-before-daemon"] {
        let dir = config_dir.join("data").join(name);
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => log::info!(
                "removed what an unfinished import left in {}",
                dir.display()
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(Error::new(
                    ErrorKind::Internal,
                    format!("Couldn't remove {}: {e}", dir.display()),
                ));
            }
        }
    }
    Ok(())
}

/// `snowdrop-daemon --config <dir> [-a <account>] import [--undo]`.
pub async fn run_import(
    program: &Path,
    config_dir: &Path,
    account: Option<&str>,
    undo: bool,
) -> Result<(), Error> {
    let failed = |why: String| Error::new(ErrorKind::Internal, why);
    if !program.is_file() {
        return Err(failed(format!(
            "snowdrop-daemon isn't at {}.",
            program.display()
        )));
    }
    let mut command = tokio::process::Command::new(program);
    command.arg("--config").arg(config_dir);
    if let Some(account) = account {
        command.arg("-a").arg(account);
    }
    command.arg("import");
    if undo {
        command.arg("--undo");
    }
    command
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(IMPORT_TIMEOUT, command.output())
        .await
        .map_err(|_| failed("snowdrop-daemon didn't finish the import in time.".into()))?
        .map_err(|e| failed(format!("Couldn't run {}: {e}", program.display())))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let why = stderr
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("snowdrop-daemon: "))
        .unwrap_or("it failed without saying why");
    Err(failed(redact(&why.chars().take(300).collect::<String>())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_options_are_read_from_the_arguments() {
        assert_eq!(
            Switch::from_args(&["snowdrop", "--switch-to-daemon"]),
            Some(Switch::ToDaemon)
        );
        assert_eq!(
            Switch::from_args(&["snowdrop", "--switch-back"]),
            Some(Switch::Back)
        );
        assert_eq!(Switch::from_args(&["snowdrop", "--safe-mode"]), None);
    }
}
