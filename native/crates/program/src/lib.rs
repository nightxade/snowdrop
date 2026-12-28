//! The program: puts the parts together, and starts and ends them.

mod arguments;
mod basis;
mod previews;
mod program;
mod region;

use std::cell::OnceCell;
use std::process::ExitCode;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use snowdrop_shell::{core_dumps, startup};

use arguments::Arguments;
use program::Program;

/// Not that of the app this one is to take over from: both can run.
const APPLICATION: &str = "local.snowdrop.native";

/// Runs it to its end. `started` is called once the program is the only one of its kind that runs,
/// before anything is shown.
pub fn run(started: impl Fn() + 'static) -> ExitCode {
    // First of all: what is in memory is not to be written to the disk.
    core_dumps::disable();
    startup::begin();
    let application = gtk::Application::new(
        Some(APPLICATION),
        gio::ApplicationFlags::HANDLES_COMMAND_LINE,
    );
    let program = Rc::new(OnceCell::<Rc<Program>>::new());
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
        started();
        match Program::start(application, arguments) {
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
