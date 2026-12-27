//! Which rows are where. No widgets here: heights come from whoever asks.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

/// What stays still when the list changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor<K> {
    /// The end of the list is at the bottom of the view.
    End,
    /// The top of this row is `top` below the top of the view (above it, when negative).
    Row { key: K, top: f64 },
}

/// The window onto the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub height: f64,
    /// Rows are kept this far outside the view, so that scrolling finds them ready.
    pub margin: f64,
    /// Empty space above the first row and below the last.
    pub before: f64,
    pub after: f64,
    /// Where fewer rows than fit stand: at the top, or at the bottom like a chat.
    pub short_on_top: bool,
}

/// A row that should exist, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub index: usize,
    pub top: f64,
    pub height: f64,
}

/// The place of a list in its view.
#[derive(Clone, Debug)]
pub struct Places<K> {
    keys: Vec<K>,
    index: HashMap<K, usize>,
    /// Heights as last seen. A row never seen is taken to be of average height.
    heights: HashMap<K, f64>,
    anchor: Anchor<K>,
    rows: Vec<Row>,
    /// As it was when the rows were last placed.
    view: Option<View>,
}

/// What a row counts for before any has been measured.
const FIRST_GUESS: f64 = 60.0;

impl<K: Clone + Eq + Hash> Default for Places<K> {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            index: HashMap::new(),
            heights: HashMap::new(),
            anchor: Anchor::End,
            rows: Vec::new(),
            view: None,
        }
    }
}

impl<K: Clone + Eq + Hash> Places<K> {
    pub fn keys(&self) -> &[K] {
        &self.keys
    }

    pub fn index_of(&self, key: &K) -> Option<usize> {
        self.index.get(key).copied()
    }

    pub fn anchor(&self) -> &Anchor<K> {
        &self.anchor
    }

    /// The rows that should exist, from the last [`Self::place`].
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Replaces the rows. The reader stays on their row; if that is gone, on the nearest one that
    /// was in the list with it and still is.
    pub fn set_keys(&mut self, keys: Vec<K>) {
        let index: HashMap<K, usize> = keys
            .iter()
            .enumerate()
            .map(|(at, key)| (key.clone(), at))
            .collect();
        if let Anchor::Row { key, .. } = &self.anchor
            && !index.contains_key(key)
        {
            self.anchor = self.nearest_kept(&index);
        }
        self.heights.retain(|key, _| index.contains_key(key));
        self.keys = keys;
        self.index = index;
        self.guess_rows();
    }

    /// Where the rows probably are, until they are placed: the reader may move before that.
    fn guess_rows(&mut self) {
        self.rows.clear();
        let (Some(view), Some(last)) = (self.view, self.keys.len().checked_sub(1)) else {
            return;
        };
        let anchor = match &self.anchor {
            Anchor::Row { key, top } => self.index_of(key).map(|index| (index, *top)),
            Anchor::End => None,
        };
        let at_end = || (last, view.height - view.after - self.height(last));
        let (index, top) = anchor.unwrap_or_else(at_end);
        self.fill(view, index, top, &mut |places, at| places.height(at));
    }

    /// The first row still there after the lost one, else the last one before it.
    fn nearest_kept(&self, kept: &HashMap<K, usize>) -> Anchor<K> {
        let Anchor::Row { key, top } = &self.anchor else {
            return Anchor::End;
        };
        let Some(lost) = self.index_of(key) else {
            return Anchor::End;
        };
        let is_kept = |at: &usize| kept.contains_key(&self.keys[*at]);
        // A lost row takes no room any more, so what followed it moves up to its place.
        if let Some(at) = (lost + 1..self.keys.len()).find(is_kept) {
            return Anchor::Row {
                key: self.keys[at].clone(),
                top: *top,
            };
        }
        match (0..lost).rev().find(is_kept) {
            Some(at) => Anchor::Row {
                key: self.keys[at].clone(),
                top: top - self.height(at),
            },
            None => Anchor::End,
        }
    }

    pub fn set_anchor(&mut self, anchor: Anchor<K>) {
        self.anchor = anchor;
    }

    /// Forgets every height: the list became wider or narrower.
    pub fn forget_heights(&mut self) {
        self.heights.clear();
    }

    /// Moves the content up by `distance` (the reader scrolls down), or down if it is negative.
    pub fn scroll(&mut self, distance: f64) {
        // From the end there is only one way to go, and staying is what End means.
        if self.anchor == Anchor::End && distance >= 0.0 {
            return;
        }
        // The rows move too, so that scrolling again before they are next placed adds to this.
        self.rows.iter_mut().for_each(|row| row.top -= distance);
        self.hold_reading_place();
    }

    /// Holds whatever is at the top of the view, instead of the end or a row somewhere else.
    pub fn hold_reading_place(&mut self) {
        if let Some(row) = self.first_in_view() {
            self.anchor = Anchor::Row {
                key: self.keys[row.index].clone(),
                top: row.top,
            };
        }
    }

    fn first_in_view(&self) -> Option<Row> {
        self.rows
            .iter()
            .find(|row| row.top + row.height > 0.0)
            .or(self.rows.last())
            .copied()
    }

    /// Works out where the rows go. `measure` gives the height of a row that has to exist.
    pub fn place(&mut self, view: View, mut measure: impl FnMut(&K) -> f64) -> &[Row] {
        self.view = Some(view);
        self.rows.clear();
        if self.keys.is_empty() {
            return &self.rows;
        }
        let mut measure = |places: &mut Self, at: usize| places.measured(at, &mut measure);
        let last = self.keys.len() - 1;
        let start = match &self.anchor {
            Anchor::Row { key, top } => self.index_of(key).map(|index| (index, *top)),
            Anchor::End => None,
        };
        if let Some((index, top)) = start {
            let top = self.shrunk_into_view(index, top, &mut measure);
            self.fill(view, index, top, &mut measure);
            let (first_row, last_row) = self.ends();
            // The list ended above the bottom of the view: there is nothing there to show.
            let gap = view.height - view.after - last_row.top - last_row.height;
            if last_row.index == last && gap > 0.0 {
                self.anchor = Anchor::End;
            } else if first_row.index == 0 && first_row.top > view.before {
                self.pin_to_start(view, &mut measure);
            }
        }
        if self.anchor == Anchor::End {
            let height = measure(self, last);
            self.fill(view, last, view.height - view.after - height, &mut measure);
        }
        let first = self.ends().0;
        if view.short_on_top && first.index == 0 && first.top > view.before {
            self.fill(view, 0, view.before, &mut measure);
        }
        self.anchor_in_view(view);
        &self.rows
    }

    /// Someone reading far into a tall row that becomes short (its text was deleted) would find
    /// themselves past it: what is left of it goes to the top of the view.
    fn shrunk_into_view(
        &mut self,
        index: usize,
        top: f64,
        measure: &mut impl FnMut(&mut Self, usize) -> f64,
    ) -> f64 {
        let was_in_view = top < 0.0 && top + self.height(index) > 0.0;
        if !was_in_view || top + measure(self, index) > 0.0 {
            return top;
        }
        self.anchor = Anchor::Row {
            key: self.keys[index].clone(),
            top: 0.0,
        };
        0.0
    }

    /// A row out of sight is no use as an anchor: what changes between it and the view would move
    /// the reader. After a long scroll the anchor can be one.
    fn anchor_in_view(&mut self, view: View) {
        let Anchor::Row { key, .. } = &self.anchor else {
            return;
        };
        let index = self.index_of(key);
        let seen = |row: &Row| row.top + row.height > 0.0 && row.top < view.height;
        if !self
            .rows
            .iter()
            .any(|row| Some(row.index) == index && seen(row))
        {
            self.hold_reading_place();
        }
    }

    fn pin_to_start(&mut self, view: View, measure: &mut impl FnMut(&mut Self, usize) -> f64) {
        self.anchor = Anchor::Row {
            key: self.keys[0].clone(),
            top: view.before,
        };
        self.fill(view, 0, view.before, measure);
        let (_, last_row) = self.ends();
        let short = last_row.top + last_row.height <= view.height - view.after;
        // A list that fits is at its end as much as at its start, and new rows should be followed.
        if last_row.index + 1 == self.keys.len() && short {
            self.anchor = Anchor::End;
        }
    }

    /// Lays rows out both ways from one of them, until the view and its margins are covered.
    fn fill(
        &mut self,
        view: View,
        index: usize,
        top: f64,
        height_of: &mut impl FnMut(&mut Self, usize) -> f64,
    ) {
        self.rows.clear();
        let (start, end) = (-view.margin, view.height + view.margin);
        let height = height_of(self, index);
        self.rows.push(Row { index, top, height });
        let mut edge = top;
        for at in (0..index).rev() {
            if edge <= start {
                break;
            }
            let height = height_of(self, at);
            edge -= height;
            self.rows.push(Row {
                index: at,
                top: edge,
                height,
            });
        }
        self.rows.reverse();
        let mut edge = top + height;
        for at in index + 1..self.keys.len() {
            if edge >= end {
                break;
            }
            let height = height_of(self, at);
            self.rows.push(Row {
                index: at,
                top: edge,
                height,
            });
            edge += height;
        }
        // The anchor may have been far outside: only what is near the view has to exist.
        let near = |row: &Row| row.top + row.height > start && row.top < end;
        if self.rows.iter().any(near) {
            self.rows.retain(near);
        }
    }

    fn measured(&mut self, index: usize, measure: &mut impl FnMut(&K) -> f64) -> f64 {
        let height = measure(&self.keys[index]);
        self.heights.insert(self.keys[index].clone(), height);
        height
    }

    fn ends(&self) -> (Row, Row) {
        let nothing = Row {
            index: 0,
            top: 0.0,
            height: 0.0,
        };
        (
            self.rows.first().copied().unwrap_or(nothing),
            self.rows.last().copied().unwrap_or(nothing),
        )
    }

    /// Where a row is, or would be if it existed.
    pub fn top_of(&self, index: usize) -> f64 {
        let (first, last) = self.ends();
        if index < first.index {
            first.top - self.total(index..first.index)
        } else if index > last.index {
            last.top + last.height + self.total(last.index + 1..index)
        } else {
            self.rows
                .get(index - first.index)
                .map_or(0.0, |row| row.top)
        }
    }

    /// How much list there is above the top of the view and below it, for a scroll bar. Rows never
    /// measured are guessed, so this changes a little as they are met.
    pub fn extent(&self, view: View) -> (f64, f64) {
        if self.rows.is_empty() {
            return (0.0, view.height);
        }
        let (first, last) = self.ends();
        let above = view.before + self.total(0..first.index) - first.top;
        let below =
            last.top + last.height + self.total(last.index + 1..self.keys.len()) + view.after;
        (above.max(0.0), below.max(view.height))
    }

    /// Goes to the row about `distance` from the start of the list, as when the scroll bar is
    /// dragged a long way.
    pub fn go_to_distance(&mut self, distance: f64, view: View) {
        let mut top = view.before - distance;
        for (at, key) in self.keys.iter().enumerate() {
            let height = self.height(at);
            if top + height > 0.0 || at + 1 == self.keys.len() {
                self.anchor = Anchor::Row {
                    key: key.clone(),
                    top,
                };
                return;
            }
            top += height;
        }
    }

    fn total(&self, range: Range<usize>) -> f64 {
        let guess = self.guess();
        range
            .map(|at| self.heights.get(&self.keys[at]).copied().unwrap_or(guess))
            .sum()
    }

    fn height(&self, at: usize) -> f64 {
        self.heights
            .get(&self.keys[at])
            .copied()
            .unwrap_or_else(|| self.guess())
    }

    #[allow(clippy::cast_precision_loss, reason = "a count of rows")]
    fn guess(&self) -> f64 {
        if self.heights.is_empty() {
            FIRST_GUESS
        } else {
            self.heights.values().sum::<f64>() / self.heights.len() as f64
        }
    }
}
