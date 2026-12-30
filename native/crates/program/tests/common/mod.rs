//! The real program, on a display, a bus and a desktop of its own, with a stand-in for signal-cli.
#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "each test uses its part, and ends where a step fails"
)]

pub mod desktop;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use desktop::Desktop;
use snowdrop_journey::{App, Button, Display, Key, Modifiers, Node};

pub const ROW: &str = ".sd-conversation-row";
pub const TITLE: &str = ".first-title";
pub const PASSPHRASE: &str = "a long passphrase";

/// What the program finds around it, and what it leaves for its next start.
pub struct Computer {
    desktop: Option<Desktop>,
    pub display: Display,
    /// What the shell looks through for signal-cli.
    programs: PathBuf,
    /// What the user chooses when they are asked for files.
    files: PathBuf,
    environment: Vec<(&'static str, PathBuf)>,
}

/// Cargo builds the examples beside the tests.
fn program() -> Command {
    let mut path = std::env::current_exe().unwrap();
    path.pop();
    path.pop();
    Command::new(path.join("examples/watched"))
}

impl Computer {
    pub fn new() -> Self {
        let mut computer = Self::without_a_desktop();
        computer.desktop = Some(Desktop::on(computer.display.bus().unwrap()));
        computer
    }

    /// Starts the desktop now, after what runs already.
    pub fn start_desktop(&self) -> Desktop {
        Desktop::on(self.display.bus().unwrap())
    }

    /// Nobody shows an icon or a notification here.
    pub fn without_a_desktop() -> Self {
        let display = Display::start(1200, 900).unwrap().with_bus().unwrap();
        let programs = display.folder().join("programs");
        fs::create_dir(&programs).unwrap();
        let files = display.folder().join("files");
        fs::create_dir(&files).unwrap();
        let mut computer = Self {
            desktop: None,
            display,
            programs,
            files,
            environment: Vec::new(),
        };
        let fake = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../scripts/fake-signal-cli/signal-cli");
        computer.use_signal_cli(&fake.canonicalize().unwrap());
        computer
    }

    /// Has the program find this one.
    pub fn use_signal_cli(&mut self, program: &Path) {
        let place = self.programs.join("signal-cli");
        let _ = fs::remove_file(&place);
        symlink(program, place).unwrap();
    }

    pub fn set(&mut self, variable: &'static str, path: &Path) {
        self.environment.push((variable, path.to_owned()));
    }

    /// The app before this one, with its chats: `crates/moving/tests/golden/old`.
    pub fn has_old_app(&self) {
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../moving/tests/golden/old");
        let data = self.display.folder().join("data");
        copy(&golden, &data.join("local.snowdrop.desktop"));
        let config = self.display.folder().join("snowdrop");
        fs::create_dir_all(&config).unwrap();
        let look = r#"{"appearance": {"themeId": "linen"}}"#;
        fs::write(config.join("config.json"), look).unwrap();
    }

    /// Puts a file where the user looks for one.
    pub fn has_file(&self, name: &str, bytes: &[u8]) {
        fs::write(self.files.join(name), bytes).unwrap();
    }

    pub fn has_picture(&self, name: &str) {
        self.has_file(name, &plain_picture());
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = program();
        let path = std::env::var("PATH").unwrap();
        command
            .args(arguments)
            .env("PATH", format!("{}:{path}", self.programs.display()))
            .env("SNOWDROP_CHOOSES", &self.files)
            .envs(self.environment.iter().cloned())
            .env("LANG", "C.UTF-8");
        command
    }

    pub fn start(&self, arguments: &[&str]) -> App<'_> {
        App::start(&self.display, self.command(arguments)).unwrap()
    }

    /// Starts it where it need not show a window.
    pub fn start_unseen(&self, arguments: &[&str]) -> App<'_> {
        App::start_unseen(&self.display, self.command(arguments)).unwrap()
    }

    /// Starts it although it runs already: it hands over what it was asked for, and ends.
    pub fn start_again(&self, arguments: &[&str]) -> ExitStatus {
        let mut command = self.command(arguments);
        self.display.attach(&mut command);
        command.status().unwrap()
    }

    pub fn desktop(&self) -> &Desktop {
        self.desktop.as_ref().unwrap()
    }

    /// Everything the program keeps on the disk.
    pub fn kept(&self) -> PathBuf {
        self.display.folder().join("data/snowdrop-native")
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if from.is_dir() {
            copy(&from, &to);
        } else {
            fs::copy(from, to).unwrap();
        }
    }
}

pub fn texts(nodes: &[Node]) -> Vec<&str> {
    nodes
        .iter()
        .filter_map(|node| node.text.as_deref())
        .collect()
}

pub fn titled(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |all| texts(all) == [title]);
}

pub fn press(app: &mut App<'_>, selector: &str, label: &str) {
    let of = |all: &[Node]| {
        let found = all.iter().find(|one| one.text.as_deref() == Some(label));
        found.cloned()
    };
    let all = app.wait_until(selector, |all| of(all).is_some());
    app.click_on(&of(&all).unwrap(), Button::Left).unwrap();
}

pub fn key(app: &App<'_>, key: Key) {
    app.display.key(key, Modifiers::NONE).unwrap();
}

fn typing(app: &mut App<'_>, field: &str) {
    app.wait_until(field, |all| all.first().is_some_and(|one| one.focused));
}

/// The first start of all, up to the choice of what to connect to. There is no keyring here.
pub fn protect(app: &mut App<'_>) {
    set_passphrase(app);
    app.wait_for(".welcome-demo");
}

pub fn set_passphrase(app: &mut App<'_>) {
    titled(app, "Protect your data");
    typing(app, ".passphrase .field .");
    app.display.type_text(PASSPHRASE).unwrap();
    key(app, Key::TAB);
    app.display.type_text(PASSPHRASE).unwrap();
    key(app, Key::ENTER);
    titled(app, "Create a recovery key?");
    press(app, ".button .", "Skip for now");
}

pub fn unlock(app: &mut App<'_>) {
    typing(app, ".first-fields .field .");
    app.display.type_text(PASSPHRASE).unwrap();
    key(app, Key::ENTER);
}

/// Connects to the account of the stand-in, where two messages wait.
pub fn use_account(app: &mut App<'_>) {
    connect(app);
    app.wait_until(ROW, |rows| rows.len() == 1);
}

/// Takes the first choice of what to connect to: signal-cli on this computer.
pub fn connect(app: &mut App<'_>) {
    app.wait_until(".welcome-choice", |all| {
        all.first().is_some_and(|one| one.focused)
    });
    key(app, Key::ENTER);
}

/// A picture of one colour, as PNG.
pub fn plain_picture() -> Vec<u8> {
    const SIDE: u32 = 96;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    let pixels = [40, 140, 90].repeat((SIDE * SIDE) as usize);
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    bytes
}
