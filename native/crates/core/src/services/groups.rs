//! What the user can do to a group: change its details, members, admins, permissions and link,
//! make a new one, leave one.
//!
//! Every edit goes to the backend first and the group on screen changes when the backend reports
//! it. Our role is checked before asking, so that a request that would only be refused is never
//! sent. Edits to one group run one at a time.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use futures_channel::oneshot;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::groups::{
    MAX_DESCRIPTION_BYTES, MAX_DESCRIPTION_GRAPHEMES, MAX_TITLE_BYTES, MAX_TITLE_GRAPHEMES,
    can_add_members, can_edit_group_info, can_manage_group, must_choose_new_admin,
    normalize_group_description, normalize_group_title,
};
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::text::graphemes;
use snowdrop_domain::{ContactId, ConversationId};

use super::{App, Queue};
use crate::backend::{Feature, GroupChange, NewGroup};
use crate::error::ErrorKind;

/// Why a group was not changed. The text is what the dialog shows, and never names anyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GroupFailure {
    #[error("Groups can't be changed with this connection.")]
    CannotChange,
    #[error("Groups can't be made with this connection.")]
    CannotMake,
    #[error("Groups can't be left with this connection.")]
    CannotLeave,
    #[error("You can't make that change in this group.")]
    NotAllowed,
    #[error("A group needs a name.")]
    NoName,
    #[error("That group name is too long.")]
    NameTooLong,
    #[error("That description is too long.")]
    DescriptionTooLong,
    #[error("Choose at least one new admin before you leave.")]
    NeedsAdmin,
    #[error("Signal is limiting group changes right now. Wait a little, then try again.")]
    RateLimited,
    #[error("Signal refused that change. The group may have changed: close this and try again.")]
    Refused,
    #[error("Someone you chose is not on Signal.")]
    Unregistered,
    #[error("Couldn't reach Signal. Check your connection and try again.")]
    Unreachable,
    #[error("That didn't work. Check your connection and try again.")]
    Failed,
}

impl From<ErrorKind> for GroupFailure {
    fn from(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::RateLimited => Self::RateLimited,
            ErrorKind::User => Self::Refused,
            ErrorKind::Unregistered => Self::Unregistered,
            ErrorKind::Unreachable | ErrorKind::Timeout | ErrorKind::Io => Self::Unreachable,
            _ => Self::Failed,
        }
    }
}

fn failure(what: &'static str, error: &crate::error::Error) -> GroupFailure {
    log::error!("{what} failed: {:?}", error.kind);
    error.kind.into()
}

/// Past the character limit, or the byte limit that bounds a single character's growth.
fn too_long(text: &str, max: usize, max_bytes: usize) -> bool {
    graphemes(text).count() > max || text.len() > max_bytes
}

fn title_of(text: &str) -> Result<String, GroupFailure> {
    let title = normalize_group_title(text);
    if title.is_empty() {
        Err(GroupFailure::NoName)
    } else if too_long(&title, MAX_TITLE_GRAPHEMES, MAX_TITLE_BYTES) {
        Err(GroupFailure::NameTooLong)
    } else {
        Ok(title)
    }
}

/// `change` as it is sent.
fn tidied(change: &GroupChange) -> Result<GroupChange, GroupFailure> {
    let mut sent = change.clone();
    if let Some(title) = &mut sent.title {
        *title = title_of(title)?;
    }
    if let Some(description) = &mut sent.description {
        let tidy = normalize_group_description(description);
        if too_long(tidy, MAX_DESCRIPTION_GRAPHEMES, MAX_DESCRIPTION_BYTES) {
            return Err(GroupFailure::DescriptionTooLong);
        }
        *description = tidy.to_owned();
    }
    Ok(sent)
}

fn group(app: &App, chat: &ConversationId) -> Option<Rc<Conversation>> {
    let conversations = app.stores.conversations.get();
    conversations
        .get(chat)
        .filter(|c| c.kind == ConversationKind::Group)
        .cloned()
}

/// The backend announces a left group itself; this only makes sure of it. A left group is
/// read-only, so a draft for it could never be sent.
pub(super) fn mark_left(app: &App, chat: &ConversationId) {
    app.stores.local.update(|l| l.set_draft(chat, ""));
    let Some(held) = group(app, chat).filter(|g| !g.left) else {
        return;
    };
    let me = app.self_id();
    let mut left = Rc::unwrap_or_clone(held);
    left.member_ids.retain(|m| Some(m) != me.as_ref());
    left.admin_ids.retain(|m| Some(m) != me.as_ref());
    left.left = true;
    app.stores.conversations.update(|c| c.upsert(left));
}

/// Whether our role allows `change`: details and adding follow the group's rules, everything else
/// is for admins. Approving a request is an admin's even where members may add.
fn allows(app: &App, chat: &ConversationId, change: &GroupChange) -> bool {
    let (Some(group), Some(me)) = (group(app, chat), app.self_id()) else {
        return false;
    };
    // Leaving is the way out, as it hands the group on; removing or demoting yourself skips that.
    if change.remove_members.contains(&me) || change.remove_admins.contains(&me) {
        return false;
    }
    let approves = group
        .requesting_member_ids
        .as_ref()
        .is_some_and(|asking| change.add_members.iter().any(|m| asking.contains(m)));
    let admin = !change.remove_members.is_empty()
        || !change.add_admins.is_empty()
        || !change.remove_admins.is_empty()
        || change.link.is_some()
        || change.reset_link
        || change.who_adds_members.is_some()
        || change.who_edits_details.is_some()
        || change.who_sends.is_some()
        || approves;
    let details = change.title.is_some() || change.description.is_some() || change.avatar.is_some();
    let (group, me) = (Some(&*group), Some(&me));
    (!admin || can_manage_group(group, me))
        && (!details || can_edit_group_info(group, me))
        && (change.add_members.is_empty() || can_add_members(group, me))
}

async fn leave_now(
    app: &App,
    chat: &ConversationId,
    new_admins: Vec<ContactId>,
) -> Result<(), GroupFailure> {
    let group = group(app, chat)
        .filter(|g| !g.left)
        .ok_or(GroupFailure::NotAllowed)?;
    let me = app.self_id();
    let needs_admin = must_choose_new_admin(Some(&group), me.as_ref());
    let chosen: Vec<ContactId> = new_admins
        .into_iter()
        .filter(|m| group.member_ids.contains(m) && Some(m) != me.as_ref())
        .collect();
    if needs_admin && chosen.is_empty() {
        return Err(GroupFailure::NeedsAdmin);
    }
    let chosen = if needs_admin { &chosen[..] } else { &[] };
    app.backend
        .leave_group(chat, chosen)
        .await
        .map_err(|error| failure("leaving a group", &error))?;
    mark_left(app, chat);
    Ok(())
}

struct Inner {
    app: Rc<App>,
    queues: RefCell<HashMap<ConversationId, Queue>>,
}

#[derive(Clone)]
pub struct GroupService(Rc<Inner>);

impl fmt::Debug for GroupService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroupService").finish_non_exhaustive()
    }
}

impl GroupService {
    pub fn new(app: Rc<App>) -> Self {
        Self(Rc::new(Inner {
            app,
            queues: RefCell::default(),
        }))
    }

    /// Whether the backend can edit, make and leave groups.
    pub fn available(&self) -> bool {
        self.0.app.can(Feature::Groups)
    }

    pub fn allows(&self, chat: &ConversationId, change: &GroupChange) -> bool {
        allows(&self.0.app, chat, change)
    }

    /// Runs `task` once what was queued before it for this group is done.
    fn enqueue<F>(
        &self,
        chat: &ConversationId,
        task: F,
    ) -> impl Future<Output = Result<(), GroupFailure>> + use<F>
    where
        F: Future<Output = Result<(), GroupFailure>> + 'static,
    {
        let (tell, told) = oneshot::channel();
        let mut queues = self.0.queues.borrow_mut();
        queues.retain(|_, queue| queue.is_busy());
        queues
            .entry(chat.clone())
            .or_insert_with(|| Queue::new(&self.0.app.runtime))
            .push("changing a group", async move {
                // Nobody has to be waiting.
                let _ = tell.send(task.await);
                Ok(())
            });
        async move { told.await.unwrap_or(Err(GroupFailure::Failed)) }
    }

    /// Applies `change`; by the time it answers the group and its timeline have been updated.
    pub fn update(
        &self,
        chat: &ConversationId,
        change: GroupChange,
    ) -> impl Future<Output = Result<(), GroupFailure>> + use<> {
        let checked = if !self.available() {
            Err(GroupFailure::CannotChange)
        } else if !self.allows(chat, &change) {
            Err(GroupFailure::NotAllowed)
        } else {
            tidied(&change)
        };
        let queued = checked.map(|sent| {
            let (app, of) = (Rc::clone(&self.0.app), chat.clone());
            self.enqueue(chat, async move {
                // Checked again now that it is our turn: the change before may have changed our
                // role.
                if !allows(&app, &of, &change) {
                    return Err(GroupFailure::NotAllowed);
                }
                app.backend
                    .update_group(&of, sent)
                    .await
                    .map_err(|error| failure("a group update", &error))
            })
        });
        async move { queued?.await }
    }

    /// Makes a group with us as its admin.
    pub fn create(
        &self,
        group: NewGroup,
    ) -> impl Future<Output = Result<ConversationId, GroupFailure>> + use<> {
        let app = Rc::clone(&self.0.app);
        async move {
            if !app.can(Feature::Groups) {
                return Err(GroupFailure::CannotMake);
            }
            let title = title_of(&group.title)?;
            let made = app
                .backend
                .create_group(NewGroup { title, ..group })
                .await
                .map_err(|error| failure("creating a group", &error))?;
            let id = made.id.clone();
            app.stores.conversations.update(|c| c.upsert(made));
            // Our own doing, not someone writing to us: no request to answer.
            let now = app.runtime.now();
            app.stores.local.update(|l| l.mark_accepted(&id, now));
            Ok(id)
        }
    }

    /// Leaves a group; the chat stays, read-only. The last admin names who takes over.
    pub fn leave(
        &self,
        chat: &ConversationId,
        new_admins: Vec<ContactId>,
    ) -> impl Future<Output = Result<(), GroupFailure>> + use<> {
        let queued = if self.available() {
            let (app, of) = (Rc::clone(&self.0.app), chat.clone());
            Ok(self.enqueue(chat, async move { leave_now(&app, &of, new_admins).await }))
        } else {
            Err(GroupFailure::CannotLeave)
        };
        async move { queued?.await }
    }
}
