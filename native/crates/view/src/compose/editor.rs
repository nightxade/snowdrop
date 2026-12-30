//! Editing a message in its place.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::error::ErrorKind;
use snowdrop_core::stores::ui::{EditSession, Editing, ToastKind, Ui};
use snowdrop_core::stores::views::TitleOrder;
use snowdrop_core::{Emitter, Store, Subscription};
use snowdrop_domain::editing::edit_refusal;
use snowdrop_domain::markdown_writer::{Written as Markdown, write};
use snowdrop_domain::text::trim;
use snowdrop_domain::{ConversationId, Message, MessageId};

use super::link::Link;
use super::mentions::Written;
use super::writing::Writing;
use crate::foot::Foot;

const NOT_SAVED: &str = "Couldn't save the edit. Your text is still here; try again, or cancel.";
/// Its editor closed meanwhile, and what was typed is kept.
const NOT_SAVED_KEPT: &str =
    "Couldn't save the edit. Edit the message again: your text is still there.";
/// It was cancelled meanwhile.
const NOT_SAVED_GONE: &str = "Couldn't save the edit.";

/// What was typed is kept with the edit in the store, as the row comes and goes with scrolling.
pub struct Editor {
    pub writing: Rc<Writing>,
    pub link: Rc<Link>,
    /// Why it could not be saved.
    pub problem: Store<Option<String>>,
    /// It was saved, or cancelled.
    pub done: Emitter<()>,
    inner: Rc<Inner>,
    _watching: Subscription,
}

struct Inner {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    id: MessageId,
    writing: Rc<Writing>,
    link: Rc<Link>,
    problem: Store<Option<String>>,
    done: Emitter<()>,
    saving: Cell<bool>,
}

impl fmt::Debug for Editor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Editor").finish_non_exhaustive()
    }
}

/// The message as it would be typed.
fn as_typed(app: &Snowdrop, message: &Message) -> Markdown {
    let contacts = app.stores.contacts.get();
    write(&message.body, &message.ranges, &|who| {
        contacts.display_name(who).to_owned()
    })
}

impl Editor {
    /// Of a message that is being edited.
    pub fn new(app: &Rc<Snowdrop>, order: Rc<TitleOrder>, message: &Message) -> Self {
        let (chat, id) = (message.conversation_id.clone(), message.id.clone());
        let written = {
            let ui = app.stores.ui.get();
            let editing = ui.editing().filter(|editing| editing.message == id);
            let typed = as_typed(app, message);
            let mentions = editing.and_then(|editing| editing.mentions.as_deref());
            let mentions = mentions.unwrap_or(&typed.mentions);
            let text = editing.and_then(|editing| editing.draft.clone());
            Written::of(text.unwrap_or(typed.text), mentions)
        };
        let writing = Rc::new(Writing::new(app, chat.clone(), order, written, false));
        let link = Rc::new(Link::of_edit(app, &writing, message));
        let inner = Rc::new(Inner {
            app: Rc::clone(app),
            chat,
            id,
            writing: Rc::clone(&writing),
            link: Rc::clone(&link),
            problem: Store::new(None),
            done: Emitter::default(),
            saving: Cell::default(),
        });
        let this = Rc::downgrade(&inner);
        let kept = writing.changed.subscribe(move |()| {
            if let Some(this) = this.upgrade() {
                this.keep();
            }
        });
        Self {
            writing,
            link,
            problem: inner.problem.clone(),
            done: inner.done.clone(),
            inner,
            _watching: kept,
        }
    }

    pub fn cancel(&self) {
        self.inner.close(self.inner.session());
    }

    /// Saves what is written. What can't be saved stays, with the reason.
    pub fn save(&self) {
        let this = &self.inner;
        if this.saving.get() {
            return;
        }
        let session = this.session();
        let (text, mentions) = this.writing.outgoing();
        // As it is now: it may have been edited elsewhere since.
        let now = this.app.message(&this.chat, &this.id);
        let typed = now.as_ref().map(|now| as_typed(&this.app, now).text);
        let written = this.writing.text();
        let written = trim(&written);
        if written.is_empty() || typed.is_some_and(|typed| trim(&typed) == written) {
            this.close(session);
            return;
        }
        // It can have become too old while this was open.
        let refusal = now.and_then(|now| {
            let me = this.app.stores.session.get().self_id().cloned();
            edit_refusal(&now, me.as_ref(), this.app.app().runtime.now())
        });
        if let Some(refusal) = refusal {
            this.say(Some(refusal.message()));
            return;
        }
        this.saving.set(true);
        this.say(None);
        let preview = this.link.for_edit();
        let text = trim(&text).to_owned();
        let send = &this.app.send;
        let edit = send.edit(&this.chat, &this.id, text, mentions, preview);
        let this = Rc::clone(this);
        let runtime = this.app.app().runtime.clone();
        let save = async move {
            let saved = edit.await;
            this.saving.set(false);
            if this.session() != session {
                this.saved_late(session, matches!(saved, Ok(true)));
                return;
            }
            let problem = match saved {
                Ok(true) => return this.close(session),
                Ok(false) => NOT_SAVED.to_owned(),
                Err(error) => {
                    log::warn!("an edit can't be saved: {:?}", error.kind);
                    // Refused for what the text is, not for the connection: that says which.
                    match error.kind {
                        ErrorKind::User => error.detail,
                        _ => NOT_SAVED.to_owned(),
                    }
                }
            };
            this.say(Some(problem));
        };
        runtime.spawn(save).detach();
    }
}

impl Inner {
    /// While this message is the one that is edited.
    fn session(&self) -> Option<EditSession> {
        let ui = self.app.stores.ui.get();
        let is_this = |e: &&Editing| e.chat == self.chat && e.message == self.id;
        ui.editing().filter(is_this).map(|editing| editing.session)
    }

    fn keep(&self) {
        if self.session().is_some() {
            self.app.stores.ui.update(|ui| {
                ui.set_edit_draft(self.writing.text());
                ui.set_edit_mentions(self.writing.kept());
            });
        }
    }

    fn say(&self, problem: Option<String>) {
        let changed = *self.problem.get() != problem;
        if changed {
            self.problem.update(|shown| *shown = problem);
        }
    }

    /// The user closed the editor, or went on to edit something else, which is left alone.
    fn saved_late(&self, session: Option<EditSession>, is_saved: bool) {
        // An edit that never was in the store has nothing kept there either.
        let Some(session) = session else { return };
        let ui = &self.app.stores.ui;
        if is_saved {
            ui.update(|ui| ui.forget_parked_edit(&self.chat, session));
            return;
        }
        let is_kept = ui.get().is_edit_parked(&self.chat, session);
        let why = if is_kept {
            NOT_SAVED_KEPT
        } else {
            NOT_SAVED_GONE
        };
        self.app.tell(ToastKind::Error, why);
    }

    /// Unless something else is edited by now.
    fn close(&self, session: Option<EditSession>) {
        if session.is_some() && self.session() == session {
            self.done.emit(&());
            self.app.stores.ui.update(Ui::stop_edit);
        }
    }
}

/// Closes the editor of a chat when there is nothing left to edit: the message was deleted, here
/// or on another device, or nothing can be sent into the chat any more.
pub struct EditGuard {
    _watching: Vec<Subscription>,
}

impl fmt::Debug for EditGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EditGuard")
    }
}

impl EditGuard {
    pub fn new(app: &Rc<Snowdrop>, chat: &ConversationId) -> Self {
        let checks = || {
            let (app, chat) = (Rc::downgrade(app), chat.clone());
            move || {
                if let Some(app) = app.upgrade() {
                    check(&app, &chat);
                }
            }
        };
        let stores = &app.stores;
        let watching = vec![
            stores.ui.subscribe(checks()),
            stores.messages.subscribe(checks()),
            stores.conversations.subscribe(checks()),
            stores.contacts.subscribe(checks()),
            stores.local.subscribe(checks()),
        ];
        check(app, chat);
        Self {
            _watching: watching,
        }
    }
}

fn check(app: &Snowdrop, chat: &ConversationId) {
    let edited = {
        let ui = app.stores.ui.get();
        let here = ui.editing().filter(|editing| editing.chat == *chat);
        here.map(|editing| editing.message.clone())
    };
    let Some(edited) = edited else { return };
    let is_deleted = {
        let messages = app.stores.messages.get();
        let live = messages.message(chat, &edited);
        messages.gone().contains(&edited) || live.is_some_and(|live| live.deleted)
    };
    if !is_deleted && Foot::of(app, chat) == Some(Foot::Composer) {
        return;
    }
    app.stores.ui.update(Ui::stop_edit);
    if is_deleted {
        app.tell(ToastKind::Info, "This message was deleted");
    }
}
