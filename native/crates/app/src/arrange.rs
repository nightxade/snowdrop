//! What the dialogs about spaces, folders and categories do once the user is done with them.

use std::fmt;

use indexmap::IndexSet;
use snowdrop_core::stores::spaces::{
    CategoryId, FolderId, Hue, SpaceId, SpaceInput, SpacePatch, Spaces,
};
use snowdrop_core::stores::ui::Place;
use snowdrop_domain::ConversationId;

use crate::Snowdrop;

/// A space as the user has it in a dialog.
#[derive(Clone, PartialEq, Eq)]
pub struct SpaceDraft {
    pub name: String,
    /// Empty for its initials.
    pub emoji: String,
    pub hue: Hue,
    /// In the order they were picked.
    pub chats: IndexSet<ConversationId>,
}

impl fmt::Debug for SpaceDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpaceDraft").finish_non_exhaustive()
    }
}

impl Snowdrop {
    /// Makes a space and goes there, to the first of its chats.
    pub fn create_space(&self, draft: &SpaceDraft) {
        let chats: Vec<_> = draft.chats.iter().cloned().collect();
        let input = SpaceInput {
            name: &draft.name,
            emoji: Some(&draft.emoji),
            hue: Some(draft.hue.get().into()),
            chats: &chats,
        };
        let place = Place::Space(self.spaces.update(|s| s.create_space(&input)));
        self.stores.ui.update(|ui| match chats.first() {
            Some(first) => ui.select_conversation(first, Some(place)),
            None => ui.select_place(place),
        });
    }

    /// `before` is what was in the space when the dialog opened. Only what the user changed about
    /// that is done: a chat filed in another space since is left there.
    pub fn edit_space(&self, id: &SpaceId, before: &IndexSet<ConversationId>, draft: &SpaceDraft) {
        let patch = SpacePatch {
            name: Some(&draft.name),
            emoji: Some(&draft.emoji),
            hue: Some(draft.hue.get().into()),
            muted: None,
        };
        let is_here = |spaces: &Spaces, chat: &ConversationId| {
            let space = spaces.data().space_of(chat);
            space.is_some_and(|space| space.id == *id)
        };
        self.spaces.update(|spaces| {
            spaces.update_space(id, &patch);
            for chat in before.difference(&draft.chats) {
                if is_here(spaces, chat) {
                    spaces.unassign(chat);
                }
            }
            for chat in draft.chats.difference(before) {
                spaces.assign(chat, id, None);
            }
        });
    }

    /// Its chats return to Home. The one that was open there stays open, in Home.
    pub fn delete_space(&self, id: &SpaceId) {
        self.stores.ui.update(|ui| {
            if *ui.place() == Place::Space(id.clone()) {
                match ui.selected().cloned() {
                    Some(open) => ui.select_conversation(&open, Some(Place::Home)),
                    None => ui.select_place(Place::Home),
                }
            }
        });
        self.spaces.update(|s| s.delete_space(id));
        self.stores.ui.update(|ui| ui.forget_space(id));
    }

    pub fn edit_folder(&self, id: &FolderId, name: &str, hue: Option<Hue>) {
        self.spaces.update(|spaces| {
            spaces.rename_folder(id, name);
            spaces.set_folder_hue(id, hue.map(|hue| hue.get().into()));
        });
    }

    /// Renames a category, or adds one.
    pub fn save_category(&self, space: &SpaceId, category: Option<&CategoryId>, name: &str) {
        self.spaces.update(|spaces| match category {
            Some(category) => spaces.rename_category(space, category, name),
            None => {
                spaces.add_category(space, name);
            }
        });
    }
}
