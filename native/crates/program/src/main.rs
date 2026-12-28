// Without it Windows opens a console beside the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use snowdrop_program::Outside;

fn main() -> ExitCode {
    snowdrop_program::run(Outside::default())
}
