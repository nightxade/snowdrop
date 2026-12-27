//! What the placing promises, for any list and any order of events.

#![allow(clippy::float_cmp, reason = "places that must not move at all")]
#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::collections::HashMap;

use proptest::prelude::*;
use snowdrop_list::{Anchor, Places, Row, View};

const VIEW: View = View {
    height: 500.0,
    margin: 200.0,
    before: 10.0,
    after: 20.0,
    short_on_top: false,
};

/// A list with its true heights beside it.
struct Fixture {
    places: Places<u32>,
    heights: HashMap<u32, f64>,
}

impl Fixture {
    fn new(heights: &[f64]) -> Self {
        let heights: HashMap<u32, f64> = (1000..).zip(heights.iter().copied()).collect();
        let mut keys: Vec<u32> = heights.keys().copied().collect();
        keys.sort_unstable();
        let mut places = Places::default();
        places.set_keys(keys);
        let mut fixture = Self { places, heights };
        fixture.place();
        fixture
    }

    fn uniform(count: usize) -> Self {
        Self::new(&vec![50.0; count])
    }

    fn place(&mut self) {
        let heights = &self.heights;
        self.places.place(VIEW, |key| heights[key]);
        self.check();
    }

    /// True after every step, whatever happened.
    fn check(&self) {
        let rows = self.places.rows();
        for pair in rows.windows(2) {
            assert_eq!(pair[1].index, pair[0].index + 1, "no row is left out");
            assert!(
                (pair[1].top - pair[0].top - pair[0].height).abs() < 1e-6,
                "rows touch"
            );
        }
        if let Anchor::Row { key, .. } = self.places.anchor() {
            let row = self.row(*key).expect("the anchor exists");
            assert!(
                row.top + row.height > 0.0 && row.top < VIEW.height,
                "and can be seen"
            );
        }
        let count = self.places.keys().len();
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            assert_eq!(count, 0);
            return;
        };
        assert!(
            first.index == 0 || first.top <= 0.0,
            "nothing is missing at the top"
        );
        let bottom = last.top + last.height;
        assert!(
            last.index + 1 == count || bottom >= VIEW.height,
            "nor at the bottom"
        );
        let ends = last.index + 1 == count;
        let end = VIEW.height - VIEW.after;
        assert!(!ends || bottom >= end - 1e-6, "no gap at the end");
        let is_short = ends && (bottom - end).abs() < 1e-6;
        assert!(
            first.index != 0 || is_short || first.top <= VIEW.before + 1e-6,
            "no gap at the start"
        );
    }

    fn row(&self, key: u32) -> Option<Row> {
        let index = self.places.index_of(&key)?;
        self.places
            .rows()
            .iter()
            .find(|row| row.index == index)
            .copied()
    }

    fn bottom(&self) -> f64 {
        let last = self.places.rows().last().unwrap();
        assert_eq!(
            last.index + 1,
            self.places.keys().len(),
            "the last row exists"
        );
        last.top + last.height
    }

    fn scroll(&mut self, distance: f64) {
        self.places.scroll(distance);
        self.place();
    }

    fn reading(&self) -> (u32, f64) {
        let row = self
            .places
            .rows()
            .iter()
            .find(|row| row.top + row.height > 0.0)
            .unwrap();
        (self.places.keys()[row.index], row.top)
    }
}

#[test]
fn a_list_opens_at_its_end_with_few_rows() {
    let list = Fixture::uniform(5000);
    assert!((list.bottom() - (VIEW.height - VIEW.after)).abs() < 1e-6);
    assert!(
        list.places.rows().len() < 16,
        "{} rows",
        list.places.rows().len()
    );
}

#[test]
fn a_new_row_is_followed_at_the_end_and_not_elsewhere() {
    let mut list = Fixture::uniform(100);
    let append = |list: &mut Fixture, key: u32| {
        let mut keys = list.places.keys().to_vec();
        keys.push(key);
        list.heights.insert(key, 80.0);
        list.places.set_keys(keys);
        list.place();
    };
    append(&mut list, 1);
    assert!(list.row(1).is_some());
    assert!((list.bottom() - (VIEW.height - VIEW.after)).abs() < 1e-6);

    list.scroll(-130.0);
    let before = list.reading();
    append(&mut list, 2);
    assert_eq!(list.reading(), before);
}

/// The wheel turns faster than the screen is drawn.
#[test]
fn several_scrolls_before_the_rows_are_placed_again_add_up() {
    let mut list = Fixture::uniform(1000);
    let top = list.reading();
    for _ in 0..30 {
        list.places.scroll(-70.0);
    }
    list.places.scroll(100.0);
    list.place();
    let row = list.reading();
    let moved = f64::from(top.0 - row.0) * 50.0 + row.1 - top.1;
    assert!((moved - 2000.0).abs() < 1e-6, "moved {moved}");
}

/// A message was delivered, or another one came, and the reader turns the wheel before that is
/// drawn.
#[test]
fn a_scroll_right_after_the_rows_were_replaced_counts() {
    for new_at_the_end in [0, 1] {
        for up_before in [0.0, -400.0] {
            let mut list = Fixture::uniform(100);
            list.scroll(up_before);
            let row = list.places.keys()[88];
            let before = list.row(row).unwrap().top;
            let mut keys = list.places.keys().to_vec();
            for new in 0..new_at_the_end {
                keys.push(5000 + new);
                list.heights.insert(5000 + new, 50.0);
            }
            list.places.set_keys(keys);
            let grown = if up_before == 0.0 {
                50.0 * f64::from(new_at_the_end)
            } else {
                0.0
            };
            for _ in 0..3 {
                list.places.scroll(-70.0);
            }
            list.place();
            let after = list.row(row).unwrap().top;
            assert!(
                (after - before - 210.0 + grown).abs() < 1e-6,
                "{before} {after}"
            );
        }
    }
}

#[test]
fn how_much_there_is_below_is_known_right_after_the_rows_were_replaced() {
    let mut list = Fixture::uniform(100);
    list.scroll(-1500.0);
    let before = list.places.extent(VIEW);
    list.places.set_keys(list.places.keys().to_vec());
    assert_eq!(list.places.extent(VIEW), before);
}

#[test]
fn scrolling_down_to_the_end_follows_again() {
    let mut list = Fixture::uniform(100);
    list.scroll(-300.0);
    assert_ne!(*list.places.anchor(), Anchor::End);
    list.scroll(1000.0);
    assert_eq!(*list.places.anchor(), Anchor::End);
}

#[test]
fn a_short_list_is_at_the_bottom() {
    let list = Fixture::uniform(3);
    assert_eq!(list.bottom(), VIEW.height - VIEW.after);
    assert_eq!(*list.places.anchor(), Anchor::End);
}

#[test]
fn a_list_shorter_than_the_view_grows_into_it_and_is_then_followed() {
    let mut list = Fixture::uniform(1);
    for key in 1..30 {
        let mut keys = list.places.keys().to_vec();
        keys.push(key);
        list.heights.insert(key, 50.0);
        list.places.set_keys(keys);
        list.place();
        assert!(list.row(key).is_some(), "row {key} is in view");
    }
}

#[test]
fn a_far_jump_makes_only_the_rows_near_it() {
    let mut list = Fixture::uniform(5000);
    list.places.set_anchor(Anchor::Row {
        key: 1200,
        top: 225.0,
    });
    list.place();
    assert_eq!(list.row(1200).unwrap().top, 225.0);
    assert!(list.places.rows().len() < 21);
}

#[test]
fn losing_the_row_being_read_keeps_the_ones_after_it() {
    let mut list = Fixture::uniform(100);
    list.places.set_anchor(Anchor::Row {
        key: 1050,
        top: -20.0,
    });
    list.place();
    let keys = list
        .places
        .keys()
        .iter()
        .copied()
        .filter(|key| *key != 1050)
        .collect();
    list.places.set_keys(keys);
    list.place();
    assert_eq!(list.row(1051).unwrap().top, -20.0);
}

#[test]
fn an_empty_list_has_no_rows() {
    let mut list = Fixture::uniform(4);
    list.places.set_keys(Vec::new());
    list.place();
    assert!(list.places.rows().is_empty());
}

#[derive(Clone, Debug)]
enum Step {
    Scroll(f64),
    Resize {
        row: prop::sample::Index,
        height: f64,
    },
    Prepend(Vec<f64>),
    Append(Vec<f64>),
    Remove(prop::sample::Index),
    Jump {
        row: prop::sample::Index,
        top: f64,
    },
    Drag(f64),
}

fn height() -> impl Strategy<Value = f64> {
    prop_oneof![8 => 20.0..160.0, 1 => 600.0..2000.0]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (-900.0..900.0).prop_map(Step::Scroll),
        3 => (any::<prop::sample::Index>(), height()).prop_map(|(row, height)| Step::Resize { row, height }),
        1 => prop::collection::vec(height(), 1..40).prop_map(Step::Prepend),
        2 => prop::collection::vec(height(), 1..4).prop_map(Step::Append),
        2 => any::<prop::sample::Index>().prop_map(Step::Remove),
        1 => (any::<prop::sample::Index>(), 0.0..400.0).prop_map(|(row, top)| Step::Jump { row, top }),
        1 => (0.0..1.0).prop_map(Step::Drag),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    /// Any run of events keeps the promises in `check`, and none but the reader moves the reader.
    #[test]
    fn the_reader_stays_put(
        heights in prop::collection::vec(height(), 1..120),
        steps in prop::collection::vec(step(), 1..25),
    ) {
        let mut list = Fixture::new(&heights);
        let mut next_key = 5000;
        for step in steps {
            let anchor = list.places.anchor().clone();
            let mut keys = list.places.keys().to_vec();
            let mut add = |list: &mut Fixture, height: &f64| {
                next_key += 1;
                list.heights.insert(next_key, *height);
                next_key
            };
            match step {
                Step::Scroll(distance) => {
                    let before: HashMap<usize, f64> =
                        list.places.rows().iter().map(|row| (row.index, row.top)).collect();
                    list.scroll(distance);
                    // Every row moves by the same distance, up to where the list ends.
                    let moved: Vec<f64> = list.places.rows().iter()
                        .filter_map(|row| before.get(&row.index).map(|top| top - row.top))
                        .collect();
                    for by in &moved {
                        prop_assert!((by - moved[0]).abs() < 1e-6);
                        prop_assert!(by.abs() <= distance.abs() + 1e-6);
                        prop_assert!(by.abs() < 1e-6 || by.signum() == distance.signum());
                    }
                    continue;
                }
                Step::Jump { row, top } => {
                    let key = *row.get(&keys);
                    list.places.set_anchor(Anchor::Row { key, top });
                    list.place();
                    prop_assert!(list.row(key).is_some());
                    continue;
                }
                Step::Drag(part) => {
                    let (above, below) = list.places.extent(VIEW);
                    list.places.go_to_distance(part * (above + below - VIEW.height), VIEW);
                    list.place();
                    continue;
                }
                Step::Resize { row, height } => {
                    let key = *row.get(&keys);
                    list.heights.insert(key, height);
                }
                Step::Prepend(new) => {
                    let mut all: Vec<u32> = new.iter().map(|height| add(&mut list, height)).collect();
                    all.append(&mut keys);
                    list.places.set_keys(all);
                }
                Step::Append(new) => {
                    keys.extend(new.iter().map(|height| add(&mut list, height)));
                    list.places.set_keys(keys);
                }
                Step::Remove(row) => {
                    if keys.len() == 1 { continue; }
                    keys.remove(row.index(keys.len()));
                    list.places.set_keys(keys);
                }
            }
            list.place();
            match (anchor, list.places.anchor()) {
                // Held at a row, and not pushed against either end of the list.
                (Anchor::Row { key: held, top }, Anchor::Row { key, top: now })
                    if (*key, *now) != (list.places.keys()[0], VIEW.before) =>
                {
                    if list.places.index_of(&held).is_some() {
                        let row = list.row(held).expect("the row held exists");
                        // Unless the row became too short to reach the view from there.
                        let expected = if top + row.height > 0.0 { top } else { 0.0 };
                        prop_assert!((row.top - expected).abs() < 1e-6, "{top} to {}", row.top);
                    }
                }
                (Anchor::End, now) => prop_assert_eq!(now, &Anchor::End),
                _ => {}
            }
        }
    }
}

#[test]
fn a_list_with_room_to_spare_stands_where_it_is_told() {
    let mut fixture = Fixture::uniform(3);
    let top_of_first = |fixture: &Fixture| fixture.places.rows()[0].top;
    assert_eq!(top_of_first(&fixture), VIEW.height - VIEW.after - 150.0);
    let view = View {
        short_on_top: true,
        ..VIEW
    };
    fixture.places.place(view, |_| 50.0);
    assert_eq!(top_of_first(&fixture), VIEW.before);
    // There is nothing to scroll.
    assert_eq!(fixture.places.extent(view), (0.0, VIEW.height));
    // One without room to spare is no different.
    let mut fixture = Fixture::uniform(30);
    let before = fixture.places.rows().to_vec();
    fixture.places.place(view, |_| 50.0);
    assert_eq!(fixture.places.rows(), before);
}
