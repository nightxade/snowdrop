//! Linking this computer to the account on a phone, with a code the phone scans.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_app::failures::{FALLBACK, of_call};
use snowdrop_core::Store;
use snowdrop_core::backend::{Feature, Linked};
use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_core::runtime::Task;
use snowdrop_domain::text::trim;

/// The longest name, as the web app counts it.
pub const LONGEST_NAME: usize = 50;
/// What the phone's list of linked devices calls this computer unless the user says otherwise.
const NAME: &str = "Snowdrop";

#[derive(Clone, PartialEq, Eq)]
pub enum Step {
    Naming,
    /// signal-cli is asked for a code.
    Starting,
    /// The code to show.
    Waiting(String),
    /// The phone's history may not have come over: then the user reads why before going on.
    Linked(Option<String>),
    Failed {
        why: String,
        /// Nobody scanned the code.
        has_expired: bool,
        /// Linking again reached another account.
        is_other_account: bool,
    },
}

impl fmt::Debug for Step {
    /// The code links whoever has it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Naming => "Naming",
            Self::Starting => "Starting",
            Self::Waiting(_) => "Waiting",
            Self::Linked(_) => "Linked",
            Self::Failed { .. } => "Failed",
        })
    }
}

/// What the name is, and how far it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub name: String,
    pub step: Step,
}

/// One go at linking. Dropping it gives up on a first link. Cheap to clone.
#[derive(Clone)]
pub struct Linking {
    shared: Rc<Shared>,
    /// Not among what the work itself holds, or nothing would ever end it.
    under_way: Rc<RefCell<Option<Task>>>,
}

struct Shared {
    app: Rc<Snowdrop>,
    /// The account was linked before, and refused since.
    is_again: bool,
    state: Store<State>,
    /// Counts the codes that were asked for: only the last one's result is shown.
    attempt: Cell<u32>,
}

impl fmt::Debug for Linking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Linking")
            .field("state", &self.shared.state)
            .finish_non_exhaustive()
    }
}

/// The code ran out, which another one helps against.
fn has_expired(error: &Error) -> bool {
    let detail = error.detail.to_lowercase();
    error.kind == ErrorKind::Timeout
        || ["expired", "timeout", "timed out", "time out", "timedout"]
            .iter()
            .any(|says| detail.contains(says))
}

fn shortened(name: &str) -> String {
    let mut length = 0;
    let fits = name.chars().take_while(|c| {
        length += c.len_utf16();
        length <= LONGEST_NAME
    });
    fits.collect()
}

impl Linking {
    pub fn new(app: &Rc<Snowdrop>, is_again: bool) -> Self {
        let shared = Shared {
            app: Rc::clone(app),
            is_again,
            state: Store::new(State {
                name: NAME.to_owned(),
                step: Step::Naming,
            }),
            attempt: Cell::default(),
        };
        Self {
            shared: Rc::new(shared),
            under_way: Rc::default(),
        }
    }

    pub fn state(&self) -> &Store<State> {
        &self.shared.state
    }

    pub fn is_again(&self) -> bool {
        self.shared.is_again
    }

    /// Whether the connection can link at all.
    pub fn is_possible(&self) -> bool {
        self.shared.is_again || self.shared.app.app().can(Feature::DeviceLinking)
    }

    pub fn rename(&self, name: &str) {
        if matches!(
            self.shared.state.get().step,
            Step::Naming | Step::Failed { .. }
        ) {
            self.shared
                .state
                .update(|state| state.name = shortened(name));
        }
    }

    /// Asks for a code, and waits for the phone.
    pub fn start(&self) {
        let name = {
            let state = self.shared.state.get();
            if !matches!(state.step, Step::Naming | Step::Failed { .. }) {
                return;
            }
            trim(&state.name).to_owned()
        };
        if name.is_empty() || !self.is_possible() {
            return;
        }
        let attempt = self.shared.attempt.get() + 1;
        self.shared.attempt.set(attempt);
        self.shared.state.update(|state| {
            state.name.clone_from(&name);
            state.step = Step::Starting;
        });
        let runtime = self.shared.app.app().runtime.clone();
        let (link, closing) = (
            Rc::clone(&self.shared).link(attempt, name),
            self.shared.app.app().closing.clone(),
        );
        let work = runtime.spawn(async move {
            closing.unless_closed(link).await;
        });
        if self.shared.is_again {
            // From the moment the phone agrees the new link is in use: leaving this can't undo it.
            work.detach();
        } else {
            self.under_way.replace(Some(work));
        }
    }

    /// Back to the name. The code that is shown is good for nothing after that.
    pub fn edit(&self) {
        if matches!(self.shared.state.get().step, Step::Linked(_)) {
            return;
        }
        self.shared.attempt.set(self.shared.attempt.get() + 1);
        self.under_way.take();
        self.shared.state.update(|state| state.step = Step::Naming);
    }

    /// Once it is linked: the app connects with the account.
    pub fn go_on(&self) {
        self.shared.go_on();
    }

    /// Leaves linking again, with everything as it was.
    pub fn give_up(&self) {
        self.shared.attempt.set(self.shared.attempt.get() + 1);
        let app = Rc::clone(&self.shared.app);
        app.stores.ui.update(|ui| ui.set_relinking(false));
        let runtime = app.app().runtime.clone();
        let cancel = async move {
            if let Err(error) = app.app().backend.cancel_relink().await {
                log::error!("linking again was not given up: {:?}", error.kind);
            }
        };
        runtime.spawn(cancel).detach();
    }
}

impl Shared {
    fn is_current(&self, attempt: u32) -> bool {
        self.attempt.get() == attempt
    }

    async fn link(self: Rc<Self>, attempt: u32, name: String) {
        let backend = Rc::clone(&self.app.app().backend);
        let is_again = self.is_again;
        let code = if is_again {
            backend.start_relink().await
        } else {
            backend.start_link().await
        };
        let code = match code {
            Ok(code) => code,
            Err(error) => return self.fail(attempt, &error, false),
        };
        if self.is_current(attempt) {
            let shown = code.clone();
            self.state.update(|state| state.step = Step::Waiting(shown));
        }
        let linked = if is_again {
            backend.finish_relink(&code, &name).await
        } else {
            backend.finish_link(&code, &name).await
        };
        match linked {
            Ok(linked) => self.finish(attempt, linked),
            Err(error) => self.fail(attempt, &error, has_expired(&error)),
        }
    }

    fn finish(&self, attempt: u32, linked: Linked) {
        let Linked {
            history_warning, ..
        } = linked;
        let goes_on = if self.is_current(attempt) {
            let step = Step::Linked(history_warning.clone());
            self.state.update(|state| state.step = step);
            history_warning.is_none()
        } else {
            self.is_again
        };
        if goes_on {
            self.go_on();
        }
    }

    fn fail(&self, attempt: u32, error: &Error, has_expired: bool) {
        // Given up on purpose is no failure.
        if !self.is_current(attempt) || error.kind == ErrorKind::Aborted {
            return;
        }
        let step = Step::Failed {
            why: of_call(error, FALLBACK),
            has_expired,
            is_other_account: error.kind == ErrorKind::WrongAccount,
        };
        self.state.update(|state| state.step = step);
    }

    fn go_on(&self) {
        let app = Rc::clone(&self.app);
        if self.is_again {
            app.stores.ui.update(|ui| ui.set_relinking(false));
        }
        let is_again = self.is_again;
        let runtime = app.app().runtime.clone();
        // A failure is in the session, which the window shows.
        let connect = async move {
            let connected = if is_again {
                app.relinked().await
            } else {
                app.start().await
            };
            if let Err(error) = connected {
                log::debug!("not connected after linking: {:?}", error.kind);
            }
        };
        runtime.spawn(connect).detach();
    }
}
