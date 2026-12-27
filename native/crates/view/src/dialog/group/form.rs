//! The name, the photo and the description of a group.

use std::fmt;

use snowdrop_app::Snowdrop;
use snowdrop_core::backend::{GroupChange, Media};
use snowdrop_domain::ConversationId;
use snowdrop_domain::color::{color_for_id, initials_for};
use snowdrop_domain::groups::{
    MAX_DESCRIPTION_BYTES, MAX_DESCRIPTION_GRAPHEMES, MAX_TITLE_BYTES, MAX_TITLE_GRAPHEMES,
    normalize_group_description, normalize_group_title,
};
use snowdrop_domain::profile::FieldLimit;
use snowdrop_domain::text::{graphemes, truncate_to_limits};

use super::Access;
use crate::face::{Face, Shape};
use crate::look::Look;

/// How many characters a text can still get. Told only once that is close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    pub count: usize,
    /// Hardly any.
    pub is_little: bool,
}

impl Left {
    /// Of characters or bytes, whichever run out first.
    pub(crate) fn within(text: &str, limit: FieldLimit) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let characters = limit.graphemes.saturating_sub(graphemes(text).count());
        let bytes = limit.bytes.saturating_sub(text.len());
        let (count, most) = if bytes > characters {
            (characters, limit.graphemes)
        } else {
            (bytes, limit.bytes)
        };
        Self::close(count, most)
    }

    fn of(text: &str, most: usize) -> Option<Self> {
        Self::close(most.saturating_sub(graphemes(text).count()), most)
    }

    fn close(count: usize, most: usize) -> Option<Self> {
        (count <= most / 2).then_some(Self {
            count,
            is_little: count <= most / 4,
        })
    }
}

#[derive(Clone, Default)]
pub struct GroupForm {
    /// The group it changes, with the name and the description it had when the form opened. Only
    /// what the user changes of that is sent.
    edits: Option<(ConversationId, String, String)>,
    title: String,
    description: String,
    pub photo: Option<Media>,
}

impl fmt::Debug for GroupForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroupForm").finish_non_exhaustive()
    }
}

impl GroupForm {
    pub fn edit(app: &Snowdrop, chat: &ConversationId) -> Option<Self> {
        let group = Access::of(app, chat)?.group;
        let description = group.description.clone().unwrap_or_default();
        Some(Self {
            edits: Some((chat.clone(), group.title.clone(), description.clone())),
            title: group.title.clone(),
            description,
            photo: None,
        })
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    /// Keeps as much of it as a name can have.
    pub fn set_title(&mut self, typed: &str) {
        truncate_to_limits(typed, MAX_TITLE_BYTES, MAX_TITLE_GRAPHEMES).clone_into(&mut self.title);
    }

    pub fn set_description(&mut self, typed: &str) {
        truncate_to_limits(typed, MAX_DESCRIPTION_BYTES, MAX_DESCRIPTION_GRAPHEMES)
            .clone_into(&mut self.description);
    }

    pub fn title_left(&self) -> Option<Left> {
        Left::of(&self.title, MAX_TITLE_GRAPHEMES)
    }

    pub fn description_left(&self) -> Option<Left> {
        Left::of(&self.description, MAX_DESCRIPTION_GRAPHEMES)
    }

    pub fn has_name(&self) -> bool {
        !normalize_group_title(&self.title).is_empty()
    }

    /// What is different from what the group had.
    pub fn change(&self) -> GroupChange {
        let title = normalize_group_title(&self.title);
        let description = normalize_group_description(&self.description);
        let (old_title, old_description) = match &self.edits {
            Some((_, title, description)) => (&**title, &**description),
            None => ("", ""),
        };
        GroupChange {
            description: (description != normalize_group_description(old_description))
                .then(|| description.to_owned()),
            title: (title != normalize_group_title(old_title)).then_some(title),
            avatar: self.photo.clone(),
            ..GroupChange::default()
        }
    }

    /// What stands for the group until a photo is picked.
    pub fn face(&self, app: &Snowdrop) -> Face {
        let name = normalize_group_title(&self.title);
        let edited = self.edits.as_ref();
        let group = edited.and_then(|(chat, ..)| Some(Access::of(app, chat)?.group));
        let Some(group) = group else {
            let (initials, color) = if name.is_empty() {
                ("?", "new group")
            } else {
                (&*name, &*name)
            };
            return Face {
                initials: initials_for(initials),
                color: color_for_id(color),
                shape: Shape::Rounded,
                portrait: None,
            };
        };
        let look = Look::at(&app.app().runtime, &app.stores, &app.spaces);
        let called = if name.is_empty() { &group.title } else { &name };
        Face {
            initials: initials_for(called),
            ..Face::of_chat(&look, &group)
        }
    }
}
