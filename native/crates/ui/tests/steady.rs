//! What the user works with in the settings stays where it is, and keeps the keyboard.

#![allow(clippy::unwrap_used, reason = "a test ends where a step fails")]

mod common;

use common::{demo, texts};
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

/// These change how large everything is, or what it looks like.
const MAY_MOVE: [&str; 3] = ["Zoom", "Font size", "Layout"];

/// Tab is for writing in the editor of the first, which has a journey of its own. The others have
/// only links and buttons.
const LEFT_OUT: [&str; 4] = ["Custom CSS", "Keybinds", "Themes", "About"];

/// More than any page has.
const MANY: usize = 60;

fn is(node: &Node, class: &str) -> bool {
    node.classes.iter().any(|of| of == class)
}

/// What there is to press on it, and what takes that back.
fn keys(node: &Node) -> Option<[Key; 2]> {
    if is(node, "switch-row") {
        Some([' '.into(), ' '.into()])
    } else if is(node, "segment") || node.kind == "GtkScale" {
        Some([Key::RIGHT, Key::LEFT])
    } else if node.kind == "GtkText" {
        Some(['0'.into(), Key::BACKSPACE])
    } else {
        None
    }
}

struct Page<'a, 'b> {
    app: &'a mut App<'b>,
    title: &'a str,
    problems: Vec<String>,
}

impl Page<'_, '_> {
    /// What has the keyboard, with its place in the page: that may scroll.
    fn focus(&mut self) -> Option<(Node, f64)> {
        let node = self.app.focus().unwrap()?;
        let title = self.app.find(".settings-page-title").unwrap().remove(0);
        // To the left of the page are the others, and before it the way back.
        if node.x < title.x - 2.0 || node.y < title.y {
            return None;
        }
        let top = title.y;
        let y = node.y - top;
        Some((node, y))
    }

    fn press(&self, key: Key) {
        self.app.display.key(key, Modifiers::NONE).unwrap();
        settle();
    }

    /// The setting that a control is of.
    fn name(&mut self, node: &Node) -> String {
        let labels = self.app.find(".setting-label").unwrap();
        let above = labels
            .iter()
            .rfind(|label| label.y < node.y + node.height / 2.0);
        above
            .and_then(|label| label.text.clone())
            .unwrap_or_default()
    }

    /// Does something to what has the keyboard, which is to stay there and keep it.
    fn stays(&mut self, name: &str, how: &str, act: impl FnOnce(&mut Self, &Node)) {
        let Some((before, was_at)) = self.focus() else {
            return;
        };
        act(self, &before);
        let problem = match self.focus() {
            None => "loses the keyboard".to_owned(),
            Some(_) if MAY_MOVE.contains(&name) => return,
            Some((after, at)) => {
                // The arrows go to the one beside it.
                let across = is(&before, "segment") || (after.x - before.x).abs() <= 2.0;
                if after.kind == before.kind && across && (at - was_at).abs() <= 2.0 {
                    return;
                }
                format!("goes from {was_at} to {at}: {after:?}")
            }
        };
        self.problems
            .push(format!("{}, {name}, {how}: {problem}", self.title));
    }

    /// Goes through it with Tab, and uses all there is. Answers how much that was.
    fn is_used(&mut self) -> usize {
        let mut used = 0;
        for _ in 0..MANY {
            self.press(Key::TAB);
            let Some((node, _)) = self.focus() else {
                return used;
            };
            let Some(keys) = keys(&node) else { continue };
            let name = self.name(&node);
            if node.kind == "GtkText" {
                // Tab selected what is there.
                self.press(Key::END);
            }
            for key in keys {
                self.stays(&name, "by key", |page, _| page.press(key));
            }
            if is(&node, "switch-row") {
                for _ in 0..2 {
                    self.stays(&name, "by click", |page, node| {
                        page.app.click_on(node, Button::Left).unwrap();
                        settle();
                    });
                }
            }
            used += 1;
        }
        panic!("{} never ends", self.title);
    }
}

/// Nothing says that a key changed nothing, so it gets the time of a few frames.
fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(40));
}

#[test]
fn a_control_stays_where_it_is_when_it_is_used() {
    let display = Display::start(1200, 900).unwrap();
    let mut app = demo(&display);
    // Small enough for a page to fit: GTK's Broadway server fails an assertion of its own
    // (`!reused_node->consumed`) as the longest one scrolls.
    for _ in 0..4 {
        display.key('-', Modifiers::CTRL).unwrap();
    }
    display.key(',', Modifiers::CTRL).unwrap();
    let pages = app.wait_until(".settings-item .", |all| texts(all).len() >= 10);
    let (mut problems, mut used) = (Vec::new(), 0);
    for title in texts(&pages)
        .into_iter()
        .filter(|page| !LEFT_OUT.contains(page))
    {
        common::press(&mut app, ".settings-item", title);
        app.wait_until(".settings-page-title", |titles| texts(titles) == [title]);
        let mut page = Page {
            app: &mut app,
            title,
            problems: Vec::new(),
        };
        used += page.is_used();
        problems.append(&mut page.problems);
    }
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(used > 25, "{used}");
}
