//! The plain, watched config tier (docs/agents/ENCRYPTION.md, "Two tiers").
//!
//! Everything in Snowdrop's settings that cannot name or reveal a person, a
//! conversation or a message lives in plain files under
//! `$XDG_CONFIG_HOME/snowdrop/` (fallback `~/.config/snowdrop/`), so other
//! tools (a dotfiles repo, `HyDE`'s wallbash) can set Snowdrop's look:
//!
//! - `config.json`: the config-tier settings;
//! - `themes/*.json`: custom themes in the import format;
//! - `custom.css`: custom CSS.
//!
//! This module only reads, writes atomically and watches. It never interprets
//! a setting: the window validates and applies (themes through the theme
//! import validation, CSS through the sanitiser). It does check that
//! `config.json` and theme files are JSON objects, because a file that fails
//! that keeps its last good text and reports the error instead.
//!
//! Everything read here is untrusted input.

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::app_id::AppId;
use crate::error::{Error, ErrorKind};

pub const CONFIG_FILE: &str = "config.json";
pub const CSS_FILE: &str = "custom.css";
pub const THEMES_DIR: &str = "themes";
/// The most a single config file may hold; a bigger one is refused like a bad one.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// How long the watcher waits for events to go quiet before it rescans (Vencord uses about 50 ms).
pub const DEBOUNCE: Duration = Duration::from_millis(75);
/// One file as the window sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    /// What to use: the file's text, or, while the file is bad, the last good text.
    pub text: Option<String>,
    /// What is on disk right now: the `base` a write must still find there.
    pub raw: Option<String>,
    /// Why the file is bad (named for the window to show), if it is.
    pub error: Option<String>,
}

/// Every config file at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSnapshot {
    pub config: FileEntry,
    pub css: FileEntry,
    /// Theme files by file name (`wallbash.json`).
    pub themes: BTreeMap<String, FileEntry>,
}

/// The result of a write or a remove.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum WriteOutcome {
    Written,
    /// The file changed on disk since the window read it; nothing was written.
    /// `current` is what is there now.
    Conflict {
        current: FileEntry,
    },
}

/// Which file a relative name points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rel {
    Config,
    Css,
    Theme(String),
}

/// `$XDG_CONFIG_HOME/<app id>`, falling back to `~/.config/<app id>`. A relative
/// `XDG_CONFIG_HOME` is ignored, as the XDG spec says.
pub fn config_root_from(
    app: &AppId,
    xdg: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    root_under(app.as_str(), xdg, home)
}

pub(crate) fn root_under(
    folder: &str,
    xdg: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    let base = match xdg {
        Some(x) if Path::new(&x).is_absolute() => PathBuf::from(x),
        _ => PathBuf::from(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join(folder))
}

/// Which file `rel` names, or `None` for anything outside the three kinds of file
/// (no separators, no dots to climb out, no other extension).
pub fn parse_rel(rel: &str) -> Option<Rel> {
    match rel {
        CONFIG_FILE => Some(Rel::Config),
        CSS_FILE => Some(Rel::Css),
        _ => {
            let name = rel.strip_prefix("themes/")?;
            theme_name_ok(name).then(|| Rel::Theme(name.to_string()))
        }
    }
}

/// `<letters, digits, . _ -> .json`, starting with a letter or digit, with no `..`.
fn theme_name_ok(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json") else {
        return false;
    };
    name.len() <= 80
        && !stem.is_empty()
        && !name.contains("..")
        && stem.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn path_of(root: &Path, rel: &Rel) -> PathBuf {
    match rel {
        Rel::Config => root.join(CONFIG_FILE),
        Rel::Css => root.join(CSS_FILE),
        Rel::Theme(name) => root.join(THEMES_DIR).join(name),
    }
}

/// The last link of a chain of symlinks starting at `path` (or `path` itself if it is none).
fn resolve_link(path: &Path) -> io::Result<PathBuf> {
    let mut p = path.to_path_buf();
    for _ in 0..40 {
        match fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => {
                let target = fs::read_link(&p)?;
                p = if target.is_absolute() {
                    target
                } else {
                    p.parent().unwrap_or_else(|| Path::new("")).join(target)
                };
            }
            _ => return Ok(p),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "too many levels of symbolic links",
    ))
}

/// Writes `bytes` to `path` atomically (a temp file in the same directory, then a rename).
/// If `path` is a symlink the temp file goes next to its target and the rename replaces the
/// target, so the link stays a link; a symlinked directory is written through.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = resolve_link(path)?;
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)?;
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{}.snowdrop-{}-{n}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let existing = fs::metadata(&target).ok().map(|m| m.permissions());
    let result = (|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        match existing {
            Some(perms) => fs::set_permissions(&tmp, perms)?,
            None => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    // Not secret (that is the point of the tier), but not world-writable either.
                    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644))?;
                }
            }
        }
        fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else if let Ok(dir) = fs::File::open(&parent) {
        // Best effort: makes the rename itself durable.
        let _ = dir.sync_all();
    }
    result
}

/// `Ok(None)` when the file does not exist; `Err` with a sentence for the user when it cannot
/// be used (not a regular file, too big, not UTF-8, unreadable).
fn read_file(path: &Path) -> Result<Option<String>, String> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("could not be read: {e}")),
    };
    if !meta.is_file() {
        return Err("is not a regular file".to_string());
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("is larger than {} KiB", MAX_FILE_BYTES / 1024));
    }
    let bytes = fs::read(path).map_err(|e| format!("could not be read: {e}"))?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| "is not valid UTF-8".to_string())
}

fn validate_object(text: &str) -> Result<(), String> {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Object(_)) => Ok(()),
        Ok(_) => Err("is not a JSON object".to_string()),
        Err(e) => Err(format!("is not valid JSON: {e}")),
    }
}

/// One file's entry; `None` when it does not exist.
fn build_entry(path: &Path, json: bool, prev: &FileEntry) -> Option<FileEntry> {
    match read_file(path) {
        Ok(None) => None,
        Ok(Some(text)) => match if json { validate_object(&text) } else { Ok(()) } {
            Ok(()) => Some(FileEntry {
                text: Some(text.clone()),
                raw: Some(text),
                error: None,
            }),
            Err(error) => Some(FileEntry {
                text: prev.text.clone(),
                raw: Some(text),
                error: Some(error),
            }),
        },
        Err(error) => Some(FileEntry {
            text: prev.text.clone(),
            raw: None,
            error: Some(error),
        }),
    }
}

/// Reads every config file under `root`. `prev` supplies the last good text of a file that is
/// bad now.
pub fn scan(root: &Path, prev: &ConfigSnapshot) -> ConfigSnapshot {
    let config = build_entry(&root.join(CONFIG_FILE), true, &prev.config).unwrap_or_default();
    let css = build_entry(&root.join(CSS_FILE), false, &prev.css).unwrap_or_default();
    let mut themes = BTreeMap::new();
    if let Ok(dir) = fs::read_dir(root.join(THEMES_DIR)) {
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !theme_name_ok(&name) {
                continue;
            }
            let before = prev.themes.get(&name).cloned().unwrap_or_default();
            if let Some(e) = build_entry(&entry.path(), true, &before) {
                themes.insert(name, e);
            }
        }
    }
    ConfigSnapshot {
        config,
        css,
        themes,
    }
}

fn fail(failures: &mut Vec<String>, path: &Path, e: &io::Error) {
    failures.push(format!("{}: {e}", path.display()));
}

/// Unlinks a file or a symlink (to a file or to a directory), never following it.
fn unlink(path: &Path, failures: &mut Vec<String>) {
    if let Err(e) = fs::remove_file(path).or_else(|e| {
        // A directory symlink is removed with `remove_dir` on Windows.
        if fs::symlink_metadata(path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            fs::remove_dir(path)
        } else {
            Err(e)
        }
    }) && e.kind() != io::ErrorKind::NotFound
    {
        fail(failures, path, &e);
    }
}

fn erase_dir(dir: &Path, failures: &mut Vec<String>) {
    match fs::read_dir(dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = entry.path();
                match fs::symlink_metadata(&path) {
                    Ok(m) if m.is_dir() => erase_dir(&path, failures),
                    // A symlink (to anything) or a file: only this entry goes.
                    _ => unlink(&path, failures),
                }
            }
        }
        Err(e) => fail(failures, dir, &e),
    }
    if let Err(e) = fs::remove_dir(dir)
        && e.kind() != io::ErrorKind::NotFound
    {
        fail(failures, dir, &e);
    }
}

/// Deletes `root` (Erase all local data). A symlinked `root`, or a symlinked file inside it, is
/// unlinked and never followed, so what a dotfiles repo holds survives. Returns what could not
/// be removed.
pub fn erase_config_dir(root: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    match fs::symlink_metadata(root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => fail(&mut failures, root, &e),
        Ok(m) if m.is_dir() => erase_dir(root, &mut failures),
        Ok(_) => unlink(root, &mut failures),
    }
    failures
}

struct State {
    root: PathBuf,
    last: ConfigSnapshot,
}

/// The config files of one run: reads, guarded writes and the watcher.
pub struct ConfigService {
    state: Arc<Mutex<State>>,
    stopped: Arc<AtomicBool>,
    wake: mpsc::Sender<()>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

pub type Emit = Arc<dyn Fn(ConfigSnapshot) + Send + Sync>;

impl ConfigService {
    /// Reads the files once, then watches them; `emit` gets the whole snapshot whenever a
    /// rescan (after `debounce` of quiet) finds a change the window has not caused itself.
    pub fn start(root: PathBuf, debounce: Duration, emit: Emit) -> Result<Self, Error> {
        // Best effort: a missing or read-only folder just means nothing to watch yet.
        let _ = fs::create_dir_all(root.join(THEMES_DIR));
        let state = Arc::new(Mutex::new(State {
            last: scan(&root, &ConfigSnapshot::default()),
            root: root.clone(),
        }));
        let stopped = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<()>();
        let events = tx.clone();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if res.is_ok() {
                let _ = events.send(());
            }
        })
        .map_err(|e| Error::new(ErrorKind::Internal, format!("config watcher: {e}")))?;
        let mut watched = BTreeSet::new();
        sync_watches(&mut watcher, &mut watched, &root);
        let thread = {
            let state = state.clone();
            let stopped = stopped.clone();
            std::thread::Builder::new()
                .name("config-watch".into())
                .spawn(move || watch_loop(rx, watcher, watched, state, stopped, debounce, emit))
                .map_err(|e| {
                    Error::new(ErrorKind::Internal, format!("config watcher thread: {e}"))
                })?
        };
        Ok(Self {
            state,
            stopped,
            wake: tx,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub fn root(&self) -> PathBuf {
        self.state.lock().expect("config state").root.clone()
    }

    /// A fresh read of every file (also what the watcher compares against, so what the window
    /// reads here is never emitted again).
    pub fn read(&self) -> ConfigSnapshot {
        let mut st = self.state.lock().expect("config state");
        let next = scan(&st.root, &st.last);
        st.last = next.clone();
        next
    }

    /// Writes `text` to `rel` unless the file no longer holds `base` (what the window last read;
    /// `None` = it did not exist).
    pub fn write(&self, rel: &str, text: &str, base: Option<&str>) -> Result<WriteOutcome, Error> {
        let rel = parse_rel(rel)
            .ok_or_else(|| Error::new(ErrorKind::Config, "That is not a Snowdrop config file."))?;
        if text.len() as u64 > MAX_FILE_BYTES {
            return Err(Error::new(ErrorKind::Config, "The file is too large."));
        }
        if rel != Rel::Css {
            validate_object(text)
                .map_err(|m| Error::new(ErrorKind::Config, format!("The file {m}.")))?;
        }
        let mut st = self.state.lock().expect("config state");
        let path = path_of(&st.root, &rel);
        if let Some(conflict) = conflict(&mut st, &rel, &path, base) {
            return Ok(conflict);
        }
        atomic_write(&path, text.as_bytes())
            .map_err(|e| Error::new(ErrorKind::Internal, format!("{}: {e}", path.display())))?;
        let entry = FileEntry {
            text: Some(text.to_string()),
            raw: Some(text.to_string()),
            error: None,
        };
        set_entry(&mut st.last, &rel, Some(entry));
        Ok(WriteOutcome::Written)
    }

    /// Removes `rel` (a symlink is unlinked, never followed), under the same `base` guard.
    pub fn remove(&self, rel: &str, base: Option<&str>) -> Result<WriteOutcome, Error> {
        let rel = parse_rel(rel)
            .ok_or_else(|| Error::new(ErrorKind::Config, "That is not a Snowdrop config file."))?;
        let mut st = self.state.lock().expect("config state");
        let path = path_of(&st.root, &rel);
        if let Some(conflict) = conflict(&mut st, &rel, &path, base) {
            return Ok(conflict);
        }
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(Error::new(
                    ErrorKind::Internal,
                    format!("{}: {e}", path.display()),
                ));
            }
        }
        set_entry(&mut st.last, &rel, None);
        Ok(WriteOutcome::Written)
    }

    /// Stops the watcher and waits for its thread. Final; safe to call twice.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = self.wake.send(());
        if let Some(thread) = self.thread.lock().expect("config thread").take() {
            let _ = thread.join();
        }
    }
}

/// `Some(Conflict)` when the file on disk is not `base` any more (and brings `last` up to date,
/// so the watcher does not emit what the conflict reply already carries).
fn conflict(st: &mut State, rel: &Rel, path: &Path, base: Option<&str>) -> Option<WriteOutcome> {
    let on_disk = read_file(path).unwrap_or(None);
    if on_disk.as_deref() == base {
        return None;
    }
    st.last = scan(&st.root, &st.last);
    let current = match rel {
        Rel::Config => st.last.config.clone(),
        Rel::Css => st.last.css.clone(),
        Rel::Theme(name) => st.last.themes.get(name).cloned().unwrap_or_default(),
    };
    Some(WriteOutcome::Conflict { current })
}

fn set_entry(snap: &mut ConfigSnapshot, rel: &Rel, entry: Option<FileEntry>) {
    match rel {
        Rel::Config => snap.config = entry.unwrap_or_default(),
        Rel::Css => snap.css = entry.unwrap_or_default(),
        Rel::Theme(name) => match entry {
            Some(e) => {
                snap.themes.insert(name.clone(), e);
            }
            None => {
                snap.themes.remove(name);
            }
        },
    }
}

/// The directories to watch: the folder, its `themes/`, and, for a file that is a symlink, the
/// folder of its target (an edit in a dotfiles repo changes the target's folder, not ours).
fn watch_dirs(root: &Path) -> BTreeSet<PathBuf> {
    let mut dirs = BTreeSet::new();
    dirs.insert(root.to_path_buf());
    let themes = root.join(THEMES_DIR);
    if themes.is_dir() {
        dirs.insert(themes.clone());
    }
    let mut files = vec![root.join(CONFIG_FILE), root.join(CSS_FILE)];
    if let Ok(entries) = fs::read_dir(&themes) {
        files.extend(entries.flatten().map(|e| e.path()));
    }
    for file in files {
        let is_link = fs::symlink_metadata(&file)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if !is_link {
            continue;
        }
        if let Some(parent) = resolve_link(&file)
            .ok()
            .and_then(|t| t.parent().map(Path::to_path_buf))
            && parent.is_dir()
        {
            dirs.insert(parent);
        }
    }
    dirs.retain(|d| d.is_dir());
    dirs
}

fn sync_watches(watcher: &mut RecommendedWatcher, watched: &mut BTreeSet<PathBuf>, root: &Path) {
    let wanted = watch_dirs(root);
    for gone in watched.difference(&wanted).cloned().collect::<Vec<_>>() {
        let _ = watcher.unwatch(&gone);
        watched.remove(&gone);
    }
    // A folder that was deleted and made again needs a fresh watch.
    watched.retain(|d| d.is_dir());
    for dir in wanted {
        if !watched.contains(&dir) && watcher.watch(&dir, RecursiveMode::NonRecursive).is_ok() {
            watched.insert(dir);
        }
    }
}

fn watch_loop(
    rx: mpsc::Receiver<()>,
    mut watcher: RecommendedWatcher,
    mut watched: BTreeSet<PathBuf>,
    state: Arc<Mutex<State>>,
    stopped: Arc<AtomicBool>,
    debounce: Duration,
    emit: Emit,
) {
    while rx.recv().is_ok() {
        // Wait for the events to go quiet, so a burst (an editor's write, rename and chmod)
        // is one rescan.
        loop {
            match rx.recv_timeout(debounce) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        let changed = {
            let mut st = state.lock().expect("config state");
            let next = scan(&st.root, &st.last);
            if next == st.last {
                None
            } else {
                st.last = next.clone();
                Some(next)
            }
        };
        let root = state.lock().expect("config state").root.clone();
        sync_watches(&mut watcher, &mut watched, &root);
        if let Some(snapshot) = changed
            && !stopped.load(Ordering::SeqCst)
        {
            emit(snapshot);
        }
    }
}

impl Drop for ConfigService {
    fn drop(&mut self) {
        self.stop();
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
mod tests {
    use super::*;

    // The rules of the lookup under one folder name; which name is `app_id.rs`'s business.
    fn config_root_from(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
        root_under("snowdrop", xdg, home)
    }
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    fn td() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    // ── paths ──────────────────────────────────────────────────────────────

    #[test]
    fn root_uses_xdg_config_home() {
        let p = config_root_from(Some("/x/cfg".into()), Some("/home/u".into()));
        assert_eq!(p, Some(PathBuf::from("/x/cfg/snowdrop")));
    }

    #[test]
    fn root_falls_back_to_home_dot_config() {
        assert_eq!(
            config_root_from(None, Some("/home/u".into())),
            Some(PathBuf::from("/home/u/.config/snowdrop"))
        );
        assert_eq!(
            config_root_from(Some("".into()), Some("/home/u".into())),
            Some(PathBuf::from("/home/u/.config/snowdrop"))
        );
    }

    #[test]
    fn root_ignores_a_relative_xdg_config_home() {
        assert_eq!(
            config_root_from(Some("rel/cfg".into()), Some("/home/u".into())),
            Some(PathBuf::from("/home/u/.config/snowdrop"))
        );
    }

    #[test]
    fn root_is_none_without_home_or_xdg() {
        assert_eq!(config_root_from(None, None), None);
    }

    #[test]
    fn rel_names_only_the_three_kinds_of_file() {
        assert_eq!(parse_rel("config.json"), Some(Rel::Config));
        assert_eq!(parse_rel("custom.css"), Some(Rel::Css));
        assert_eq!(
            parse_rel("themes/wallbash.json"),
            Some(Rel::Theme("wallbash.json".into()))
        );
        for bad in [
            "",
            "../config.json",
            "themes/../config.json",
            "themes/.json",
            "themes/a/b.json",
            "themes/a.css",
            "/etc/passwd",
            "other.json",
            "themes/.hidden.json",
            "themes/a\0.json",
            "config.json/",
        ] {
            assert_eq!(parse_rel(bad), None, "{bad:?}");
        }
    }

    // ── scan ───────────────────────────────────────────────────────────────

    #[test]
    fn scan_of_an_empty_dir_is_empty() {
        let d = td();
        assert_eq!(
            scan(d.path(), &ConfigSnapshot::default()),
            ConfigSnapshot::default()
        );
    }

    #[test]
    fn scan_reads_every_kind_of_file() {
        let d = td();
        put(&d.path().join("config.json"), r#"{"version":1}"#);
        put(&d.path().join("custom.css"), "body{}");
        put(&d.path().join("themes/a.json"), r#"{"id":"a"}"#);
        put(&d.path().join("themes/notes.txt"), "ignored");
        let s = scan(d.path(), &ConfigSnapshot::default());
        assert_eq!(s.config.text.as_deref(), Some(r#"{"version":1}"#));
        assert_eq!(s.config.raw, s.config.text);
        assert_eq!(s.css.text.as_deref(), Some("body{}"));
        assert_eq!(s.themes.keys().collect::<Vec<_>>(), vec!["a.json"]);
        assert_eq!(s.themes["a.json"].error, None);
    }

    #[test]
    fn a_bad_config_keeps_the_last_good_text_and_names_the_error() {
        let d = td();
        put(&d.path().join("config.json"), r#"{"a":1}"#);
        let good = scan(d.path(), &ConfigSnapshot::default());
        put(&d.path().join("config.json"), r#"{"a":"#);
        let bad = scan(d.path(), &good);
        assert_eq!(
            bad.config.text.as_deref(),
            Some(r#"{"a":1}"#),
            "the last good text is kept"
        );
        assert_eq!(
            bad.config.raw.as_deref(),
            Some(r#"{"a":"#),
            "raw is what is on disk"
        );
        assert!(bad.config.error.is_some());
        put(&d.path().join("config.json"), r#"{"a":2}"#);
        let fixed = scan(d.path(), &bad);
        assert_eq!(fixed.config.text.as_deref(), Some(r#"{"a":2}"#));
        assert_eq!(fixed.config.error, None);
    }

    #[test]
    fn json_that_is_not_an_object_is_bad() {
        let d = td();
        put(&d.path().join("config.json"), "[1,2]");
        put(&d.path().join("themes/t.json"), "3");
        let s = scan(d.path(), &ConfigSnapshot::default());
        assert!(s.config.error.is_some());
        assert_eq!(s.config.text, None);
        assert!(s.themes["t.json"].error.is_some());
    }

    #[test]
    fn a_bad_theme_keeps_its_last_good_text() {
        let d = td();
        put(&d.path().join("themes/t.json"), r#"{"id":"t"}"#);
        let good = scan(d.path(), &ConfigSnapshot::default());
        put(&d.path().join("themes/t.json"), "{nope");
        let bad = scan(d.path(), &good);
        assert_eq!(bad.themes["t.json"].text.as_deref(), Some(r#"{"id":"t"}"#));
        assert!(bad.themes["t.json"].error.is_some());
    }

    #[test]
    fn a_copy_in_progress_empty_then_truncated_then_whole_keeps_the_last_good_text() {
        // `mv` across filesystems (HyDE: mktemp on tmpfs, then mv) copies into the target: the
        // watcher can see it empty, half written, then whole. Each step keeps the last good text
        // (the window shows no bad file until writes settle) and the whole file is clean.
        let d = td();
        let path = d.path().join("themes/wallbash.json");
        let whole = r#"{"id":"wallbash","name":"Wallbash","kind":"dark","tokens":{}}"#;
        put(&path, r#"{"id":"wallbash","name":"Old"}"#);
        let mut last = scan(d.path(), &ConfigSnapshot::default());
        for partial in ["", &whole[..20]] {
            put(&path, partial);
            last = scan(d.path(), &last);
            let e = &last.themes["wallbash.json"];
            assert!(e.error.is_some(), "{partial:?} is bad");
            assert_eq!(e.text.as_deref(), Some(r#"{"id":"wallbash","name":"Old"}"#));
        }
        put(&path, whole);
        last = scan(d.path(), &last);
        assert_eq!(last.themes["wallbash.json"].error, None);
        assert_eq!(last.themes["wallbash.json"].text.as_deref(), Some(whole));
    }

    #[test]
    fn a_rewrite_of_a_theme_file_keeps_every_theme_in_the_snapshot() {
        // A snapshot always carries all the theme files, so one file's rewrite can never read as
        // the others (or itself) being removed.
        let d = td();
        put(&d.path().join("themes/a.json"), r#"{"id":"a"}"#);
        put(
            &d.path().join("themes/wallbash.json"),
            r#"{"id":"wallbash"}"#,
        );
        let before = scan(d.path(), &ConfigSnapshot::default());
        put(
            &d.path().join("themes/wallbash.json"),
            r#"{"id":"wallbash","name":"New"}"#,
        );
        let after = scan(d.path(), &before);
        assert_eq!(
            after.themes.keys().collect::<Vec<_>>(),
            before.themes.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "a constant of a few KiB")]
    fn an_oversized_file_is_bad_not_read() {
        let d = td();
        let big = format!("{{\"x\":\"{}\"}}", "a".repeat(MAX_FILE_BYTES as usize));
        put(&d.path().join("config.json"), &big);
        let s = scan(d.path(), &ConfigSnapshot::default());
        assert!(s.config.error.is_some());
        assert_eq!(s.config.text, None);
    }

    #[test]
    fn non_utf8_css_is_bad() {
        let d = td();
        fs::write(d.path().join("custom.css"), [0xff, 0xfe, 0x00]).unwrap();
        let s = scan(d.path(), &ConfigSnapshot::default());
        assert!(s.css.error.is_some());
    }

    #[test]
    fn a_vanished_file_is_absent_not_bad() {
        let d = td();
        put(&d.path().join("themes/t.json"), r#"{"id":"t"}"#);
        let a = scan(d.path(), &ConfigSnapshot::default());
        fs::remove_file(d.path().join("themes/t.json")).unwrap();
        let b = scan(d.path(), &a);
        assert!(b.themes.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn scan_follows_symlinked_files_and_dirs() {
        let d = td();
        let dots = d.path().join("dots");
        put(&dots.join("config.json"), r#"{"v":1}"#);
        put(&dots.join("themes/t.json"), r#"{"id":"t"}"#);
        let root = d.path().join("cfg");
        fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(dots.join("config.json"), root.join("config.json")).unwrap();
        std::os::unix::fs::symlink(dots.join("themes"), root.join("themes")).unwrap();
        let s = scan(&root, &ConfigSnapshot::default());
        assert_eq!(s.config.text.as_deref(), Some(r#"{"v":1}"#));
        assert!(s.themes.contains_key("t.json"));
    }

    // ── atomic writes ──────────────────────────────────────────────────────

    #[test]
    fn atomic_write_creates_and_replaces_and_leaves_no_temp() {
        let d = td();
        let p = d.path().join("sub/config.json");
        atomic_write(&p, b"one").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "one");
        atomic_write(&p, b"two").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        let names: Vec<_> = fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["config.json"]);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_a_symlinked_file_a_symlink() {
        let d = td();
        let dots = d.path().join("dots");
        put(&dots.join("config.json"), "old");
        let root = d.path().join("cfg");
        fs::create_dir_all(&root).unwrap();
        let link = root.join("config.json");
        std::os::unix::fs::symlink(dots.join("config.json"), &link).unwrap();
        atomic_write(&link, b"new").unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "still a link"
        );
        assert_eq!(
            fs::read_to_string(dots.join("config.json")).unwrap(),
            "new",
            "the target got it"
        );
        assert_eq!(
            fs::read_dir(&dots).unwrap().count(),
            1,
            "no temp left in the target's dir"
        );
        assert_eq!(
            fs::read_dir(&root).unwrap().count(),
            1,
            "no temp left next to the link"
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_follows_a_chain_and_relative_links() {
        let d = td();
        let dots = d.path().join("dots");
        put(&dots.join("real.json"), "old");
        std::os::unix::fs::symlink("real.json", dots.join("mid.json")).unwrap();
        let root = d.path().join("cfg");
        fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(dots.join("mid.json"), root.join("config.json")).unwrap();
        atomic_write(&root.join("config.json"), b"new").unwrap();
        assert_eq!(fs::read_to_string(dots.join("real.json")).unwrap(), "new");
        assert!(
            fs::symlink_metadata(dots.join("mid.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_through_a_symlinked_dir_keeps_the_dir_a_symlink() {
        let d = td();
        let dots = d.path().join("dots");
        fs::create_dir_all(&dots).unwrap();
        let root = d.path().join("cfg");
        std::os::unix::fs::symlink(&dots, &root).unwrap();
        atomic_write(&root.join("config.json"), b"x").unwrap();
        assert!(
            fs::symlink_metadata(&root)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(dots.join("config.json")).unwrap(), "x");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_the_mode_of_an_existing_file() {
        use std::os::unix::fs::PermissionsExt;
        let d = td();
        let p = d.path().join("config.json");
        put(&p, "a");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        atomic_write(&p, b"b").unwrap();
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    // ── guarded writes ─────────────────────────────────────────────────────

    fn service(root: &Path) -> (ConfigService, Receiver<ConfigSnapshot>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let emit: Emit = Arc::new(move |s| {
            let _ = tx.lock().unwrap().send(s);
        });
        (
            ConfigService::start(root.to_path_buf(), Duration::from_millis(30), emit).unwrap(),
            rx,
        )
    }

    fn recv(rx: &Receiver<ConfigSnapshot>) -> ConfigSnapshot {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the watcher should have emitted")
    }

    fn quiet(rx: &Receiver<ConfigSnapshot>, ms: u64) {
        assert!(
            rx.recv_timeout(Duration::from_millis(ms)).is_err(),
            "nothing should have been emitted"
        );
    }

    #[test]
    fn write_then_read_round_trips() {
        let d = td();
        let (svc, _rx) = service(d.path());
        assert_eq!(
            svc.write("config.json", r#"{"a":1}"#, None).unwrap(),
            WriteOutcome::Written
        );
        assert_eq!(svc.read().config.text.as_deref(), Some(r#"{"a":1}"#));
        assert_eq!(
            fs::read_to_string(d.path().join("config.json")).unwrap(),
            r#"{"a":1}"#
        );
    }

    #[test]
    fn write_refuses_to_clobber_an_edit_the_window_has_not_seen() {
        let d = td();
        let (svc, _rx) = service(d.path());
        svc.write("config.json", r#"{"a":1}"#, None).unwrap();
        // An outside tool edits the file; the window still holds the old text.
        fs::write(d.path().join("config.json"), r#"{"a":2}"#).unwrap();
        let out = svc
            .write("config.json", r#"{"a":3}"#, Some(r#"{"a":1}"#))
            .unwrap();
        match out {
            WriteOutcome::Conflict { current } => {
                assert_eq!(current.text.as_deref(), Some(r#"{"a":2}"#));
            }
            WriteOutcome::Written => panic!("clobbered an unseen edit"),
        }
        assert_eq!(
            fs::read_to_string(d.path().join("config.json")).unwrap(),
            r#"{"a":2}"#
        );
        // Having seen it, the window's retry (last writer) lands.
        assert_eq!(
            svc.write("config.json", r#"{"a":3}"#, Some(r#"{"a":2}"#))
                .unwrap(),
            WriteOutcome::Written
        );
    }

    #[test]
    fn a_none_base_conflicts_with_an_existing_file() {
        let d = td();
        put(&d.path().join("config.json"), r#"{"a":1}"#);
        let (svc, _rx) = service(d.path());
        assert!(matches!(
            svc.write("config.json", "{}", None).unwrap(),
            WriteOutcome::Conflict { .. }
        ));
    }

    #[test]
    fn write_refuses_a_name_outside_the_three_kinds_and_bad_json() {
        let d = td();
        let (svc, _rx) = service(d.path());
        assert!(svc.write("../evil.json", "{}", None).is_err());
        assert!(svc.write("themes/x.css", "{}", None).is_err());
        assert!(
            svc.write("config.json", "[1]", None).is_err(),
            "not an object"
        );
        assert!(!d.path().join("config.json").exists());
    }

    #[test]
    fn remove_deletes_under_the_same_guard() {
        let d = td();
        let (svc, _rx) = service(d.path());
        svc.write("themes/t.json", r#"{"id":"t"}"#, None).unwrap();
        assert!(matches!(
            svc.remove("themes/t.json", Some("stale")).unwrap(),
            WriteOutcome::Conflict { .. }
        ));
        assert!(d.path().join("themes/t.json").exists());
        assert_eq!(
            svc.remove("themes/t.json", Some(r#"{"id":"t"}"#)).unwrap(),
            WriteOutcome::Written
        );
        assert!(!d.path().join("themes/t.json").exists());
        assert!(svc.read().themes.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn remove_unlinks_a_symlinked_theme_and_keeps_its_target() {
        let d = td();
        let dots = d.path().join("dots");
        put(&dots.join("t.json"), r#"{"id":"t"}"#);
        let root = d.path().join("cfg");
        fs::create_dir_all(root.join("themes")).unwrap();
        std::os::unix::fs::symlink(dots.join("t.json"), root.join("themes/t.json")).unwrap();
        let (svc, _rx) = service(&root);
        svc.remove("themes/t.json", Some(r#"{"id":"t"}"#)).unwrap();
        assert!(fs::symlink_metadata(root.join("themes/t.json")).is_err());
        assert!(dots.join("t.json").exists(), "the dotfiles target survives");
    }

    // ── watcher ────────────────────────────────────────────────────────────

    #[test]
    fn an_outside_edit_is_emitted_once() {
        let d = td();
        let (svc, rx) = service(d.path());
        fs::write(d.path().join("config.json"), r##"{"accent":"#ff0000"}"##).unwrap();
        let s = recv(&rx);
        assert_eq!(s.config.text.as_deref(), Some(r##"{"accent":"#ff0000"}"##));
        quiet(&rx, 300);
        drop(svc);
    }

    #[test]
    fn a_burst_of_edits_is_one_emit_with_the_last_content() {
        let d = td();
        let (_svc, rx) = service(d.path());
        for i in 0..8 {
            fs::write(d.path().join("config.json"), format!("{{\"n\":{i}}}")).unwrap();
        }
        let s = recv(&rx);
        assert_eq!(s.config.text.as_deref(), Some(r#"{"n":7}"#));
        quiet(&rx, 300);
    }

    #[test]
    fn the_windows_own_writes_do_not_echo() {
        let d = td();
        let (svc, rx) = service(d.path());
        svc.write("config.json", r#"{"a":1}"#, None).unwrap();
        svc.write("themes/t.json", r#"{"id":"t"}"#, None).unwrap();
        svc.write("custom.css", "a{}", None).unwrap();
        quiet(&rx, 400);
    }

    #[test]
    fn an_outside_edit_after_an_own_write_is_still_seen() {
        let d = td();
        let (svc, rx) = service(d.path());
        svc.write("config.json", r#"{"a":1}"#, None).unwrap();
        quiet(&rx, 200);
        fs::write(d.path().join("config.json"), r#"{"a":2}"#).unwrap();
        assert_eq!(recv(&rx).config.text.as_deref(), Some(r#"{"a":2}"#));
    }

    #[test]
    fn a_bad_file_is_emitted_with_the_last_good_text_then_recovers() {
        let d = td();
        put(&d.path().join("config.json"), r#"{"a":1}"#);
        let (_svc, rx) = service(d.path());
        fs::write(d.path().join("config.json"), "{broken").unwrap();
        let bad = recv(&rx);
        assert_eq!(bad.config.text.as_deref(), Some(r#"{"a":1}"#));
        assert!(bad.config.error.is_some());
        fs::write(d.path().join("config.json"), r#"{"a":5}"#).unwrap();
        let fixed = recv(&rx);
        assert_eq!(fixed.config.text.as_deref(), Some(r#"{"a":5}"#));
        assert_eq!(fixed.config.error, None);
    }

    #[test]
    fn a_new_and_a_removed_theme_file_are_seen() {
        let d = td();
        let (_svc, rx) = service(d.path());
        fs::write(d.path().join("themes/w.json"), r#"{"id":"w"}"#).unwrap();
        assert!(recv(&rx).themes.contains_key("w.json"));
        fs::remove_file(d.path().join("themes/w.json")).unwrap();
        assert!(recv(&rx).themes.is_empty());
    }

    #[test]
    fn an_atomic_replace_by_an_outside_tool_is_seen() {
        let d = td();
        put(&d.path().join("config.json"), r#"{"a":1}"#);
        let (_svc, rx) = service(d.path());
        let tmp = d.path().join(".config.json.tmp");
        fs::write(&tmp, r#"{"a":9}"#).unwrap();
        fs::rename(&tmp, d.path().join("config.json")).unwrap();
        assert_eq!(recv(&rx).config.text.as_deref(), Some(r#"{"a":9}"#));
    }

    #[cfg(unix)]
    #[test]
    fn an_edit_to_a_dotfiles_target_behind_a_symlink_is_seen() {
        let d = td();
        let dots = d.path().join("dots");
        put(&dots.join("config.json"), r#"{"a":1}"#);
        let root = d.path().join("cfg");
        fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(dots.join("config.json"), root.join("config.json")).unwrap();
        let (_svc, rx) = service(&root);
        fs::write(dots.join("config.json"), r#"{"a":2}"#).unwrap();
        assert_eq!(recv(&rx).config.text.as_deref(), Some(r#"{"a":2}"#));
    }

    #[test]
    fn stop_ends_the_watcher() {
        let d = td();
        let (svc, rx) = service(d.path());
        svc.stop();
        let t = Instant::now();
        fs::write(d.path().join("config.json"), "{}").unwrap();
        quiet(&rx, 300);
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    // ── erase ──────────────────────────────────────────────────────────────

    #[test]
    fn erase_removes_the_folder() {
        let d = td();
        let root = d.path().join("snowdrop");
        put(&root.join("config.json"), "{}");
        put(&root.join("themes/t.json"), "{}");
        put(&root.join("custom.css"), "a{}");
        assert!(erase_config_dir(&root).is_empty());
        assert!(!root.exists());
    }

    #[test]
    fn erase_of_a_missing_folder_is_fine() {
        let d = td();
        assert!(erase_config_dir(&d.path().join("nope")).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn erase_unlinks_a_symlinked_folder_and_keeps_the_target() {
        let d = td();
        let dots = d.path().join("dots/snowdrop");
        put(&dots.join("config.json"), "{}");
        put(&dots.join("themes/t.json"), "{}");
        let root = d.path().join("cfg/snowdrop");
        fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&dots, &root).unwrap();
        assert!(erase_config_dir(&root).is_empty());
        assert!(fs::symlink_metadata(&root).is_err(), "the link is gone");
        assert!(
            dots.join("config.json").exists(),
            "the target's files are untouched"
        );
        assert!(dots.join("themes/t.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn erase_unlinks_symlinked_files_and_a_symlinked_themes_dir() {
        let d = td();
        let dots = d.path().join("dots");
        put(&dots.join("config.json"), "{}");
        put(&dots.join("custom.css"), "a{}");
        put(&dots.join("themes/t.json"), "{}");
        put(&dots.join("other/x.json"), "{}");
        let root = d.path().join("cfg/snowdrop");
        fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(dots.join("config.json"), root.join("config.json")).unwrap();
        std::os::unix::fs::symlink(dots.join("custom.css"), root.join("custom.css")).unwrap();
        std::os::unix::fs::symlink(dots.join("themes"), root.join("themes")).unwrap();
        // A real subfolder holding a link to a file elsewhere.
        fs::create_dir_all(root.join("extra")).unwrap();
        std::os::unix::fs::symlink(dots.join("other/x.json"), root.join("extra/x.json")).unwrap();
        assert!(erase_config_dir(&root).is_empty());
        assert!(!root.exists());
        for kept in ["config.json", "custom.css", "themes/t.json", "other/x.json"] {
            assert!(dots.join(kept).exists(), "{kept} must survive");
        }
    }

    #[cfg(unix)]
    #[test]
    fn erase_unlinks_a_dangling_symlink() {
        let d = td();
        let root = d.path().join("snowdrop");
        fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(d.path().join("missing"), root.join("config.json")).unwrap();
        assert!(erase_config_dir(&root).is_empty());
        assert!(!root.exists());
    }
}
