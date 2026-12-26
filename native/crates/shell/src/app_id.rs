//! Which app this is, and every place on the computer that follows from it.
//!
//! Two apps on one signal-cli folder would corrupt it, and two on one vault or
//! keyring entry would be worse. So nothing here has a built-in name: the data,
//! config and runtime folders, the lock, the log and the keyring service all
//! come from one [`AppId`] passed in. There is no fallback to another name.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::error::{Error, ErrorKind};

/// Names the Tauri app uses (identifier and keyring service; config and runtime
/// folder). An [`AppId`] can't be either.
const TAKEN: [&str; 2] = ["local.snowdrop.desktop", "snowdrop"];

/// The name everything of one app is kept under: a single, plain folder name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppId(String);

impl AppId {
    /// The native app, until it takes over from the Tauri one.
    pub const NATIVE: &'static str = "snowdrop-native";

    /// [`AppId::NATIVE`].
    pub fn native() -> Self {
        Self(Self::NATIVE.to_owned())
    }

    /// Another profile (tests, a second copy). Refused: anything that isn't one
    /// plain folder name, and the Tauri app's own names.
    pub fn new(id: &str) -> Result<Self, Error> {
        let plain = !id.is_empty()
            && id.len() <= 64
            && !id.starts_with('.')
            && id.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
            });
        if !plain || TAKEN.contains(&id) {
            return Err(Error::new(
                ErrorKind::Config,
                format!("{id:?} can't be used as an app id."),
            ));
        }
        Ok(Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The service the keyring entries are stored under.
    pub fn keyring_service(&self) -> &str {
        &self.0
    }

    /// The variable that points signal-cli at a folder of the user's choosing
    /// (`SNOWDROP_NATIVE_SIGNAL_CLI_DATA`). Derived from the id, so a value set
    /// for the Tauri app (`SNOWDROP_SIGNAL_CLI_DATA`) never reaches this one.
    pub fn signal_cli_data_env(&self) -> String {
        format!(
            "{}_SIGNAL_CLI_DATA",
            self.0.to_ascii_uppercase().replace(['.', '-'], "_")
        )
    }
}

/// The environment the folders are found in, passed in so tests never depend on
/// the real one.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub home: Option<OsString>,
    pub xdg_data_home: Option<OsString>,
    pub xdg_config_home: Option<OsString>,
    /// The value of [`AppId::signal_cli_data_env`].
    pub signal_cli_data: Option<OsString>,
}

impl Env {
    /// The process environment.
    pub fn current(app: &AppId) -> Self {
        Self {
            home: std::env::var_os("HOME"),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME"),
            signal_cli_data: std::env::var_os(app.signal_cli_data_env()),
        }
    }
}

/// The folders of one app. The RAM-backed ones are resolved apart, because they
/// are checked and created: [`crate::vault::resolve_runtime_dir`] and
/// [`crate::vault::resolve_outgoing_dir`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    /// `keys.json`, the vault, `snowdrop.lock`, the downloaded signal-cli.
    pub data_dir: PathBuf,
    /// The plain config tier (`configdir.rs`).
    pub config_dir: Option<PathBuf>,
    pub log_file: PathBuf,
    /// Where signal-cli keeps its data when the vault is off.
    pub signal_cli_data_dir: PathBuf,
    /// The user pointed signal-cli elsewhere, so the vault is off.
    pub signal_cli_data_overridden: bool,
}

impl AppDirs {
    /// `None` when there is no data folder to be had (no absolute
    /// `XDG_DATA_HOME` and no `HOME`): the app can't run then.
    pub fn resolve(app: &AppId, env: &Env) -> Option<Self> {
        let data_base = match &env.xdg_data_home {
            Some(x) if Path::new(x).is_absolute() => PathBuf::from(x),
            _ => PathBuf::from(env.home.as_ref().filter(|h| !h.is_empty())?).join(".local/share"),
        };
        let data_dir = data_base.join(app.as_str());
        let overridden = env.signal_cli_data.clone().map(PathBuf::from);
        Some(Self {
            config_dir: crate::configdir::config_root_from(
                app,
                env.xdg_config_home.clone(),
                env.home.clone(),
            ),
            log_file: data_dir.join("logs").join("snowdrop.log"),
            signal_cli_data_overridden: overridden.is_some(),
            signal_cli_data_dir: overridden.unwrap_or_else(|| data_dir.join("signal-cli")),
            data_dir,
        })
    }

    /// What the service needs to know about them.
    pub fn service_paths(&self) -> crate::service::Paths {
        crate::service::Paths {
            app_data_dir: self.data_dir.clone(),
            data_dir: self.signal_cli_data_dir.clone(),
            bundled: crate::config::bundled_sidecar(),
        }
    }

    /// What storage needs to know about them.
    pub fn storage_paths(&self) -> crate::storage::StoragePaths {
        let paths = crate::storage::StoragePaths::new(
            self.data_dir.clone(),
            Some(self.log_file.clone()),
            self.signal_cli_data_overridden,
        );
        match &self.config_dir {
            Some(config) => paths.with_config_dir(config.clone()),
            None => paths,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env {
            home: Some("/home/u".into()),
            ..Env::default()
        }
    }

    /// Every path the native default leads to, and what the Tauri app uses in
    /// the same place (`src-tauri/tauri.conf.json`, `configdir.rs`, `vault/runtime.rs`).
    #[test]
    fn no_path_of_the_native_default_is_one_of_the_tauri_apps() {
        let app = AppId::native();
        let dirs = AppDirs::resolve(&app, &env()).unwrap();
        let tauri_data = Path::new("/home/u/.local/share/local.snowdrop.desktop");
        let tauri_config = Path::new("/home/u/.config/snowdrop");
        let tauri_runtime = Path::new("/run/user/1000/snowdrop");
        let runtime = Path::new("/run/user/1000").join(app.as_str());

        let ours = [
            dirs.data_dir.clone(),
            dirs.config_dir.clone().unwrap(),
            dirs.log_file.clone(),
            dirs.signal_cli_data_dir.clone(),
            dirs.data_dir.join("snowdrop.lock"),
            runtime.join("signal-cli"),
            runtime.join("outgoing"),
        ];
        for path in &ours {
            for theirs in [tauri_data, tauri_config, tauri_runtime] {
                assert!(
                    !path.starts_with(theirs) && !theirs.starts_with(path),
                    "{} and {}",
                    path.display(),
                    theirs.display()
                );
            }
        }
        assert_ne!(app.keyring_service(), "local.snowdrop.desktop");
        assert_ne!(app.signal_cli_data_env(), "SNOWDROP_SIGNAL_CLI_DATA");
    }

    #[test]
    fn everything_is_named_after_the_app_id() {
        let dirs = AppDirs::resolve(&AppId::native(), &env()).unwrap();
        assert_eq!(
            dirs.data_dir,
            Path::new("/home/u/.local/share/snowdrop-native")
        );
        assert_eq!(
            dirs.config_dir.as_deref(),
            Some(Path::new("/home/u/.config/snowdrop-native"))
        );
        assert_eq!(dirs.log_file, dirs.data_dir.join("logs/snowdrop.log"));
        assert_eq!(dirs.signal_cli_data_dir, dirs.data_dir.join("signal-cli"));
        assert!(!dirs.signal_cli_data_overridden);
        assert_eq!(
            AppId::native().signal_cli_data_env(),
            "SNOWDROP_NATIVE_SIGNAL_CLI_DATA"
        );
    }

    #[test]
    fn xdg_folders_and_the_data_override_are_honoured() {
        let env = Env {
            home: Some("/home/u".into()),
            xdg_data_home: Some("/x/data".into()),
            xdg_config_home: Some("/x/cfg".into()),
            signal_cli_data: Some("/x/cli".into()),
        };
        let dirs = AppDirs::resolve(&AppId::native(), &env).unwrap();
        assert_eq!(dirs.data_dir, Path::new("/x/data/snowdrop-native"));
        assert_eq!(
            dirs.config_dir.as_deref(),
            Some(Path::new("/x/cfg/snowdrop-native"))
        );
        assert_eq!(dirs.signal_cli_data_dir, Path::new("/x/cli"));
        assert!(dirs.signal_cli_data_overridden);
    }

    #[test]
    fn without_a_home_there_is_no_folder() {
        assert_eq!(AppDirs::resolve(&AppId::native(), &Env::default()), None);
        let relative = Env {
            xdg_data_home: Some("rel".into()),
            ..Env::default()
        };
        assert_eq!(AppDirs::resolve(&AppId::native(), &relative), None);
    }

    #[test]
    fn an_app_id_is_a_plain_name_and_never_the_tauri_apps() {
        assert_eq!(
            AppId::new("snowdrop-native-test").unwrap().as_str(),
            "snowdrop-native-test"
        );
        for bad in [
            "",
            ".",
            "..",
            ".hidden",
            "a/b",
            "../snowdrop",
            "A",
            "a b",
            "snowdrop",
            "local.snowdrop.desktop",
        ] {
            assert!(AppId::new(bad).is_err(), "{bad:?}");
        }
    }
}
