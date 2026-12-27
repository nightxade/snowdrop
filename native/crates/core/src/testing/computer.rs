//! A computer that is not there.

use std::cell::{Cell, RefCell};

use async_trait::async_trait;

use crate::computer::{Computer, DiskUse};
use crate::error::Result;

use super::give_way;

#[derive(Debug, Default)]
pub struct FakeComputer {
    pub disk: Cell<DiskUse>,
    pub log: RefCell<String>,
    pub is_verbose: Cell<bool>,
    pub opened: Cell<u32>,
}

#[async_trait(?Send)]
impl Computer for FakeComputer {
    async fn disk_use(&self) -> Result<DiskUse> {
        give_way().await;
        Ok(self.disk.get())
    }

    async fn recent_log(&self) -> Result<String> {
        give_way().await;
        Ok(self.log.borrow().clone())
    }

    fn open_log_folder(&self) {
        self.opened.set(self.opened.get() + 1);
    }

    fn log_verbosely(&self, verbose: bool) {
        self.is_verbose.set(verbose);
    }
}
