//! The link that others join a group with.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::GroupChange;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::GroupLinkMode;

use super::{Access, Doing};

/// All there is to see.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkView {
    /// None while it is off.
    pub link: Option<String>,
    /// How others join by it, if the user set that here: signal-cli does not tell.
    pub mode: Option<GroupLinkMode>,
    /// Nothing can be changed, or not now.
    pub is_locked: bool,
}

impl fmt::Debug for LinkView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkView").finish_non_exhaustive()
    }
}

/// Only admins change anything.
pub struct GroupLink {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    mode: Rc<Cell<Option<GroupLinkMode>>>,
    pub doing: Doing,
}

impl fmt::Debug for GroupLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroupLink").finish_non_exhaustive()
    }
}

impl GroupLink {
    pub fn new(app: &Rc<Snowdrop>, chat: &ConversationId) -> Self {
        Self {
            app: Rc::clone(app),
            chat: chat.clone(),
            mode: Rc::default(),
            doing: Doing::default(),
        }
    }

    /// `None`: the group is gone.
    pub fn shown(&self) -> Option<LinkView> {
        let access = Access::of(&self.app, &self.chat)?;
        Some(LinkView {
            link: access.group.invite_link.clone(),
            mode: self.mode.get(),
            is_locked: !access.can_manage || self.doing.is_busy(),
        })
    }

    /// Turned on again it is as it was set before.
    pub fn turn(&self, on: bool) {
        let mode = self.mode.get().filter(|_| on);
        let usual = if on {
            GroupLinkMode::On
        } else {
            GroupLinkMode::Off
        };
        self.set(mode.unwrap_or(usual));
    }

    pub fn set(&self, mode: GroupLinkMode) {
        let change = GroupChange {
            link: Some(mode),
            ..GroupChange::default()
        };
        let kept = Rc::clone(&self.mode);
        let work = || self.app.groups.update(&self.chat, change);
        self.doing.run(&self.app, work, move |()| {
            if mode != GroupLinkMode::Off {
                kept.set(Some(mode));
            }
        });
    }

    /// Has the group get another link; `then` once it did.
    pub fn reset(&self, then: impl FnOnce() + 'static) {
        let change = GroupChange {
            reset_link: true,
            ..GroupChange::default()
        };
        let work = || self.app.groups.update(&self.chat, change);
        self.doing.run(&self.app, work, move |()| then());
    }
}
