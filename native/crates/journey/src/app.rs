//! The program under test, and what it has on screen.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, ExitStatus};
use std::thread::sleep;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::display::{Button, Display, wait_for};

const START_LIMIT: Duration = Duration::from_secs(15);
/// How long something may take to appear before a journey fails.
pub const WAIT_LIMIT: Duration = Duration::from_secs(5);
/// How long a program may take to store what it has and end.
const ENDING_LIMIT: Duration = Duration::from_secs(15);
/// A colour may be this far off for each of its parts, by rounding.
const NEARLY: u8 = 2;

/// About as long as a frame is on screen, and one more.
const FRAME: Duration = Duration::from_millis(20);

/// How a program ends that could not free all of itself. It says what is left.
const LEFT_SOMETHING: i32 = 86;

/// The environment variable that tells a test build where to listen.
const SOCKET_VARIABLE: &str = "SNOWDROP_INSPECT";

/// A widget as it is now.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Node {
    pub kind: String,
    pub classes: Vec<String>,
    /// What it says, for a label or a text field.
    pub text: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub focused: bool,
    pub enabled: bool,
}

/// Red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Colour(pub u8, pub u8, pub u8);

impl Colour {
    fn is_nearly(self, other: Self) -> bool {
        let near = |one: u8, other: u8| one.abs_diff(other) <= NEARLY;
        near(self.0, other.0) && near(self.1, other.1) && near(self.2, other.2)
    }
}

/// A running app. Dropping it ends it.
#[derive(Debug)]
pub struct App<'a> {
    pub display: &'a Display,
    process: Child,
    out: UnixStream,
    input: BufReader<UnixStream>,
    socket: PathBuf,
}

impl<'a> App<'a> {
    /// Starts `command` on `display` and waits until it shows a window.
    pub fn start(display: &'a Display, command: Process) -> io::Result<Self> {
        let app = Self::start_unseen(display, command)?;
        wait_for(START_LIMIT, || display.main_window().ok().flatten())
            .ok_or_else(|| io::Error::other("the app opened no window"))?;
        Ok(app)
    }

    /// Starts `command` on `display`, where it need not show anything.
    pub fn start_unseen(display: &'a Display, mut command: Process) -> io::Result<Self> {
        let socket = display.folder().join("inspect");
        display.attach(&mut command);
        let mut process = command.env(SOCKET_VARIABLE, &socket).spawn()?;
        match connect(&mut process, &socket) {
            Ok((out, input)) => Ok(Self {
                display,
                process,
                out,
                input,
                socket,
            }),
            Err(error) => {
                let _ = process.kill();
                let _ = process.wait();
                Err(error)
            }
        }
    }

    /// Waits for the program to end by itself.
    ///
    /// # Panics
    /// When it does not.
    #[track_caller]
    pub fn ended(mut self) -> ExitStatus {
        let ended = wait_for(ENDING_LIMIT, || self.process.try_wait().ok().flatten());
        ended.expect("the app does not end")
    }

    /// Goes on with the program that takes the place of this one, once it has started itself again.
    pub fn started_again(&mut self) -> io::Result<()> {
        self.out.set_read_timeout(Some(ENDING_LIMIT))?;
        let mut rest = String::new();
        // The old one says nothing more.
        self.input.read_line(&mut rest)?;
        let answers = wait_for(START_LIMIT, || {
            // The old one may still take a connection while it goes, but it answers no more.
            (self.out, self.input) = connect(&mut self.process, &self.socket).ok()?;
            self.focus().ok()
        });
        answers.ok_or_else(|| io::Error::other("the app did not start again"))?;
        Ok(())
    }

    /// The widgets on screen that match: class names from the outside in, as in `.chat .message`.
    /// A widget must have every class of the last part (`.message.mention`).
    pub fn find(&mut self, selector: &str) -> io::Result<Vec<Node>> {
        self.ask(&json!({ "find": selector }))
            .and_then(|answer| serde_json::from_value(answer).map_err(io::Error::other))
    }

    /// What has the keyboard.
    pub fn focus(&mut self) -> io::Result<Option<Node>> {
        self.ask(&json!({ "focus": true }))
            .and_then(|answer| serde_json::from_value(answer).map_err(io::Error::other))
    }

    /// Has something happen away from the computer, or whatever else the program does on request.
    ///
    /// # Panics
    /// When it cannot.
    #[track_caller]
    pub fn happens(&mut self, what: &Value) -> Value {
        match self.ask(&json!({ "happens": what })) {
            Ok(answer) => answer,
            Err(error) => panic!("{what} does not happen: {error}"),
        }
    }

    /// Saves what the window shows as a PNG.
    pub fn screenshot(&mut self, file: &Path) -> io::Result<()> {
        self.ask(&json!({ "screenshot": file })).map(drop)
    }

    /// What is drawn at a place in the window, with places as [`Node`] has them.
    pub fn colour(&mut self, (x, y): (f64, f64)) -> io::Result<Colour> {
        let answer = self.ask(&json!({ "colour": [x, y] }))?;
        serde_json::from_value(answer).map_err(io::Error::other)
    }

    /// Waits until `place` is of that colour.
    ///
    /// # Panics
    /// When it never is, with the one it has instead.
    #[track_caller]
    pub fn wait_for_colour(&mut self, place: (f64, f64), wanted: Colour) {
        let mut last = None;
        let is_there = wait_for(WAIT_LIMIT, || {
            let now = self.colour(place).ok();
            last = now;
            now.filter(|now| now.is_nearly(wanted))
        });
        assert!(
            is_there.is_some(),
            "waited for {wanted:?}, but it is {last:?}"
        );
    }

    /// Turns the wheel where the pointer is, by `lines` a time, until `is_there` takes the widgets
    /// that match.
    #[track_caller]
    pub fn scroll_until(&mut self, lines: i32, selector: &str, is_there: impl Fn(&[Node]) -> bool) {
        for _ in 0..60 {
            if is_there(&self.find(selector).expect("the app answers")) {
                return;
            }
            self.display.scroll(lines).expect("the display takes it");
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("scrolling does not come to {selector}");
    }

    /// Waits until `accept` takes the widgets that match `selector`.
    ///
    /// # Panics
    /// When that does not happen, with what was there instead.
    #[track_caller]
    pub fn wait_until(&mut self, selector: &str, accept: impl Fn(&[Node]) -> bool) -> Vec<Node> {
        let mut last = Ok(Vec::new());
        let found = wait_for(WAIT_LIMIT, || {
            last = self.find(selector);
            last.as_ref().is_ok_and(|nodes| accept(nodes)).then_some(())
        });
        match (found, last) {
            (Some(()), Ok(nodes)) => nodes,
            (_, last) => panic!("waited for {selector}, but it is {last:#?}"),
        }
    }

    /// Waits for exactly one widget.
    #[track_caller]
    pub fn wait_for(&mut self, selector: &str) -> Node {
        self.wait_until(selector, |nodes| nodes.len() == 1)
            .remove(0)
    }

    /// Clicks the middle of the one widget that matches.
    pub fn click(&mut self, selector: &str) -> io::Result<()> {
        let (x, y) = self.middle_of(selector)?;
        self.display.click(x, y, Button::Left)
    }

    /// Clicks the middle of `node` with `button`.
    pub fn click_on(&mut self, node: &Node, button: Button) -> io::Result<()> {
        let (x, y) = self.middle(node)?;
        self.display.click(x, y, button)
    }

    /// Moves the pointer over `node`.
    pub fn hover_on(&mut self, node: &Node) -> io::Result<()> {
        let (x, y) = self.middle(node)?;
        self.display.move_pointer(x, y)
    }

    /// Moves the pointer over the one widget that matches.
    pub fn hover(&mut self, selector: &str) -> io::Result<()> {
        let (x, y) = self.middle_of(selector)?;
        self.display.move_pointer(x, y)
    }

    /// Once it stands still, as a person would wait for it to.
    fn middle_of(&mut self, selector: &str) -> io::Result<(i32, i32)> {
        let mut last = None;
        let node = wait_for(WAIT_LIMIT, || {
            let now = self.wait_for(selector);
            let before = last.replace(now.clone());
            sleep(FRAME);
            before.filter(|before| *before == now)
        });
        let node =
            node.ok_or_else(|| io::Error::other(format!("{selector} never stands still")))?;
        self.middle(&node)
    }

    fn middle(&self, node: &Node) -> io::Result<(i32, i32)> {
        let window = self.display.main_window()?.unwrap_or_default();
        #[allow(clippy::cast_possible_truncation, reason = "a place on a screen")]
        let at =
            |start: i16, offset: f64, size: f64| (f64::from(start) + offset + size / 2.0) as i32;
        Ok((
            at(window.x, node.x, node.width),
            at(window.y, node.y, node.height),
        ))
    }

    fn ask(&mut self, question: &Value) -> io::Result<Value> {
        writeln!(self.out, "{question}")?;
        let mut line = String::new();
        if self.input.read_line(&mut line)? == 0 {
            let status = self.process.try_wait()?;
            return Err(io::Error::other(format!("the app is gone ({status:?})")));
        }
        let mut answer: Value = serde_json::from_str(&line).map_err(io::Error::other)?;
        match answer.get_mut("ok") {
            Some(ok) => Ok(ok.take()),
            None => Err(io::Error::other(answer["error"].to_string())),
        }
    }
}

impl Drop for App<'_> {
    /// Asks it to end, as a desktop does.
    ///
    /// # Panics
    /// When it does not, or was still holding on to something.
    fn drop(&mut self) {
        if self.process.try_wait().is_ok_and(|ended| ended.is_some()) {
            return;
        }
        let id = self.process.id().to_string();
        let asked = Process::new("kill").args(["-TERM", &id]).status();
        let ended = wait_for(WAIT_LIMIT, || self.process.try_wait().ok().flatten());
        let _ = self.process.kill();
        let _ = self.process.wait();
        // One failure is enough, and a program may end before it is asked.
        if std::thread::panicking() || !asked.is_ok_and(|status| status.success()) {
            return;
        }
        let status = ended.expect("the app does not end");
        assert_ne!(
            status.code(),
            Some(LEFT_SOMETHING),
            "something of the app is left when it ends"
        );
    }
}

fn connect(process: &mut Child, socket: &Path) -> io::Result<(UnixStream, BufReader<UnixStream>)> {
    let outcome = wait_for(START_LIMIT, || match process.try_wait() {
        Ok(None) => UnixStream::connect(socket).ok().map(Ok),
        Ok(Some(status)) => Some(Err(io::Error::other(format!("the app ended: {status}")))),
        Err(error) => Some(Err(error)),
    });
    let stream = outcome.unwrap_or_else(|| Err(io::Error::other("the app did not answer")))?;
    stream.set_read_timeout(Some(START_LIMIT))?;
    Ok((stream.try_clone()?, BufReader::new(stream)))
}
