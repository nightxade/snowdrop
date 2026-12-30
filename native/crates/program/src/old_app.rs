//! What the window needs of the app this one takes over from.

use std::rc::Weak;

use async_trait::async_trait;
use snowdrop_app::old_app::is_unused;
use snowdrop_core::error::{Error, ErrorKind, Result};
use snowdrop_core::old_app::{Brought, Copied, OldApp};
use snowdrop_core::storage::{Methods, Unlock};

use crate::program::Program;

/// The old app, as long as the program runs.
pub struct FromOldApp(pub Weak<Program>);

#[async_trait(?Send)]
impl OldApp for FromOldApp {
    async fn look(&self) -> Option<Methods> {
        let program = self.0.upgrade()?;
        if program.goes_without_old_app() {
            return None;
        }
        let records = program.open_records().await.ok()?;
        let connections = program.basis().connections();
        if !is_unused(&*records, &connections) {
            return None;
        }
        program.basis().look_for_old_app().await
    }

    async fn bring_over(
        &self,
        with: Option<Unlock>,
        on_progress: Box<dyn Fn(Copied)>,
    ) -> Result<Brought> {
        let closing = || Error::new(ErrorKind::Aborted, "");
        let program = self.0.upgrade().ok_or_else(closing)?;
        let records = program.open_records().await?;
        let basis = program.basis();
        basis.bring_over(&*records, with, on_progress).await
    }

    fn leave(&self) {
        if let Some(program) = self.0.upgrade() {
            program.go_without_old_app();
        }
    }
}
