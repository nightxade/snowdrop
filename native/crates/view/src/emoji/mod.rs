//! The emoji to pick from: which there are for a search and a skin tone, and the one in hand. The
//! user's own are in their collection.

mod card;
mod collection;
mod list;

use list::{EMOJI, Known};

pub use card::{CardView, EmojiCard};
pub use collection::{Collection, KINDS, NotAnEmoji};

/// The tones a hand can have, by what a screen reader calls them. The first is none of them.
const TONES: [(&str, &str); 6] = [
    ("✋", ""),
    ("✋🏻", "Light skin tone"),
    ("✋🏼", "Medium-light skin tone"),
    ("✋🏽", "Medium skin tone"),
    ("✋🏾", "Medium-dark skin tone"),
    ("✋🏿", "Dark skin tone"),
];

/// Where there is no picture for this one there is none for the flag of any country.
const A_FLAG: &str = "🇪🇺";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
    /// In the chosen skin tone.
    pub text: &'static str,
    pub label: &'static str,
}

/// The emoji of one kind that were found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub label: &'static str,
    /// Which rows are its own: from this one, up to the next group's.
    pub first_row: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// A row, and a place in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub row: usize,
    pub column: usize,
}

#[derive(Debug)]
pub struct EmojiPicker {
    /// The ones that can be drawn here.
    drawn: Vec<&'static Known>,
    columns: usize,
    tone: usize,
    search: String,
    groups: Vec<Group>,
    rows: Vec<Vec<Emoji>>,
    in_hand: Option<Cell>,
}

impl EmojiPicker {
    /// `is_drawn` says whether there is a picture for an emoji.
    pub fn new(columns: usize, is_drawn: impl Fn(&str) -> bool) -> Self {
        let mut this = Self {
            drawn: drawn(is_drawn),
            columns,
            tone: 0,
            search: String::new(),
            groups: Vec::new(),
            rows: Vec::new(),
            in_hand: None,
        };
        this.find();
        this
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn rows(&self) -> &[Vec<Emoji>] {
        &self.rows
    }

    /// What is said in place of the emoji when there are none.
    pub fn nothing(&self) -> Option<String> {
        let nothing = self.rows.is_empty();
        nothing.then(|| format!("No emoji match “{}”", self.search))
    }

    /// The first that is found is in hand at once.
    pub fn search(&mut self, text: &str) {
        if text == self.search {
            return;
        }
        text.clone_into(&mut self.search);
        self.in_hand = (!text.is_empty()).then(Cell::default);
        self.find();
    }

    // The skin tone

    /// A hand in the tone there is.
    pub fn tone(&self) -> &'static str {
        TONES[self.tone].0
    }

    /// What the next press changes it to, if that is a tone.
    pub fn next_tone(&self) -> Option<&'static str> {
        let label = TONES[(self.tone + 1) % TONES.len()].1;
        (!label.is_empty()).then_some(label)
    }

    pub fn change_tone(&mut self) {
        self.tone = (self.tone + 1) % TONES.len();
        self.in_hand = self.in_hand.map(|_| Cell::default());
        self.find();
    }

    // The one in hand

    pub fn in_hand(&self) -> Option<Cell> {
        self.in_hand.filter(|cell| self.at(*cell).is_some())
    }

    pub fn at(&self, cell: Cell) -> Option<&Emoji> {
        self.rows.get(cell.row)?.get(cell.column)
    }

    pub fn take(&mut self, cell: Cell) {
        self.in_hand = Some(cell);
    }

    pub fn let_go(&mut self) {
        self.in_hand = None;
    }

    /// Goes on to the one beside it, and over the end of a row into the next one.
    pub fn go(&mut self, way: Way) {
        let to = match self.in_hand {
            Some(from) => self.beside(from, way).unwrap_or(from),
            None => Cell::default(),
        };
        self.in_hand = Some(to);
    }

    fn beside(&self, Cell { row, column }: Cell, way: Way) -> Option<Cell> {
        let last_of = |row: usize| self.rows.get(row)?.len().checked_sub(1);
        let cell = |row, column| Some(Cell { row, column });
        match way {
            Way::Left if column > 0 => cell(row, column - 1),
            Way::Left => {
                let above = row.checked_sub(1)?;
                cell(above, last_of(above)?)
            }
            Way::Right if column < last_of(row)? => cell(row, column + 1),
            Way::Right => last_of(row + 1).and_then(|_| cell(row + 1, 0)),
            // A shorter row ends before the one above or below it.
            Way::Up => {
                let above = row.checked_sub(1)?;
                cell(above, column.min(last_of(above)?))
            }
            Way::Down => cell(row + 1, column.min(last_of(row + 1)?)),
        }
    }

    fn find(&mut self) {
        self.groups.clear();
        self.rows.clear();
        let found = found(&self.drawn, &self.search);
        for (group, label) in list::GROUPS.iter().enumerate() {
            let own: Vec<Emoji> = found
                .iter()
                .filter(|known| known.group == group)
                .map(|known| known.in_tone(self.tone))
                .collect();
            if own.is_empty() {
                continue;
            }
            self.groups.push(Group {
                label,
                first_row: self.rows.len(),
            });
            self.rows
                .extend(own.chunks(self.columns).map(<[Emoji]>::to_vec));
        }
    }
}

/// The best match first. Without a search it is all of them, as they are.
fn found(emoji: &[&'static Known], search: &str) -> Vec<&'static Known> {
    if search.is_empty() {
        return emoji.to_vec();
    }
    let search = search.to_lowercase();
    let search = search.trim();
    let mut found: Vec<(usize, &Known)> = emoji
        .iter()
        .map(|known| (known.fits(search), *known))
        .filter(|(fits, _)| *fits > 0)
        .collect();
    found.sort_by_key(|(fits, _)| std::cmp::Reverse(*fits));
    found.into_iter().map(|(_, known)| known).collect()
}

/// A system draws the emoji up to some version of Unicode, and flags or no flags. Whether it does
/// is asked for one of each version, which is taken to answer for the others.
fn drawn(is_drawn: impl Fn(&str) -> bool) -> Vec<&'static Known> {
    let mut one_of_each: Vec<&Known> = Vec::new();
    for known in EMOJI.iter() {
        if one_of_each.iter().all(|one| one.since != known.since) {
            one_of_each.push(known);
        }
    }
    one_of_each.sort_by_key(|known| std::cmp::Reverse(known.since));
    let newest = one_of_each
        .iter()
        .find(|known| is_drawn(known.text))
        // Nothing can be drawn, or it cannot be told.
        .or(one_of_each.first())
        .map(|known| known.since);
    let flags = is_drawn(A_FLAG);
    EMOJI
        .iter()
        .filter(|known| Some(known.since) <= newest && (flags || !known.is_country))
        .collect()
}
