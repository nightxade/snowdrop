//! The fonts Snowdrop brings along. They are never installed: only this process sees them.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::sync::OnceLock;

use gtk::prelude::*;

macro_rules! fonts {
    ($($name:literal),* $(,)?) => {
        &[$(include_bytes!(concat!("../fonts/", $name, ".ttf"))),*]
    };
}

/// One file for each group of scripts, as the web build has them.
const FONTS: &[&[u8]] = fonts![
    "inter-cyrillic",
    "inter-cyrillic-ext",
    "inter-greek",
    "inter-greek-ext",
    "inter-latin",
    "inter-latin-ext",
    "inter-vietnamese",
    "jetbrains-mono-cyrillic",
    "jetbrains-mono-cyrillic-ext",
    "jetbrains-mono-greek",
    "jetbrains-mono-latin",
    "jetbrains-mono-latin-ext",
    "jetbrains-mono-vietnamese",
];

/// Makes the fonts known to the app `window` is in. Without one the text falls back to what the
/// system has.
pub fn load(window: &gtk::Window) {
    /// Pango takes a file's path, and reads it again whenever it likes.
    static FILES: OnceLock<Vec<File>> = OnceLock::new();
    let Some(map) = window.pango_context().font_map() else {
        return;
    };
    FILES.get_or_init(|| {
        let add = |font: &&[u8]| {
            let file = nameless(font).map_err(|error| error.to_string())?;
            map.add_font_file(format!("/proc/self/fd/{}", file.as_raw_fd()))
                .map_err(|error| error.to_string())?;
            Ok(file)
        };
        FONTS
            .iter()
            .filter_map(|font| {
                add(font)
                    .inspect_err(|error: &String| log::warn!("a font could not be loaded: {error}"))
                    .ok()
            })
            .collect()
    });
}

/// A file that is in no folder and goes when the app does.
fn nameless(content: &[u8]) -> io::Result<File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(content)?;
    Ok(file)
}
