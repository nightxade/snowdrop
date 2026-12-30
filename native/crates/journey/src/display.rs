//! A private display, its pointer and its keyboard.

use std::collections::BTreeMap;
use std::fs::Permissions;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use crate::bus::Bus;
use crate::wire::{self, Command, Event, Frame};

/// A file system in memory that every Linux has.
const MEMORY: &str = "/dev/shm";
const GST_REGISTRY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/gst-registry.bin");
const DISPLAY_NAME: &str = ":1";
const START_LIMIT: Duration = Duration::from_secs(10);

/// A key, by its X keysym. A character is its own key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(u32);

impl Key {
    pub const BACKSPACE: Self = Self(0xff08);
    pub const TAB: Self = Self(0xff09);
    const BACK_TAB: Self = Self(0xfe20);
    pub const ENTER: Self = Self(0xff0d);
    pub const ESCAPE: Self = Self(0xff1b);
    pub const MENU: Self = Self(0xff67);
    pub const HOME: Self = Self(0xff50);
    pub const LEFT: Self = Self(0xff51);
    pub const UP: Self = Self(0xff52);
    pub const RIGHT: Self = Self(0xff53);
    pub const DOWN: Self = Self(0xff54);
    pub const PAGE_UP: Self = Self(0xff55);
    pub const PAGE_DOWN: Self = Self(0xff56);
    pub const END: Self = Self(0xff57);
    pub const F7: Self = Self(0xffc4);
    pub const F8: Self = Self(0xffc5);
    pub const F9: Self = Self(0xffc6);
    pub const F10: Self = Self(0xffc7);
    pub const DELETE: Self = Self(0xffff);
}

impl From<char> for Key {
    fn from(c: char) -> Self {
        let code = u32::from(c);
        // Latin-1 keysyms are the characters; every other character has a fixed offset.
        Self(if code < 0x100 {
            code
        } else {
            0x0100_0000 | code
        })
    }
}

/// Modifier keys held down, as GDK numbers them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers(i32);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1);
    pub const CTRL: Self = Self(1 << 2);
    pub const ALT: Self = Self(1 << 3);
}

impl std::ops::BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Button {
    Left = 1,
    Middle = 2,
    Right = 3,
}

/// The display. Dropping it takes the display away, and with it any app still on it.
#[derive(Debug)]
pub struct Display {
    server: Child,
    state: Arc<Mutex<State>>,
    /// The runtime folder of the display and the app: the sockets are in it, so any number of
    /// displays can have the same name, and the app cannot reach the desktop's own.
    folder: TempDir,
    bus: Option<Bus>,
}

#[derive(Debug)]
struct State {
    out: UnixStream,
    /// What the app is sent, while that is held back.
    late: Option<Vec<u8>>,
    started: Instant,
    size: (i32, i32),
    serial: u32,
    surfaces: BTreeMap<u16, Surface>,
    /// Topmost last.
    stacking: Vec<u16>,
    pointer: (i32, i32),
    under_pointer: u16,
    held: Modifiers,
    /// The mouse buttons that are down, as they are told with every event.
    pressed: i32,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct Surface {
    frame: Frame,
    visible: bool,
}

impl Button {
    fn mask(self) -> i32 {
        1 << (7 + self as i32)
    }
}

impl Display {
    /// Starts a display of this size.
    pub fn start(width: i32, height: i32) -> io::Result<Self> {
        // As the runtime folder of a real session: only for the user, and in memory, where the app
        // keeps what must never reach the disk.
        let folder = tempfile::Builder::new()
            .prefix("sd-journey-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(MEMORY)?;
        let web = folder.path().join("web");
        let mut server = Process::new("gtk4-broadwayd")
            .arg("--unixsocket")
            .arg(&web)
            .arg(DISPLAY_NAME)
            .env("XDG_RUNTIME_DIR", folder.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let connected = wait_for(START_LIMIT, || UnixStream::connect(&web).ok())
            .ok_or_else(|| io::Error::other("the display did not start"))
            .and_then(wire::connect);
        let (out, mut input) = match connected {
            Ok(connected) => connected,
            Err(error) => {
                let _ = server.kill();
                let _ = server.wait();
                return Err(error);
            }
        };
        let state = Arc::new(Mutex::new(State {
            out,
            late: None,
            started: Instant::now(),
            size: (width, height),
            serial: 0,
            surfaces: BTreeMap::new(),
            stacking: Vec::new(),
            pointer: (0, 0),
            under_pointer: 0,
            held: Modifiers::NONE,
            pressed: 0,
            error: None,
        }));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            loop {
                let message = wire::read_message(&mut input).and_then(|m| wire::parse(&m));
                let mut state = lock(&shared);
                let handled = message.and_then(|commands| {
                    commands
                        .into_iter()
                        .try_for_each(|(serial, command)| state.handle(serial, command))
                });
                if let Err(error) = handled {
                    state.error = Some(error.to_string());
                    return;
                }
            }
        });
        let display = Self {
            server,
            state,
            folder,
            bus: None,
        };
        display.resize(width, height)?;
        Ok(display)
    }

    /// Gives what runs here a session bus, too: one of its own.
    pub fn with_bus(mut self) -> io::Result<Self> {
        self.bus = Some(Bus::start()?);
        Ok(self)
    }

    pub fn bus(&self) -> Option<&str> {
        self.bus.as_ref().map(Bus::address)
    }

    /// Makes `command` open its windows here, and cuts it off from the real desktop.
    pub fn attach(&self, command: &mut Process) {
        for name in ["DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"] {
            command.env_remove(name);
        }
        // Nothing of how the real desktop is set up, and nothing written to it.
        for name in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
        ] {
            command.env(name, self.folder.path());
        }
        // Programs keep both settings and data under their name: not in one folder.
        command.env("XDG_DATA_HOME", self.folder.path().join("data"));
        let (width, height) = lock(&self.state).size;
        command.env("SNOWDROP_DISPLAY_SIZE", format!("{width}x{height}"));
        if let Some(bus) = &self.bus {
            command.env("DBUS_SESSION_BUS_ADDRESS", bus.address());
        }
        command
            .env("GDK_BACKEND", "broadway")
            .env("BROADWAY_DISPLAY", DISPLAY_NAME)
            .env("XDG_RUNTIME_DIR", self.folder.path())
            .env("GTK_A11Y", "none")
            // A list of GStreamer's parts, which takes a second to make in each new home folder.
            .env("GST_REGISTRY", GST_REGISTRY);
    }

    /// The home folder of what runs here, with its settings right in it.
    pub fn folder(&self) -> &Path {
        self.folder.path()
    }

    /// Has the app get what happens here only after `delay`, in the same order: a slow computer.
    pub fn hold_back(&self, delay: Duration) -> io::Result<()> {
        self.state()?.late.get_or_insert_default();
        let state = Arc::clone(&self.state);
        thread::spawn(move || {
            thread::sleep(delay);
            let mut state = lock(&state);
            let late = state.late.take().unwrap_or_default();
            if let Err(error) = state.out.write_all(&late) {
                state.error = Some(error.to_string());
            }
        });
        Ok(())
    }

    pub fn resize(&self, width: i32, height: i32) -> io::Result<()> {
        let mut state = self.state()?;
        state.size = (width, height);
        state.send(Event::ScreenSizeChanged, &[width, height, 1])
    }

    /// Presses and lets go of a key.
    pub fn key(&self, key: impl Into<Key>, modifiers: Modifiers) -> io::Result<()> {
        let (key, mut state) = (key.into(), self.state()?);
        let held = state.held | modifiers;
        // As a keyboard has it: Shift and Tab together are a key of their own.
        let backwards = key == Key::TAB && (held | Modifiers::SHIFT) == held;
        let code = keysym(if backwards { Key::BACK_TAB } else { key });
        let held = held.0;
        state.send(Event::KeyPress, &[code, held])?;
        state.send(Event::KeyRelease, &[code, held])
    }

    pub fn type_text(&self, text: &str) -> io::Result<()> {
        text.chars().try_for_each(|c| {
            let key = if c == '\n' { Key::ENTER } else { Key::from(c) };
            self.key(key, Modifiers::NONE)
        })
    }

    /// Holds these keys down for what follows; `NONE` lets go.
    pub fn hold(&self, modifiers: Modifiers) -> io::Result<()> {
        self.state()?.held = modifiers;
        Ok(())
    }

    pub fn move_pointer(&self, x: i32, y: i32) -> io::Result<()> {
        self.state()?.move_pointer(x, y)
    }

    pub fn press(&self, button: Button) -> io::Result<()> {
        let mut state = self.state()?;
        state.pointer_event(Event::ButtonPress, &[button as i32])?;
        state.pressed |= button.mask();
        Ok(())
    }

    pub fn release(&self, button: Button) -> io::Result<()> {
        let mut state = self.state()?;
        state.pointer_event(Event::ButtonRelease, &[button as i32])?;
        state.pressed &= !button.mask();
        Ok(())
    }

    pub fn click(&self, x: i32, y: i32, button: Button) -> io::Result<()> {
        self.move_pointer(x, y)?;
        self.press(button)?;
        self.release(button)
    }

    /// Turns the wheel, down for a positive number of notches.
    pub fn scroll(&self, notches: i32) -> io::Result<()> {
        let mut state = self.state()?;
        for _ in 0..notches.abs() {
            state.pointer_event(Event::Scroll, &[i32::from(notches > 0)])?;
        }
        Ok(())
    }

    /// Where a window is on this display: the bottom-most visible one, which is the main window.
    pub fn main_window(&self) -> io::Result<Option<Frame>> {
        let state = self.state()?;
        let shown = |id: &&u16| {
            state
                .surfaces
                .get(id)
                .is_some_and(|surface| surface.visible)
        };
        Ok(state
            .stacking
            .iter()
            .find(shown)
            .map(|id| state.surfaces[id].frame))
    }

    fn state(&self) -> io::Result<MutexGuard<'_, State>> {
        let state = lock(&self.state);
        match &state.error {
            Some(error) => Err(io::Error::other(format!("the display is gone: {error}"))),
            None => Ok(state),
        }
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

impl State {
    fn send(&mut self, event: Event, arguments: &[i32]) -> io::Result<()> {
        let time = u32::try_from(self.started.elapsed().as_millis()).unwrap_or(u32::MAX);
        match &mut self.late {
            Some(late) => wire::write_event(late, event, self.serial, time, arguments),
            None => wire::write_event(&mut self.out, event, self.serial, time, arguments),
        }
    }

    fn handle(&mut self, serial: u32, command: Command) -> io::Result<()> {
        self.serial = serial;
        match command {
            Command::GrabPointer => self.send(Event::GrabNotify, &[])?,
            Command::UngrabPointer => self.send(Event::UngrabNotify, &[])?,
            Command::NewSurface { id, frame } => {
                self.surfaces.insert(
                    id,
                    Surface {
                        frame,
                        visible: false,
                    },
                );
                self.stacking.push(id);
            }
            Command::ShowSurface { id } => self.show(id, true),
            Command::HideSurface { id } => self.show(id, false),
            Command::DestroySurface { id } => {
                self.surfaces.remove(&id);
                self.stacking.retain(|&other| other != id);
                if self.under_pointer == id {
                    self.under_pointer = 0;
                }
            }
            Command::MoveResize { id, position, size } => {
                if let Some(surface) = self.surfaces.get_mut(&id) {
                    let frame = &mut surface.frame;
                    (frame.x, frame.y) = position.unwrap_or((frame.x, frame.y));
                    (frame.width, frame.height) = size.unwrap_or((frame.width, frame.height));
                    let Frame {
                        x,
                        y,
                        width,
                        height,
                    } = *frame;
                    let at = [id.into(), x.into(), y.into(), width.into(), height.into()];
                    self.send(Event::ConfigureNotify, &at)?;
                }
            }
            Command::Raise { id } => {
                self.stacking.retain(|&other| other != id);
                self.stacking.push(id);
            }
            Command::Roundtrip { id, tag } => {
                self.send(Event::RoundtripNotify, &[id.into(), tag.cast_signed()])?;
            }
            Command::Disconnected => return Err(io::Error::other("the server closed it")),
            Command::Drawing => {}
        }
        Ok(())
    }

    fn show(&mut self, id: u16, visible: bool) {
        if let Some(surface) = self.surfaces.get_mut(&id) {
            surface.visible = visible;
        }
    }

    fn surface_at(&self, (x, y): (i32, i32)) -> u16 {
        let covers = |id: &&u16| {
            self.surfaces
                .get(id)
                .is_some_and(|Surface { frame, visible }| {
                    let (left, top) = (i32::from(frame.x), i32::from(frame.y));
                    *visible
                        && (left..left + i32::from(frame.width)).contains(&x)
                        && (top..top + i32::from(frame.height)).contains(&y)
                })
        };
        self.stacking
            .iter()
            .rev()
            .find(covers)
            .copied()
            .unwrap_or(0)
    }

    fn move_pointer(&mut self, x: i32, y: i32) -> io::Result<()> {
        self.pointer = (x, y);
        let over = self.surface_at(self.pointer);
        if over != self.under_pointer {
            if self.under_pointer != 0 {
                self.pointer_event(Event::Leave, &[0])?;
            }
            self.under_pointer = over;
            self.pointer_event(Event::Enter, &[0])?;
        }
        self.pointer_event(Event::PointerMove, &[])
    }

    fn pointer_event(&mut self, event: Event, extra: &[i32]) -> io::Result<()> {
        let id = self.under_pointer;
        let origin = self
            .surfaces
            .get(&id)
            .map_or((0, 0), |s| (s.frame.x.into(), s.frame.y.into()));
        let (x, y) = self.pointer;
        let place = [
            id.into(),
            id.into(),
            x,
            y,
            x - origin.0,
            y - origin.1,
            self.held.0 | self.pressed,
        ];
        self.send(event, &[&place, extra].concat())
    }
}

fn keysym(key: Key) -> i32 {
    key.0.cast_signed()
}

/// The state is only ever half changed if a thread panicked, and then the test has failed anyway.
fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tries until it gets something or runs out of time.
pub(crate) fn wait_for<T>(limit: Duration, mut attempt: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(found) = attempt() {
            return Some(found);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }
}
