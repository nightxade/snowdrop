//! Keeps what a scrolled list shows where it is when rows come, go or move above it, as when a
//! chat further down gets a message and goes to the top.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;

use gtk::prelude::*;
use snowdrop_domain::ConversationId;

/// Where a row is in the list, from its top to its bottom.
type Span = (f64, f64);

pub struct Anchor<K> {
    /// What the user opened and closed. A change of that moves rows because the user wants it to.
    arranged: RefCell<Option<K>>,
}

/// The rows in view before a change.
#[derive(Debug)]
pub struct Seen(Vec<(ConversationId, f64)>);

impl<K: PartialEq> Anchor<K> {
    pub fn new() -> Self {
        Self {
            arranged: RefCell::new(None),
        }
    }

    /// To be asked before the rows change. At the top nothing is kept, so that a new first row is
    /// seen.
    pub fn look(
        &self,
        scroller: &gtk::ScrolledWindow,
        arranged: K,
        rows: impl FnOnce() -> Vec<(ConversationId, Span)>,
    ) -> Option<Seen> {
        let before = self.arranged.replace(Some(arranged));
        let is_same = before == *self.arranged.borrow();
        let moves = scroller.vadjustment();
        let top = moves.value();
        if !is_same || top <= 0.0 || !scroller.is_mapped() {
            return None;
        }
        Some(Seen(in_view(rows(), (top, top + moves.page_size()))))
    }
}

impl Seen {
    /// To be told after the rows changed, with the list in the scroller. It is laid out at once, so
    /// that nothing jumps on screen.
    pub fn keep(
        &self,
        scroller: &gtk::ScrolledWindow,
        list: &impl IsA<gtk::Widget>,
        rows: impl FnOnce() -> Vec<(ConversationId, Span)>,
    ) {
        let moves = scroller.vadjustment();
        let width = list.width();
        let (tall, ..) = list.measure(gtk::Orientation::Vertical, width);
        let height = f64::from(tall).max(moves.page_size());
        #[allow(clippy::cast_possible_truncation, reason = "a height on a screen")]
        list.allocate(width, height as i32, -1, None);
        let now: HashMap<_, _> = rows().into_iter().map(|(id, (top, _))| (id, top)).collect();
        let shift = shift(&self.0, &now);
        if shift != 0.0 {
            moves.set_upper(height);
            moves.set_value(moves.value() + shift);
        }
    }
}

/// The tops of the rows in view, those that are all in view first.
fn in_view<K>(rows: Vec<(K, Span)>, (top, bottom): Span) -> Vec<(K, f64)> {
    let seen = rows
        .into_iter()
        .filter(|(_, (above, below))| *above < bottom && *below > top);
    let (whole, cut): (Vec<_>, Vec<_>) =
        seen.partition(|(_, (above, below))| *above >= top && *below <= bottom);
    let tops = whole.into_iter().chain(cut);
    tops.map(|(id, (above, _))| (id, above)).collect()
}

/// How far they moved. One that moved by itself is the odd one out: what most of them share
/// counts, and where that is a tie, what came first.
fn shift<K: Hash + Eq>(before: &[(K, f64)], now: &HashMap<K, f64>) -> f64 {
    let mut tally: Vec<(f64, u32)> = Vec::new();
    for (id, was) in before {
        let Some(is) = now.get(id) else { continue };
        let moved = (is - was).round();
        match tally.iter_mut().find(|(by, _)| (by - moved).abs() < 0.5) {
            Some((_, count)) => *count += 1,
            None => tally.push((moved, 1)),
        }
    }
    let most = tally.iter().map(|(_, count)| *count).max();
    let first = tally.iter().find(|(_, count)| Some(*count) == most);
    first.map_or(0.0, |(by, _)| *by)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of 20 px each.
    fn rows(names: &str) -> Vec<(char, Span)> {
        let tops = std::iter::successors(Some(0.0), |top| Some(top + 20.0));
        let spans = tops.map(|top| (top, top + 20.0));
        names.chars().zip(spans).collect()
    }

    /// How far a list of 100 px scrolled to 60 follows.
    #[track_caller]
    fn follows(before: &str, after: &str, by: f64) {
        let seen = in_view(rows(before), (60.0, 160.0));
        let now = rows(after).into_iter().map(|(id, (top, _))| (id, top));
        let moved = shift(&seen, &now.collect());
        assert!((moved - by).abs() < 0.1, "{before} to {after}: {moved}");
    }

    #[test]
    fn rows_in_view_stay_when_one_comes_goes_or_moves_above() {
        follows("abcdefghij", "jabcdefghi", 20.0);
        follows("abcdefghij", "bcdefghij", -20.0);
        // One of those in view goes to the top.
        follows("abcdefghij", "gabcdefhij", 20.0);
        follows("abcdefghij", "abcdefghji", 0.0);
    }

    #[test]
    fn without_any_of_them_left_nothing_moves() {
        follows("abcdefghij", "xyz", 0.0);
    }

    #[test]
    fn rows_all_in_view_come_first() {
        let seen = in_view(rows("abcdefgh"), (30.0, 90.0));
        let names: String = seen.iter().map(|(id, _)| *id).collect();
        assert_eq!(names, "cdbe");
    }
}
