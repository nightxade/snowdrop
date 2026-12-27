//! Where something that is dragged lands: a chat on the rail or in a category, a tile of the
//! rail between others or in one of them.

use snowdrop_app::Snowdrop;
use snowdrop_app::actions::Action;
use snowdrop_core::stores::spaces::CategoryId;
use snowdrop_core::stores::ui::{Place, ToastKind};
use snowdrop_domain::ConversationId;

use crate::rail::Tile;

/// The part of a tile, around its middle, where another one is put into it.
const INSIDE: f64 = 0.5;

/// A chat was dropped on the tile of a place. Where it is already, nothing happens: it keeps its
/// category.
pub fn drop_on_place(app: &Snowdrop, chat: &ConversationId, place: &Place) {
    let (action, says) = {
        let spaces = app.spaces.get();
        let before = spaces.data().space_of(chat).map(|space| &space.id);
        match place {
            Place::Home if before.is_none() => return,
            Place::Home => (
                Action::Unfile(chat.clone()),
                "Moved back to Home".to_owned(),
            ),
            Place::Space(space) if before == Some(space) => return,
            Place::Space(space) => {
                let Some(space) = spaces.data().get(space) else {
                    return;
                };
                (
                    Action::File(chat.clone(), space.id.clone()),
                    format!("Moved to {}", space.name),
                )
            }
        }
    };
    app.act(action);
    app.tell(ToastKind::Success, says);
}

/// A chat was dropped in a category, before the row at `at` of those it shows. Closed, it does
/// not show all of its chats.
pub fn drop_in_category(
    app: &Snowdrop,
    chat: &ConversationId,
    category: &CategoryId,
    shown: &[ConversationId],
    at: usize,
) {
    let index = {
        let spaces = app.spaces.get();
        let mut categories = spaces.data().all().flat_map(|space| &space.categories);
        let Some(category) = categories.find(|c| c.id == *category) else {
            return;
        };
        index_in(&category.chats, shown, at, chat)
    };
    app.spaces.update(|s| s.move_chat(chat, category, index));
}

/// Among rows with these middles, the place something at `y` goes to.
pub fn row_at(middles: &[f64], y: f64) -> usize {
    let below = middles.iter().position(|middle| y < *middle);
    below.unwrap_or(middles.len())
}

/// The place in all of a category, once the dragged chat is taken out of it.
fn index_in(
    all: &[ConversationId],
    shown: &[ConversationId],
    at: usize,
    dragged: &ConversationId,
) -> usize {
    let position = |chat: &ConversationId| all.iter().position(|c| c == chat);
    let index = shown.get(at).and_then(position).unwrap_or(all.len());
    let is_before = position(dragged).is_some_and(|from| from < index);
    index - usize::from(is_before)
}

/// A tile of the rail that is dragged, among the places the tiles had when that began.
#[derive(Clone, Debug)]
pub struct RailDrag {
    /// The top and the height of each.
    spots: Vec<(f64, f64)>,
    from: usize,
    /// A folder goes into nothing.
    is_space: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    /// Between others: it is then at this place.
    At(usize),
    /// Into the tile there: they make a folder, or it joins that one.
    In(usize),
}

impl RailDrag {
    pub fn new(spots: Vec<(f64, f64)>, from: usize, is_space: bool) -> Self {
        Self {
            spots,
            from,
            is_space,
        }
    }

    /// With the tile moved by so much.
    pub fn moved(&self, by: f64) -> Landing {
        let middle = |(top, height): (f64, f64)| top + height / 2.0;
        let Some(own) = self.spots.get(self.from) else {
            return Landing::At(self.from);
        };
        let center = middle(*own) + by;
        let away = |spot: &(f64, f64)| (middle(*spot) - center).abs();
        let nearest = self.spots.iter().enumerate();
        let nearest = nearest.min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)));
        let Some((over, spot)) = nearest else {
            return Landing::At(self.from);
        };
        let is_inside = away(spot) <= spot.1 * INSIDE / 2.0;
        if self.is_space && over != self.from && is_inside {
            Landing::In(over)
        } else {
            Landing::At(over)
        }
    }

    /// The order the tiles are shown in meanwhile, by the places they had.
    pub fn order(&self, landing: Landing) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.spots.len()).collect();
        if let Landing::At(to) = landing {
            let own = order.remove(self.from);
            order.insert(to, own);
        }
        order
    }

    /// What it comes to, among the tiles there are now.
    pub fn land(&self, landing: Landing, tiles: &[Tile]) -> Option<Action> {
        match landing {
            Landing::At(to) => (to != self.from).then_some(Action::MoveOnRail(self.from, to)),
            Landing::In(target) => {
                let Tile::Space(space) = tiles.get(self.from)? else {
                    return None;
                };
                let with = match tiles.get(target)? {
                    Tile::Space(space) => &space.id,
                    Tile::Folder(folder) => &folder.spaces.first()?.id,
                };
                Some(Action::PutTogether {
                    space: space.id.clone(),
                    with: with.clone(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chats(names: &str) -> Vec<ConversationId> {
        let names = names.chars().map(|name| name.to_string());
        names.map(|name| ConversationId::group(&name)).collect()
    }

    #[test]
    fn a_row_goes_before_the_first_one_whose_middle_is_below() {
        let middles = [10.0, 30.0, 50.0];
        for (y, at) in [(5.0, 0), (31.0, 2), (99.0, 3)] {
            assert_eq!(row_at(&middles, y), at);
        }
        assert_eq!(row_at(&[], 99.0), 0);
    }

    #[test]
    fn the_place_in_a_category_is_counted_without_the_dragged_chat() {
        #[track_caller]
        fn lands(shown: &str, at: usize, dragged: &str, index: usize) {
            let dragged = &chats(dragged)[0];
            assert_eq!(index_in(&chats("abcd"), &chats(shown), at, dragged), index);
        }
        lands("abcd", 3, "a", 2);
        lands("abcd", 1, "d", 1);
        // From another category.
        lands("abcd", 4, "x", 4);
        // Closed, with only one showing.
        lands("c", 0, "x", 2);
    }

    /// Three tiles of 56 px, from 100 on.
    fn tiles(from: usize, is_space: bool) -> RailDrag {
        let spots = [100.0, 156.0, 212.0].map(|top| (top, 56.0));
        RailDrag::new(spots.into(), from, is_space)
    }

    #[test]
    fn a_space_goes_into_a_tile_only_around_its_middle() {
        let drag = tiles(0, true);
        for (by, landing) in [
            (0.0, Landing::At(0)),
            (20.0, Landing::At(0)),
            // Just past the edge of the next one, and just before the one after.
            (30.0, Landing::At(1)),
            (56.0, Landing::In(1)),
            (68.0, Landing::In(1)),
            (80.0, Landing::At(1)),
            (112.0, Landing::In(2)),
            (900.0, Landing::At(2)),
            (-900.0, Landing::At(0)),
        ] {
            assert_eq!(drag.moved(by), landing, "{by}");
        }
    }

    #[test]
    fn a_folder_goes_into_nothing() {
        assert_eq!(tiles(0, false).moved(56.0), Landing::At(1));
    }

    #[test]
    fn the_others_make_room_unless_it_goes_into_one() {
        let drag = tiles(2, true);
        assert_eq!(drag.order(Landing::At(0)), [2, 0, 1]);
        assert_eq!(drag.order(Landing::At(2)), [0, 1, 2]);
        assert_eq!(drag.order(Landing::In(0)), [0, 1, 2]);
    }
}
