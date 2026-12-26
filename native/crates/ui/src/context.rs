//! What every part of the window works with.

use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::stores::ui::Place;
use snowdrop_domain::ConversationId;
use snowdrop_view::Overview;

/// Cheap to clone. It holds no widget, so widgets may hold it.
#[derive(Clone)]
pub struct Context {
    pub app: Rc<Snowdrop>,
    pub overview: Rc<Overview>,
}

impl fmt::Debug for Context {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Context").finish_non_exhaustive()
    }
}

impl Context {
    /// Runs a command, if there is one now.
    pub fn execute(&self, command: &str) {
        // It sees itself through, and reports its own failure.
        drop(self.app.commands.execute(command));
    }

    /// Opens a chat in the place on show.
    pub fn open_chat(&self, chat: &ConversationId) {
        self.app
            .stores
            .ui
            .update(|ui| ui.select_conversation(chat, None));
    }

    pub fn go_to(&self, place: Place) {
        self.app.stores.ui.update(|ui| ui.select_place(place));
    }

    /// Connects again after a failure.
    pub fn retry(&self) {
        let app = Rc::clone(&self.app);
        let retry = async move {
            if let Err(error) = app.start().await {
                log::warn!("connecting failed: {error}");
            }
        };
        self.app.app().runtime.spawn(retry).detach();
    }
}
