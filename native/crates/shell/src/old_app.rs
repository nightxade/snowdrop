//! The web app that this one takes over from: where it keeps its things, and the key to them.
//!
//! Everything of it is only read. Its lock is held meanwhile, so that it does not start. Its
//! signal-cli account is not touched: two programs on one account would corrupt it.

use std::fs;
use std::path::{Path, PathBuf};

use crate::aead::Key32;
use crate::app_id::Env;
use crate::error::{Error, ErrorKind};
use crate::keyslots::{self, Locked, Unlocked};
use crate::secrets::{KeyringSlot, KeyringStore, SecretStore};
use crate::storage::UnlockMethod;
use crate::vault::InstanceLock;

/// Its identifier: the data folder, and the service of its keyring entries.
const IDENTIFIER: &str = "local.snowdrop.desktop";
/// Its config folder.
const CONFIG: &str = "snowdrop";

/// The keyring entries of the web app.
pub fn keyring() -> KeyringStore {
    KeyringStore::of_the_old_app(IDENTIFIER)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldApp {
    pub data_dir: PathBuf,
    pub config_dir: Option<PathBuf>,
}

/// Which ways there are to its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ways {
    pub keyring: bool,
    pub recovery: bool,
    pub passphrase: bool,
}

/// While this is there the web app does not start.
#[derive(Debug)]
pub struct Opened {
    /// What its page seals its storage with.
    pub key: Key32,
    _lock: Option<InstanceLock>,
}

/// The plain files of its settings, as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OldConfig {
    pub config: Option<String>,
    pub css: Option<String>,
    /// By file name.
    pub themes: Vec<(String, String)>,
}

impl OldApp {
    /// Where it would be. `None` without a home folder.
    pub fn resolve(env: &Env) -> Option<Self> {
        let data = match &env.xdg_data_home {
            Some(x) if Path::new(x).is_absolute() => PathBuf::from(x),
            _ => PathBuf::from(env.home.as_ref().filter(|h| !h.is_empty())?).join(".local/share"),
        };
        let (xdg, home) = (env.xdg_config_home.clone(), env.home.clone());
        Some(Self {
            data_dir: data.join(IDENTIFIER),
            config_dir: crate::configdir::root_under(CONFIG, xdg, home),
        })
    }

    fn keys(&self) -> Result<Option<Locked>, Error> {
        keyslots::load(&self.data_dir.join("keys.json"))
    }

    /// How it can be opened. `None` where it was never set up.
    pub fn ways(&self) -> Result<Option<Ways>, Error> {
        let keys = self.keys()?;
        Ok(keys.map(|keys| Ways {
            keyring: keys.has_keyring(),
            recovery: keys.has_recovery(),
            passphrase: keys.has_passphrase(),
        }))
    }

    /// Opens it with what the user typed, or with the key in `keyring`. Not while it runs.
    pub fn open<S: SecretStore>(
        &self,
        keyring: &KeyringSlot<S>,
        typed: Option<(UnlockMethod, &str)>,
    ) -> Result<Opened, Error> {
        let lock = InstanceLock::acquire_existing(&self.data_dir)?;
        let keys = self.keys()?.ok_or_else(|| {
            Error::new(ErrorKind::SlotMissing, "The old Snowdrop has no key file.")
        })?;
        let unlocked: Unlocked = match typed {
            None => keys.unlock_keyring(keyring)?,
            Some((UnlockMethod::Recovery, key)) => keys.unlock_recovery(key)?,
            Some((UnlockMethod::Passphrase, passphrase)) => keys.unlock_passphrase(passphrase)?,
        };
        Ok(Opened {
            key: unlocked.webcache_key(),
            _lock: lock,
        })
    }

    /// A file that can't be read, or is too large to be one of them, is left out.
    pub fn config(&self) -> OldConfig {
        let Some(folder) = &self.config_dir else {
            return OldConfig::default();
        };
        let read = |path: PathBuf| {
            let is_small = fs::metadata(&path)
                .is_ok_and(|file| file.is_file() && file.len() <= crate::configdir::MAX_FILE_BYTES);
            is_small.then(|| fs::read_to_string(path).ok())?
        };
        let themes = fs::read_dir(folder.join(crate::configdir::THEMES_DIR));
        let mut themes: Vec<_> = themes
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let relative = format!("{}/{name}", crate::configdir::THEMES_DIR);
                crate::configdir::parse_rel(&relative)?;
                Some((name, read(entry.path())?))
            })
            .collect();
        themes.sort();
        OldConfig {
            config: read(folder.join(crate::configdir::CONFIG_FILE)),
            css: read(folder.join(crate::configdir::CSS_FILE)),
            themes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::FakeStore;
    use std::ffi::OsString;

    /// The key file that the storage in there was made for.
    fn golden() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../moving/tests/golden")
    }

    fn old() -> (tempfile::TempDir, OldApp) {
        let home = tempfile::tempdir().unwrap();
        let env = Env {
            home: Some(OsString::from(home.path())),
            ..Env::default()
        };
        let old = OldApp::resolve(&env).unwrap();
        fs::create_dir_all(&old.data_dir).unwrap();
        (home, old)
    }

    fn with_keys() -> (tempfile::TempDir, OldApp, String, String) {
        let (home, old) = old();
        fs::copy(
            golden().join("old/keys.json"),
            old.data_dir.join("keys.json"),
        )
        .unwrap();
        let typed = fs::read_to_string(golden().join("keys.txt")).unwrap();
        let (passphrase, recovery) = typed.trim_end().split_once('\n').unwrap();
        (home, old, passphrase.to_owned(), recovery.to_owned())
    }

    fn no_keyring() -> KeyringSlot<FakeStore> {
        KeyringSlot::new(FakeStore::new())
    }

    /// `src-tauri/tauri.conf.json`, `configdir.rs`
    #[test]
    fn it_is_where_the_web_app_keeps_its_things() {
        let env = Env {
            home: Some("/home/u".into()),
            ..Env::default()
        };
        let old = OldApp::resolve(&env).unwrap();
        let data = Path::new("/home/u/.local/share/local.snowdrop.desktop");
        assert_eq!(old.data_dir, data);
        let config = Path::new("/home/u/.config/snowdrop");
        assert_eq!(old.config_dir.as_deref(), Some(config));
        let env = Env {
            xdg_data_home: Some("/x/data".into()),
            xdg_config_home: Some("/x/cfg".into()),
            ..env
        };
        let old = OldApp::resolve(&env).unwrap();
        assert_eq!(old.data_dir, Path::new("/x/data/local.snowdrop.desktop"));
        assert_eq!(
            old.config_dir.as_deref(),
            Some(Path::new("/x/cfg/snowdrop"))
        );
        assert_eq!(OldApp::resolve(&Env::default()), None);
    }

    #[test]
    fn where_it_never_was_there_is_no_way_in() {
        let (_home, old) = old();
        assert_eq!(old.ways().unwrap(), None);
        assert_eq!(old.config(), OldConfig::default());
        let refused = old.open(&no_keyring(), None).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::SlotMissing);
    }

    #[test]
    fn a_passphrase_and_a_recovery_key_give_the_key_of_its_page() {
        let (_home, old, passphrase, recovery) = with_keys();
        let ways = old.ways().unwrap().unwrap();
        assert!(ways.passphrase && ways.recovery && !ways.keyring);
        let counted: Vec<u8> = (1..=32).collect();
        let own = Key32::from_slice(&counted).unwrap();
        let page = crate::aead::hkdf_subkey(&own, "snowdrop/webcache/v1");
        for typed in [
            (UnlockMethod::Passphrase, &*passphrase),
            (UnlockMethod::Recovery, &*recovery),
        ] {
            let opened = old.open(&no_keyring(), Some(typed)).unwrap();
            assert_eq!(opened.key.as_bytes(), page.as_bytes());
        }
        let wrong = Some((UnlockMethod::Passphrase, "something else"));
        let refused = old.open(&no_keyring(), wrong).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::AuthFailed);
    }

    #[test]
    fn its_keyring_opens_it_and_nothing_there_changes() {
        let (_home, old) = old();
        let keyring = no_keyring();
        let keys = old.data_dir.join("keys.json");
        let own = keyslots::init_with_keyring(&keys, &keyring).unwrap();
        let before = fs::read(&keys).unwrap();
        let opened = old.open(&keyring, None).unwrap();
        assert_eq!(opened.key.as_bytes(), own.webcache_key().as_bytes());
        assert_eq!(fs::read(&keys).unwrap(), before);
        assert_eq!(fs::read_dir(&old.data_dir).unwrap().count(), 1);
        let refused = old.open(&no_keyring(), None).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::KeyringSecretMissing);
    }

    #[test]
    fn it_is_not_opened_while_it_runs_and_does_not_start_meanwhile() {
        let (_home, old, passphrase, _) = with_keys();
        let typed = Some((UnlockMethod::Passphrase, &*passphrase));
        let runs = InstanceLock::acquire(&old.data_dir).unwrap();
        let refused = old.open(&no_keyring(), typed).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::AlreadyRunning);
        drop(runs);
        let opened = old.open(&no_keyring(), typed).unwrap();
        assert!(InstanceLock::acquire(&old.data_dir).is_err());
        drop(opened);
        assert!(InstanceLock::acquire(&old.data_dir).is_ok());
    }

    #[test]
    fn its_plain_settings_are_read_as_they_are() {
        let (_home, old) = old();
        let config = old.config_dir.clone().unwrap();
        fs::create_dir_all(config.join("themes")).unwrap();
        fs::write(config.join("config.json"), "{\"a\": 1}\n").unwrap();
        fs::write(config.join("custom.css"), "a {}").unwrap();
        fs::write(config.join("themes/night.json"), "{}").unwrap();
        fs::write(config.join("themes/notes.txt"), "no theme").unwrap();
        let found = old.config();
        assert_eq!(found.config.as_deref(), Some("{\"a\": 1}\n"));
        assert_eq!(found.css.as_deref(), Some("a {}"));
        assert_eq!(found.themes, [("night.json".to_owned(), "{}".to_owned())]);
    }
}
