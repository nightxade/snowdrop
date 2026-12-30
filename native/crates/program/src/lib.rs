//! The program: puts the parts together, and starts and ends them.

mod arguments;
mod basis;
mod freezes;
mod old_app;
mod previews;
mod program;
mod region;

use std::cell::OnceCell;
use std::fmt;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_shell::{core_dumps, startup};
use snowdrop_ui::{ChooseFiles, choose_files};

use arguments::Arguments;
use program::Program;

/// Not that of the app this one is to take over from: both can run.
const APPLICATION: &str = "local.snowdrop.native";

/// What the program asks of the world, which a journey answers itself.
pub struct Outside {
    /// Told once the program is the only one of its kind that runs, before anything is shown.
    pub started: Box<dyn Fn()>,
    /// Has the user choose files.
    pub choose_files: Box<ChooseFiles>,
    /// Looks at the links the user writes. Without one they are looked up on the web.
    pub link_previews: Option<Rc<dyn LinkPreviews>>,
    /// How long a program that is to start in the tray waits for one, before it shows its window.
    pub tray_within: Duration,
}

impl fmt::Debug for Outside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Outside").finish_non_exhaustive()
    }
}

impl Default for Outside {
    fn default() -> Self {
        Self {
            started: Box::new(|| ()),
            choose_files: Box::new(choose_files),
            link_previews: None,
            tray_within: Duration::from_secs(5),
        }
    }
}

/// Runs the program to its end.
pub fn run(outside: Outside) -> ExitCode {
    // First of all: what is in memory is not to be written to the disk.
    core_dumps::disable();
    startup::begin();
    let application = gtk::Application::new(
        Some(APPLICATION),
        gio::ApplicationFlags::HANDLES_COMMAND_LINE,
    );
    let program = Rc::new(OnceCell::<Rc<Program>>::new());
    let outside = Rc::new(outside);
    let runs = Rc::clone(&program);
    // A second start only hands over its arguments, and ends.
    application.connect_command_line(move |application, line| {
        let given = line.arguments();
        let given: Vec<_> = given
            .iter()
            .map(|one| one.to_string_lossy().into_owned())
            .collect();
        let arguments = Arguments::read(&given);
        if let Some(program) = runs.get() {
            program.started_again(arguments);
            return glib::ExitCode::SUCCESS;
        }
        (outside.started)();
        match Program::start(application, &outside, arguments) {
            Ok(program) => {
                let _ = runs.set(program);
                glib::ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Snowdrop can't start: {error}");
                glib::ExitCode::FAILURE
            }
        }
    });
    let ended = application.run();
    if let Some(program) = program.get() {
        program.end();
    }
    ended.into()
}
