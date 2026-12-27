//! Who may do what in a group. Each change goes out as it is picked, and the old one stays on
//! screen until Signal agrees.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::GroupChange;
use snowdrop_domain::ConversationId;
use snowdrop_domain::conversation::GroupPermission;

use super::{Access, Doing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    AddMembers,
    EditDetails,
    SendMessages,
}

impl Rule {
    pub const ALL: [Self; 3] = [Self::AddMembers, Self::EditDetails, Self::SendMessages];

    pub const fn label(self) -> &'static str {
        match self {
            Self::AddMembers => "Who can add members",
            Self::EditDetails => "Who can edit group info",
            Self::SendMessages => "Who can send messages",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::AddMembers => "Choose who can add members to this group.",
            Self::EditDetails => {
                "Choose who can edit the group name, photo, description and disappearing messages \
                 timer."
            }
            Self::SendMessages => {
                "Choose who can send messages to the group. Everyone can still read them."
            }
        }
    }
}

/// All there is to see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rules {
    /// In the order of [`Rule::ALL`].
    pub now: [GroupPermission; 3],
    /// Why nothing can be changed, if that will last.
    pub locked: Option<&'static str>,
    pub can_change: bool,
    /// The one that is being changed.
    pub changing: Option<Rule>,
}

pub struct GroupRules {
    app: Rc<Snowdrop>,
    chat: ConversationId,
    changing: Cell<Option<Rule>>,
    pub doing: Doing,
}

impl fmt::Debug for GroupRules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroupRules").finish_non_exhaustive()
    }
}

impl GroupRules {
    pub fn new(app: &Rc<Snowdrop>, chat: &ConversationId) -> Self {
        Self {
            app: Rc::clone(app),
            chat: chat.clone(),
            changing: Cell::default(),
            doing: Doing::default(),
        }
    }

    /// `None`: the group is gone.
    pub fn shown(&self) -> Option<Rules> {
        let access = Access::of(&self.app, &self.chat)?;
        let rules = access.group.permissions;
        let locked = if !access.can_manage {
            Some("Only admins can change these.")
        } else if rules.is_none() {
            Some(
                "Signal hasn’t shared this group’s permissions yet, so they can’t be changed from \
                 here.",
            )
        } else {
            None
        };
        Some(Rules {
            now: rules.map_or([GroupPermission::EveryMember; 3], |rules| {
                [rules.add_member, rules.edit_details, rules.send_messages]
            }),
            locked,
            can_change: locked.is_none() && !self.doing.is_busy(),
            changing: self.changing.get().filter(|_| self.doing.is_busy()),
        })
    }

    pub fn change(&self, rule: Rule, to: GroupPermission) {
        if !self.doing.is_busy() {
            self.changing.set(Some(rule));
        }
        let same = GroupChange::default();
        let to = Some(to);
        let change = match rule {
            Rule::AddMembers => GroupChange {
                who_adds_members: to,
                ..same
            },
            Rule::EditDetails => GroupChange {
                who_edits_details: to,
                ..same
            },
            Rule::SendMessages => GroupChange {
                who_sends: to,
                ..same
            },
        };
        let work = || self.app.groups.update(&self.chat, change);
        self.doing.run(&self.app, work, |()| {});
    }
}
