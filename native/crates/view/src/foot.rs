//! What stands below the messages: the composer, or why there is none.

use std::fmt;
use std::rc::Rc;

use snowdrop_app::Snowdrop;
use snowdrop_core::{Store, Subscription};
use snowdrop_domain::ConversationId;
use snowdrop_domain::contact::format_phone;
use snowdrop_domain::groups::can_send_to_group;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message_requests::MessageRequestState;

use crate::face::Face;
use crate::look::Look;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Foot {
    Composer,
    /// Someone the user has not answered yet, or has blocked.
    Request(Request),
    /// The user has left the group.
    Left,
    /// Only the admins of the group write there.
    AdminsOnly,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub blocked: bool,
    pub face: Face,
    pub name: String,
    /// The number of a person, or how many are in a group.
    pub detail: Option<String>,
    /// What accepting or unblocking does.
    pub about: String,
}

/// Quiet about whom.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("blocked", &self.blocked)
            .finish_non_exhaustive()
    }
}

impl Foot {
    pub fn of(app: &Snowdrop, chat: &ConversationId) -> Option<Self> {
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let conversation = look.conversations.get(chat)?;
        let state = look.request_state(chat);
        if state == MessageRequestState::Accepted {
            let me = look.session.self_id();
            return Some(if conversation.left {
                Self::Left
            } else if can_send_to_group(Some(conversation.as_ref()), me) {
                Self::Composer
            } else {
                Self::AdminsOnly
            });
        }
        let is_group = conversation.kind == ConversationKind::Group;
        let peer = look.peer(conversation);
        let name = peer.map_or(&conversation.title, |peer| &peer.name).clone();
        let blocked = state == MessageRequestState::Blocked;
        let number = peer.and_then(|peer| peer.number.as_deref());
        Some(Self::Request(Request {
            blocked,
            face: Face::of_chat(&look, conversation),
            detail: if is_group {
                let count = conversation.member_ids.len();
                let s = if count == 1 { "" } else { "s" };
                Some(format!("Group · {count} member{s}"))
            } else {
                number.filter(|number| *number != name).map(format_phone)
            },
            about: about(blocked, is_group, &name),
            name,
        }))
    }

    /// Kept up to date, until the subscriptions are dropped.
    pub fn follow(
        app: &Rc<Snowdrop>,
        chat: &ConversationId,
    ) -> (Store<Option<Self>>, Vec<Subscription>) {
        let foot = Store::new(Self::of(app, chat));
        let draws = || {
            let (app, chat, foot) = (Rc::downgrade(app), chat.clone(), foot.clone());
            move || {
                let Some(app) = app.upgrade() else { return };
                let now = Self::of(&app, &chat);
                let changed = *foot.get() != now;
                if changed {
                    foot.update(|foot| *foot = now);
                }
            }
        };
        let stores = &app.stores;
        let watching = vec![
            stores.conversations.subscribe(draws()),
            stores.contacts.subscribe(draws()),
            stores.local.subscribe(draws()),
            stores.session.subscribe(draws()),
        ];
        (foot, watching)
    }
}

fn about(blocked: bool, is_group: bool, name: &str) -> String {
    match (blocked, is_group) {
        (true, true) => {
            "Unblock this group and share your name and photo with its members? You won't receive \
             any messages until you unblock them."
        }
        (true, false) => {
            return format!(
                "Let {name} message you and share your name and photo with them? You won't \
                 receive any messages until you unblock them."
            );
        }
        (false, true) => {
            "Nobody you know is in this group. If you accept, its members will see your name and \
             photo, and will know when you've read their messages."
        }
        (false, false) => {
            "If you accept, they will see your name and photo, and will know when you've read \
             their messages. Photos and files from them stay hidden until you do."
        }
    }
    .to_owned()
}
