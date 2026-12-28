//! The program as it is, but a journey can look at it.

use std::process::ExitCode;

fn main() -> ExitCode {
    snowdrop_program::run(|| {
        snowdrop_inspector::start().expect("the socket is ours alone");
    })
}
