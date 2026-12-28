//! A signal-cli that is not there.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use async_trait::async_trait;

use crate::error::{Error, Result};
use crate::signal_cli::{
    Installed, Places, Probed, Program, Received, Release, SignalCliCare, Source,
};
use crate::stores::settings::DesktopConnection;

use super::{Answers, give_way};

/// Unless told otherwise all goes well, and one program is among those of the computer.
pub struct FakeSignalCli {
    pub probed: Answers<Probed>,
    pub downloads: Answers<Installed>,
    /// Why the next search for a program fails.
    pub lost: RefCell<Option<Error>>,
    pub installed: RefCell<Option<Installed>>,
    pub is_cancelled: Cell<bool>,
    /// What else a download changes.
    pub once_there: RefCell<Option<Rc<dyn Fn()>>>,
    asked: RefCell<Vec<String>>,
}

impl fmt::Debug for FakeSignalCli {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeSignalCli").finish_non_exhaustive()
    }
}

impl Default for FakeSignalCli {
    fn default() -> Self {
        let version = Some(Self::VERSION.to_owned());
        Self {
            probed: Answers::usually(Probed {
                accounts: Some(1),
                source: Some(Source::Path),
                version: version.clone(),
            }),
            downloads: Answers::usually(Installed {
                version,
                path: "~/signal-cli".to_owned(),
            }),
            lost: RefCell::default(),
            installed: RefCell::default(),
            is_cancelled: Cell::default(),
            once_there: RefCell::default(),
            asked: RefCell::default(),
        }
    }
}

impl FakeSignalCli {
    pub const VERSION: &str = "0.14.1";

    /// The calls since this was last asked.
    pub fn take_asked(&self) -> Vec<String> {
        self.asked.take()
    }

    fn note(&self, what: String) {
        self.asked.borrow_mut().push(what);
    }
}

#[async_trait(?Send)]
impl SignalCliCare for FakeSignalCli {
    async fn probe(&self, desktop: &DesktopConnection) -> Result<Probed> {
        self.note(format!("probe {:?}", desktop.mode));
        self.probed.get().await
    }

    async fn locate(&self, binary_path: &str) -> Result<Program> {
        self.note(format!("locate {binary_path:?}"));
        give_way().await;
        if let Some(error) = self.lost.take() {
            return Err(error);
        }
        let (path, source) = if binary_path.is_empty() {
            ("/usr/bin/signal-cli", Source::Path)
        } else {
            (binary_path, Source::Configured)
        };
        let path = path.to_owned();
        Ok(Program { path, source })
    }

    async fn installed(&self) -> Option<Installed> {
        give_way().await;
        self.installed.borrow().clone()
    }

    fn release(&self) -> Result<Release> {
        Ok(Release {
            version: Self::VERSION.to_owned(),
            project: "https://github.com/AsamK/signal-cli".to_owned(),
            size: Some(100 << 20),
        })
    }

    fn places(&self) -> Places {
        Places {
            data: "~/snowdrop-native/signal-cli".to_owned(),
            log: Some("~/snowdrop-native/logs/signal-cli.log".to_owned()),
        }
    }

    async fn install(&self, on_progress: Box<dyn Fn(Received)>) -> Result<Installed> {
        self.note("install".to_owned());
        self.is_cancelled.set(false);
        on_progress(Received {
            bytes: 25 << 20,
            total: Some(100 << 20),
        });
        let done = self.downloads.get().await?;
        self.installed.replace(Some(done.clone()));
        let once_there = self.once_there.borrow().clone();
        if let Some(once_there) = once_there {
            once_there();
        }
        Ok(done)
    }

    fn cancel_install(&self) {
        self.is_cancelled.set(true);
    }
}
