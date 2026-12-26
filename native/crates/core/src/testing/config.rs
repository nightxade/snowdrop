//! A config folder in memory, as the desktop's behaves.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};

use crate::config::{ConfigFile, ConfigFiles, ConfigPath, ConfigSnapshot, WriteOutcome};
use crate::emitter::Emitter;
use crate::error::{Error, ErrorKind, Result};
use crate::records::Json;

#[derive(Debug, Default)]
pub struct MemoryConfig {
    files: RefCell<BTreeMap<ConfigPath, String>>,
    last_good: RefCell<HashMap<ConfigPath, String>>,
    pub changed: Emitter<ConfigSnapshot>,
    calls: RefCell<Vec<String>>,
    /// Every write fails with this.
    pub broken: RefCell<Option<&'static str>>,
}

fn path(name: &str) -> ConfigPath {
    match name {
        "config.json" => ConfigPath::Config,
        "custom.css" => ConfigPath::Css,
        theme => ConfigPath::Theme(theme.trim_start_matches("themes/").to_owned()),
    }
}

impl MemoryConfig {
    pub fn text(&self, name: &str) -> Option<String> {
        self.files.borrow().get(&path(name)).cloned()
    }

    /// Someone else changes files, and it is not reported yet. `None` removes one.
    pub fn put(&self, changes: &[(&str, Option<&str>)]) {
        let mut files = self.files.borrow_mut();
        for (name, text) in changes {
            match text {
                Some(text) => files.insert(path(name), (*text).to_owned()),
                None => files.remove(&path(name)),
            };
        }
    }

    /// Someone else changes a file, and it is reported.
    pub fn outside(&self, name: &str, text: Option<&str>) {
        self.put(&[(name, text)]);
        self.changed.emit(&self.read());
    }

    /// The writes and removals since this was last asked.
    pub fn take_calls(&self) -> Vec<String> {
        self.calls.take()
    }

    fn file(&self, path: &ConfigPath) -> ConfigFile {
        let Some(raw) = self.files.borrow().get(path).cloned() else {
            return ConfigFile::default();
        };
        let is_object = || Json::parse(&raw).is_some_and(|json| json.as_object().is_some());
        let mut last_good = self.last_good.borrow_mut();
        if *path == ConfigPath::Css || is_object() {
            last_good.insert(path.clone(), raw.clone());
            return ConfigFile::good(&raw);
        }
        ConfigFile {
            text: last_good.get(path).cloned(),
            raw: Some(raw),
            error: Some("is not valid JSON".to_owned()),
        }
    }

    fn change(
        &self,
        what: &str,
        path: ConfigPath,
        text: Option<String>,
        base: Option<&String>,
    ) -> Result<WriteOutcome> {
        self.calls.borrow_mut().push(format!("{what} {path}"));
        if let Some(why) = *self.broken.borrow() {
            return Err(Error::new(ErrorKind::Io, why));
        }
        if self.files.borrow().get(&path) != base {
            return Ok(WriteOutcome::Conflict(self.file(&path)));
        }
        let mut files = self.files.borrow_mut();
        match text {
            Some(text) => files.insert(path, text),
            None => files.remove(&path),
        };
        Ok(WriteOutcome::Written)
    }
}

impl ConfigFiles for MemoryConfig {
    fn read(&self) -> ConfigSnapshot {
        let paths: Vec<_> = self.files.borrow().keys().cloned().collect();
        let mut all = ConfigSnapshot::default();
        for path in paths {
            let file = self.file(&path);
            match path {
                ConfigPath::Config => all.config = file,
                ConfigPath::Css => all.css = file,
                ConfigPath::Theme(name) => {
                    all.themes.insert(name, file);
                }
            }
        }
        all
    }

    fn changes(&self) -> &Emitter<ConfigSnapshot> {
        &self.changed
    }

    fn write(
        &self,
        path: ConfigPath,
        text: String,
        base: Option<String>,
    ) -> LocalBoxFuture<'static, Result<WriteOutcome>> {
        ready(self.change("write", path, Some(text), base.as_ref())).boxed_local()
    }

    fn remove(
        &self,
        path: ConfigPath,
        base: Option<String>,
    ) -> LocalBoxFuture<'static, Result<WriteOutcome>> {
        ready(self.change("remove", path, None, base.as_ref())).boxed_local()
    }
}
