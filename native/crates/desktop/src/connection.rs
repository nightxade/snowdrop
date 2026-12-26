//! signal-cli as something the app can run on.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use snowdrop_app::connections::{Connection, Environment, Opened};
use snowdrop_core::Result;
use snowdrop_core::records::Records;
use snowdrop_history::History;
use snowdrop_shell::attachment_scratch::AttachmentScratch;
use snowdrop_shell::service::Service;
use snowdrop_signal_cli::{Options, SignalCliBackend, Thumbnailer, Values};

use crate::feed::Feed;
use crate::transport::ShellTransport;
use crate::worker::Worker;

/// What the backend keeps between runs, among the app's own records.
struct Kept(Rc<dyn Records>);

impl Values for Kept {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key)
    }

    fn set(&self, key: &str, value: &str) {
        // The next start asks for what is missing again.
        if let Err(error) = self.0.set(key, value) {
            log::warn!("what the connection keeps could not be stored: {error}");
        }
    }
}

/// The user's account, through signal-cli.
pub struct SignalCli {
    pub worker: Worker,
    pub service: Arc<Service>,
    pub feed: Rc<Feed>,
    pub scratch: Option<Arc<AttachmentScratch>>,
    pub thumbnailer: Option<Thumbnailer>,
    /// Opens the messages kept on this computer.
    pub history: Rc<dyn Fn() -> Result<History>>,
}

impl fmt::Debug for SignalCli {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignalCli")
    }
}

impl Connection for SignalCli {
    fn kind(&self) -> &'static str {
        "signal-cli"
    }

    fn label(&self) -> &'static str {
        "signal-cli"
    }

    fn description(&self) -> &'static str {
        "Your Signal account, through signal-cli."
    }

    fn open(&self, environment: Environment) -> Result<Opened> {
        let Environment {
            runtime,
            records,
            settings,
            on_account,
        } = environment;
        let transport = ShellTransport::new(
            runtime.clone(),
            self.worker.clone(),
            Arc::clone(&self.service),
            Rc::clone(&self.feed),
            &settings.desktop,
            self.scratch.clone(),
        );
        let options = Options {
            account: settings.account,
            on_account_selected: Some(on_account),
            values: Rc::new(Kept(records)),
            thumbnailer: self.thumbnailer.clone(),
        };
        Ok(Opened {
            backend: Rc::new(SignalCliBackend::new(runtime, Rc::new(transport), options)),
            history: (self.history)()?,
            after_connect: None,
        })
    }
}
