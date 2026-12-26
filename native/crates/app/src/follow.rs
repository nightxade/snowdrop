//! The chat the user has open stays open when it is moved to another space or out of its space,
//! and the place it is now in shows it as its open chat, so that going there finds it selected.

use std::cell::RefCell;

use snowdrop_core::services::Stores;
use snowdrop_core::stores::spaces::{Spaces, SpacesData};
use snowdrop_core::stores::ui::Place;
use snowdrop_core::{Store, Subscription};
use snowdrop_domain::ConversationId;
use snowdrop_domain::ids::ConversationKind;

fn place_of(spaces: &SpacesData, chat: &ConversationId) -> Place {
    let space = spaces.space_of(chat);
    space.map_or(Place::Home, |space| Place::Space(space.id.clone()))
}

pub fn open_chat_follows_its_space(stores: &Stores, spaces: &Store<Spaces>) -> Subscription {
    let before = RefCell::new(spaces.get().data().clone());
    let stores = stores.clone();
    spaces.watch(
        |spaces| spaces.data().clone(),
        move |now| {
            let was = before.replace(now.clone());
            let (open, place) = {
                let ui = stores.ui.get();
                let Some(open) = ui.selected().cloned() else {
                    return;
                };
                (open, ui.place().clone())
            };
            // A direct chat is always in Home, whatever space it is also filed in.
            let kind = stores.conversations.get().get(&open).map(|c| c.kind);
            if kind != Some(ConversationKind::Group) {
                return;
            }
            let to = place_of(now, &open);
            if to != place_of(&was, &open) && to != place {
                stores.ui.update(|ui| ui.remember_conversation(&open, to));
            }
        },
    )
}
