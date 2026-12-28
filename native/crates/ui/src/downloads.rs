//! Keeps a file from a chat in the user's own folder. Its name is the sender's choice, so only as
//! much of it is used as makes a plain file there.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::glib;
use snowdrop_core::backend::Media;
use snowdrop_core::stores::ui::ToastKind;

use crate::background::in_background;
use crate::context::Context;

/// The longest name, in bytes, with room left for a number: most disks take 255.
const LONGEST: usize = 200;
const LONGEST_ENDING: usize = 20;
const NAMELESS: &str = "Untitled file";
/// Copies of one name before it is given up.
const COPIES: usize = 10_000;

/// Writes a new file, and never over one that is there.
fn save(folder: &Path, name: Option<&str>, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = plain(name.unwrap_or_default());
    let (stem, ending) = parts(&name);
    for copy in 0..COPIES {
        let path = folder.join(match copy {
            0 => name.clone(),
            copy => format!("{stem} ({copy}){ending}"),
        });
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let written = file.write_all(bytes);
                if written.is_err() {
                    // Half a file is worse than none.
                    let _ = fs::remove_file(&path);
                }
                return written.map(|()| path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// "photo" and ".jpg". A dot far from the end begins no ending.
fn parts(name: &str) -> (&str, &str) {
    let dot = name.rfind('.').filter(|at| *at > 0);
    let dot = dot.filter(|at| name.len() - at <= LONGEST_ENDING);
    name.split_at(dot.unwrap_or(name.len()))
}

/// The name without what would lead elsewhere, hide the file, or show it as what it is not.
fn plain(name: &str) -> String {
    let turns_text = |c| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !turns_text(*c))
        .map(|c| if matches!(c, '/' | '\\') { '_' } else { c })
        .collect();
    let name = name.trim().trim_start_matches('.').trim_start();
    if name.is_empty() {
        return NAMELESS.to_owned();
    }
    let (stem, ending) = parts(name);
    let mut end = stem.len().min(LONGEST - ending.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ending}", &stem[..end])
}

/// Writes a file the user asked for. Why it could not is in words.
pub fn write(
    folder: &Path,
    name: Option<String>,
    media: Media,
) -> impl Future<Output = Result<(), String>> + use<> {
    let folder = folder.to_path_buf();
    async move {
        let save = move || save(&folder, name.as_deref(), &media.bytes);
        let failed = match in_background(save).await {
            Ok(Ok(_)) => return Ok(()),
            Ok(Err(error)) => error.kind().to_string(),
            Err(_) => "it stopped".to_owned(),
        };
        log::warn!("a file was not saved: {failed}");
        Err("Couldn’t save the file".to_owned())
    }
}

/// Saves a file that the user asked to keep. Only a failure is told.
pub fn keep(context: &Context, name: Option<String>, media: Media) {
    let (app, written) = (
        Rc::clone(&context.app),
        write(&context.downloads, name, media),
    );
    glib::spawn_future_local(async move {
        if let Err(why) = written.await {
            app.tell(ToastKind::Error, why);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stays_in_the_folder() {
        for (sent, kept) in [
            ("plan.pdf", "plan.pdf"),
            ("../../.bashrc", "_.._.bashrc"),
            ("/etc/passwd", "_etc_passwd"),
            ("..\\evil.exe", "_evil.exe"),
            (".hidden", "hidden"),
            (" .. ", NAMELESS),
            ("", NAMELESS),
            ("a\0b\nc", "abc"),
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
        ] {
            assert_eq!(plain(sent), kept, "{sent:?}");
        }
    }

    #[test]
    fn a_long_name_keeps_its_ending() {
        let name = plain(&format!("{}.tar", "é".repeat(300)));
        assert!(name.len() <= LONGEST && name.ends_with("é.tar"));
        let name = plain(&format!("a.{}", "b".repeat(300)));
        assert_eq!(name.len(), LONGEST);
    }

    #[test]
    fn nothing_is_written_over() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = folder.path().join("new");
        let save = |bytes: &[u8]| save(&folder, Some("a.txt"), bytes).expect("it is saved");
        assert_eq!(save(b"one"), folder.join("a.txt"));
        assert_eq!(save(b"two"), folder.join("a (1).txt"));
        assert_eq!(save(b"three"), folder.join("a (2).txt"));
        assert_eq!(fs::read(folder.join("a.txt")).expect("it is there"), b"one");
        assert_eq!(
            fs::read(folder.join("a (2).txt")).expect("it is there"),
            b"three"
        );
    }
}
