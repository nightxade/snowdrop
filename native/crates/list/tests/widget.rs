//! The list with real wheel and key input.

#![allow(clippy::float_cmp, reason = "places that must not move at all")]
#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

use std::process::Command;

use snowdrop_journey::{App, Display, Modifiers, Node};

struct Reader<'a> {
    app: App<'a>,
    presses: usize,
}

impl<'a> Reader<'a> {
    fn start(display: &'a Display) -> Self {
        let mut program = std::env::current_exe().expect("this test is a file");
        program.pop();
        program.pop();
        let app = App::start(display, Command::new(program.join("examples/list"))).unwrap();
        let mut reader = Self { app, presses: 0 };
        reader.app.wait_until(".row", |rows| !rows.is_empty());
        reader.app.hover(".scroller").unwrap();
        reader
    }

    /// Presses a key the example knows, and waits until it has been acted on and drawn.
    fn press(&mut self, key: char) -> usize {
        self.app.display.key(key, Modifiers::NONE).unwrap();
        self.presses += 1;
        let start = format!("{} done, ", self.presses);
        let info = self.app.wait_until(".info", |info| {
            info[0]
                .text
                .as_deref()
                .is_some_and(|text| text.starts_with(&start))
        });
        let text = info[0].text.clone().unwrap();
        text[start.len()..]
            .trim_end_matches(" made")
            .parse()
            .unwrap()
    }

    fn view(&mut self) -> (f64, f64) {
        let view = self.app.wait_for(".scroller");
        (view.y, view.y + view.height)
    }

    /// The rows on screen, by number, and where they start.
    fn seen(&mut self) -> Vec<(i32, f64)> {
        let (top, bottom) = self.view();
        let rows = self.app.find(".scroller .row").unwrap();
        rows.iter()
            .filter(|row| row.y + row.height > top && row.y < bottom)
            .map(|row| (number(row), row.y))
            .collect()
    }

    fn row(&mut self, n: i32) -> Node {
        let rows = self.app.wait_until(".scroller .row", |rows| {
            rows.iter().any(|row| number(row) == n)
        });
        rows.into_iter().find(|row| number(row) == n).unwrap()
    }

    fn scroll(&mut self, notches: i32) {
        let before = self.seen();
        self.app.display.scroll(notches).unwrap();
        let (mut last, mut still) = (before.clone(), 0);
        // It has moved, and has been at rest for longer than a frame takes.
        for _ in 0..500 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let now = self.seen();
            still = if now == last { still + 1 } else { 0 };
            if now != before && still == 5 {
                return;
            }
            last = now;
        }
        panic!("the wheel moved nothing");
    }

    fn assert_at_end(&mut self, last: i32) {
        let bottom = self.view().1;
        let row = self.row(last);
        assert!(
            (bottom - row.y - row.height - 20.0).abs() <= 1.0,
            "{row:?} in a view to {bottom}"
        );
    }
}

fn number(row: &Node) -> i32 {
    let text = row.text.as_deref().unwrap_or_default();
    text.split(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .expect("rows start with their number")
}

#[test]
fn opens_at_the_end_and_follows_what_arrives() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.assert_at_end(399);
    let made = reader.press('a');
    reader.assert_at_end(1000);
    assert!(
        made < 60,
        "{made} rows were made to show {}",
        reader.seen().len()
    );
}

#[test]
fn a_reader_a_little_way_up_follows_and_one_further_up_is_left_alone() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.scroll(-1);
    reader.press('a');
    reader.assert_at_end(1000);

    reader.scroll(-12);
    let before = reader.seen();
    reader.press('a');
    assert_eq!(reader.seen(), before);
    // Two at once, too.
    reader.press('b');
    assert_eq!(reader.seen(), before);
}

#[test]
fn a_long_way_down_in_one_go_ends_at_the_end() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    // The rows below it have never been measured.
    reader.press('m');
    reader.scroll(400);
    reader.assert_at_end(399);
    // Being there means staying there.
    reader.press('a');
    reader.assert_at_end(1001);
}

#[test]
fn a_list_that_does_not_go_on_to_the_present_stays_where_it_is() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.press('d');
    let before = reader.seen();
    reader.press('a');
    // The new row begins in the space there is below the last one.
    assert_eq!(reader.seen()[..before.len()], before);
}

#[test]
fn a_row_gone_to_stays_put_whatever_happens_above() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.press('m');
    let (top, bottom) = reader.view();
    let row = reader.row(200);
    let middle = row.y + row.height / 2.0;
    assert!(
        (middle - f64::midpoint(top, bottom)).abs() <= 1.0,
        "{row:?}"
    );
    for key in ['g', 'p', 's', 'a'] {
        reader.press(key);
        assert_eq!(reader.row(200).y, row.y, "after {key}");
    }
}

/// Row 200 comes to stand with its top there.
fn comes_to(reader: &mut Reader<'_>, wanted: f64) {
    reader.app.wait_until(".scroller .row", |rows| {
        rows.iter()
            .any(|row| number(row) == 200 && (row.y - wanted).abs() <= 1.0)
    });
}

/// Where row 200 was first drawn after the last key, once that is `wanted`.
fn begins_at(reader: &mut Reader<'_>, wanted: f64) {
    let top = reader.view().0;
    reader.app.wait_until(".first", |first| {
        let at = first[0].text.as_deref().and_then(|at| at.parse().ok());
        at.is_some_and(|at: f64| (at + top - wanted).abs() <= 1.0)
    });
}

#[test]
fn a_list_glides_from_where_it_is() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.press('m');
    let middle = reader.row(200).y;
    reader.press('u');
    comes_to(&mut reader, middle + 200.0);
    reader.press('l');
    begins_at(&mut reader, middle + 200.0);
    comes_to(&mut reader, middle);
    // From far away, too, past rows that were never measured.
    reader.press('e');
    reader.press('l');
    comes_to(&mut reader, middle);
}

#[test]
fn the_reader_ends_a_glide() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.press('m');
    let middle = reader.row(200).y;
    reader.press('u');
    comes_to(&mut reader, middle + 200.0);
    reader.press('c');
    comes_to(&mut reader, middle + 240.0);
    // Nor does it go on later, when the list is laid out again.
    reader.press('a');
    assert_eq!(reader.row(200).y, middle + 240.0);
}

#[test]
fn without_animations_a_row_is_there_at_once() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.press('m');
    let middle = reader.row(200).y;
    reader.press('u');
    comes_to(&mut reader, middle + 200.0);
    reader.press('r');
    reader.press('l');
    begins_at(&mut reader, middle);
}

#[test]
fn a_move_before_the_row_gone_to_is_drawn_still_counts() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.press('m');
    let middle = reader.row(200).y;
    reader.press('t');
    assert_eq!(reader.row(200).y, middle + 40.0);
}

#[test]
fn a_row_is_brought_just_into_view() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    let (top, bottom) = reader.view();
    // From below, and from above, after which it is in view already.
    reader.press('n');
    let row = reader.row(200);
    assert!((row.y - top).abs() <= 1.0, "{row:?}");
    reader.press('u');
    let row = reader.row(200);
    assert!((row.y - top - 200.0).abs() <= 1.0, "{row:?}");
    reader.press('n');
    assert_eq!(reader.row(200).y, row.y);
    reader.scroll(-30);
    reader.press('n');
    let row = reader.row(200);
    // As far from the end as the last row is.
    let after = 20.0;
    assert!(
        (row.y + row.height + after - bottom).abs() <= 1.0,
        "{row:?}"
    );
}

#[test]
fn the_wheel_moves_steadily_through_rows_of_every_height() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    let mut steps = Vec::new();
    for _ in 0..25 {
        let before = reader.seen();
        reader.scroll(-1);
        let after = reader.seen();
        let step = after
            .iter()
            .find_map(|(n, y)| before.iter().find(|(m, _)| m == n).map(|(_, was)| y - was))
            .expect("a notch is less than a page");
        steps.push(step);
    }
    assert!(
        steps.iter().all(|step| (step - steps[0]).abs() <= 1.0),
        "{steps:?}"
    );
    // And back: the end is where it was.
    reader.scroll(40);
    reader.assert_at_end(399);
}

#[test]
fn the_row_with_the_focus_is_never_thrown_away() {
    let display = Display::start(900, 700).unwrap();
    let mut reader = Reader::start(&display);
    reader.press('m');
    reader.press('f');
    reader.scroll(-60);
    assert!(!reader.seen().iter().any(|(n, _)| *n == 200));
    let row = reader.row(200);
    assert!(row.focused && row.y > reader.view().1, "{row:?}");
}
