//! The way out of the account in use, or of the demo.

use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::failures::{FALLBACK, of_call};
use snowdrop_core::error::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Demo,
    Account,
}

impl Flow {
    pub fn of(app: &Snowdrop) -> Self {
        if app.app().backend.kind() == "mock" {
            Self::Demo
        } else {
            Self::Account
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Demo => "Leave the demo?",
            Self::Account => "Sign out of Signal on this computer?",
        }
    }

    pub const fn about(self) -> &'static str {
        match self {
            Self::Demo => {
                "Snowdrop goes back to the Welcome screen. Your settings, themes and spaces are \
                 kept."
            }
            Self::Account => {
                "This removes this computer's Signal keys, contacts and message history, and this \
                 account's contact notes, pins and drafts. Your Snowdrop settings, themes and \
                 spaces stay."
            }
        }
    }

    /// What the button says, and while it is being done.
    pub const fn labels(self) -> [&'static str; 2] {
        match self {
            Self::Demo => ["Leave demo", "Leaving…"],
            Self::Account => ["Sign out", "Signing out…"],
        }
    }
}

fn words(error: &Error) -> String {
    of_call(error, FALLBACK)
}

/// Forgets which connection was chosen, does `step`, and brings the choice back if that fails:
/// the user stays signed in then, also at the next start. `Ui::signing_out` holds back the
/// Welcome screen, which would take the dialog away.
async fn without_connection<T>(
    app: &Snowdrop,
    forget_account: bool,
    step: impl Future<Output = Result<T, Error>>,
) -> Result<T, String> {
    let (settings, ui) = (&app.stores.settings, &app.stores.ui);
    let before = settings.get().connection.clone();
    ui.update(|ui| ui.set_signing_out(true));
    settings.update(|settings| {
        settings.connection.backend = None;
        if forget_account {
            settings.connection.account = None;
        }
    });
    let error = match step.await {
        Ok(done) => return Ok(done),
        Err(error) => error,
    };
    settings.update(|settings| {
        settings.connection.backend = before.backend;
        settings.connection.account = before.account;
    });
    ui.update(|ui| ui.set_signing_out(false));
    app.resume_saving();
    let why = words(&error);
    if let Err(unsaved) = app.persist().await {
        // The next change is saved with it, so mostly this heals by itself.
        log::error!(
            "the connection could not be stored after a failed sign-out: {:?}",
            unsaved.kind
        );
        return Err(format!(
            "{why}. Snowdrop also couldn’t save that you’re still signed in: if it shows the \
             Welcome screen next time, choose Connect; your account is still on this computer."
        ));
    }
    Err(why)
}

/// Back to the Welcome screen, once the app starts over. What was kept of the demo's chats goes.
pub fn leave_demo(app: &Rc<Snowdrop>) -> impl Future<Output = Result<(), String>> + use<> {
    let app = Rc::clone(app);
    async move {
        let step = async {
            app.clear_account_data().await?;
            app.persist().await
        };
        without_connection(&app, false, step).await
    }
}

/// Signs out. The answer names what could not be deleted; after it the app can only start again.
///
/// What can fail comes first, so that a failure has thrown nothing away.
pub fn sign_out(app: &Rc<Snowdrop>) -> impl Future<Output = Result<Vec<String>, String>> + use<> {
    let app = Rc::clone(app);
    async move {
        let storage = app.storage.clone().ok_or(FALLBACK)?;
        let step = async {
            // The storage takes nothing more once it is signed out.
            app.persist().await?;
            storage.sign_out().await
        };
        let left = without_connection(&app, true, step).await?;
        // Nothing of the old account may arrive after it was cleared.
        app.sync.stop().await;
        if let Err(error) = app.clear_account_data().await {
            log::error!(
                "what is kept of the account was not cleared: {:?}",
                error.kind
            );
        }
        if let Err(error) = app.clear_history().await {
            log::error!("the history was not cleared: {:?}", error.kind);
            // The next start does it before it shows anything.
            if let Err(error) = app.set_pending_history_clear(true).await {
                log::error!("nor will the next start clear it: {:?}", error.kind);
            }
        }
        Ok(left)
    }
}

/// Answers only if it did not work.
pub fn restart(app: &Rc<Snowdrop>) -> impl Future<Output = Result<(), String>> + use<> {
    let storage = app.storage.clone();
    async move {
        let storage = storage.ok_or(FALLBACK)?;
        storage.restart().await.map_err(|error| words(&error))
    }
}
