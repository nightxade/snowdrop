//! The dialogs about a group: making one, and what its members and admins change.

mod form;
mod link;
mod people;
mod question;
mod rules;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::Emitter;
use snowdrop_core::services::groups::GroupFailure;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::groups::{
    can_add_members, can_edit_group_info, can_manage_group, is_group_member,
};
use snowdrop_domain::ids::ConversationKind;

pub use form::{GroupForm, Left};
pub use link::{GroupLink, LinkView};
pub use people::{People, PeopleList, Pick};
pub use question::{NOT_CHANGEABLE, why_not};
pub(super) use question::{answer, of_group};
pub use rules::{GroupRules, Rule, Rules};

/// A group, and what the user may do in it now.
#[derive(Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a right of its own, and any of them can be missing"
)]
pub struct Access {
    pub group: Rc<Conversation>,
    pub is_member: bool,
    /// Its name, photo and description.
    pub can_edit: bool,
    pub can_add: bool,
    /// They are an admin.
    pub can_manage: bool,
}

impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Access").finish_non_exhaustive()
    }
}

impl Access {
    pub fn of(app: &Snowdrop, chat: &ConversationId) -> Option<Self> {
        let conversations = app.stores.conversations.get();
        let group = conversations.get(chat)?;
        if group.kind != ConversationKind::Group {
            return None;
        }
        let session = app.stores.session.get();
        let me = session.self_id();
        let all = Some(&**group);
        Some(Self {
            group: Rc::clone(group),
            is_member: is_group_member(all, me),
            can_edit: can_edit_group_info(all, me),
            can_add: can_add_members(all, me),
            can_manage: can_manage_group(all, me),
        })
    }
}

/// Whether what a dialog is for could be done. Once that ends, the dialog would only ever refuse,
/// so it closes. One that never could stays, to be read.
#[derive(Debug, Default)]
pub struct Usable(Cell<bool>);

impl Usable {
    /// True if it ended just now.
    pub fn has_ended(&self, possible: bool) -> bool {
        self.0.replace(possible) && !possible
    }
}

/// Something a dialog asked for, until it is answered.
#[derive(Clone, Default)]
pub struct Doing(Rc<State>);

#[derive(Default)]
struct State {
    busy: Cell<bool>,
    failure: RefCell<Option<String>>,
    changed: Emitter<()>,
}

impl fmt::Debug for Doing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Doing").finish_non_exhaustive()
    }
}

impl Doing {
    pub fn is_busy(&self) -> bool {
        self.0.busy.get()
    }

    /// Why it did not work the last time.
    pub fn failure(&self) -> Option<String> {
        self.0.failure.borrow().clone()
    }

    pub fn changed(&self) -> &Emitter<()> {
        &self.0.changed
    }

    /// Says what is wrong. `None`: nothing any more.
    pub fn say(&self, failure: Option<String>) {
        if *self.0.failure.borrow() != failure {
            self.0.failure.replace(failure);
            self.0.changed.emit(&());
        }
    }

    /// Begins `work`, unless something is being done, and does `then` with what came of it.
    pub fn run<T: 'static, W>(
        &self,
        app: &Snowdrop,
        work: impl FnOnce() -> W,
        then: impl FnOnce(T) + 'static,
    ) where
        W: Future<Output = Result<T, GroupFailure>> + 'static,
    {
        if self.0.busy.replace(true) {
            return;
        }
        self.0.failure.take();
        self.0.changed.emit(&());
        let (this, work) = (self.clone(), work());
        let work = async move {
            let done = work.await;
            this.0.busy.set(false);
            match done {
                Ok(done) => then(done),
                Err(why) => drop(this.0.failure.replace(Some(why.to_string()))),
            }
            this.0.changed.emit(&());
        };
        app.app().runtime.spawn(work).detach();
    }
}
