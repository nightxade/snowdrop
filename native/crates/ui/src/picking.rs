//! Files from outside of the app: chosen in the system's dialog, dropped, or pasted.

use std::io::Read;
use std::path::Path;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use snowdrop_core::backend::{FileData, Media, OutgoingFile};
use snowdrop_core::stores::custom_emoji::CUSTOM_EMOJI_MAX_BYTES;
use snowdrop_theme::custom::MAX_FILE_BYTES;
use snowdrop_view::compose::Picked;
use snowdrop_view::emoji::KINDS as EMOJI_KINDS;

use crate::background::in_background;

/// What a file is gets decided by its name and this much of it.
const LOOKED_AT: usize = 4096;
/// What Signal takes a photo from.
const PHOTOS: [&str; 4] = ["image/gif", "image/jpeg", "image/png", "image/webp"];
const FOLDER: &str = "Folders can't be attached. Choose files instead.";
const NOT_LOCAL: &str = "Only files on this computer can be attached.";

/// What files are chosen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// To send, as many as there are.
    Files,
    /// One picture, for a custom emoji.
    Picture,
    /// One picture that stands for someone, with what the dialog is called.
    Photo(&'static str),
    /// One theme.
    Theme,
}

/// Has the user choose files, in the dialog of their system.
pub fn choose_files(window: &gtk::Window, wanted: Wanted, then: Box<dyn FnOnce(Vec<gio::File>)>) {
    let dialog = gtk::FileDialog::builder().title("Upload a file").build();
    let kinds_of = match wanted {
        Wanted::Theme => "Theme files",
        _ => "Images",
    };
    let one = match wanted {
        Wanted::Files => None,
        Wanted::Picture => Some(("Add image", &EMOJI_KINDS[..])),
        Wanted::Photo(title) => Some((title, &PHOTOS[..])),
        Wanted::Theme => Some(("Choose a theme", &["application/json"][..])),
    };
    if let Some((title, kinds)) = one {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(kinds_of));
        for kind in kinds {
            filter.add_mime_type(kind);
        }
        dialog.set_title(title);
        dialog.set_default_filter(Some(&filter));
        dialog.open(
            Some(window),
            gio::Cancellable::NONE,
            move |chosen| match chosen {
                Ok(file) => then(vec![file]),
                Err(error) => log_refusal(&error),
            },
        );
        return;
    }
    dialog.open_multiple(
        Some(window),
        gio::Cancellable::NONE,
        move |chosen| match chosen {
            Ok(files) => then(files.iter::<gio::File>().flatten().collect()),
            Err(error) => log_refusal(&error),
        },
    );
}

fn log_refusal(error: &glib::Error) {
    if !error.matches(gtk::DialogError::Dismissed) {
        log::error!("no files can be chosen: {:?}", error.domain());
    }
}

/// Reads the picture for a custom emoji, though no more of it than shows that it is too large.
/// The error is for the user.
pub async fn read_picture(file: gio::File) -> Result<Media, String> {
    let reading = in_background(move || {
        let path = file.path().ok_or_else(|| NOT_LOCAL.to_owned())?;
        let picked = look(&path)?;
        let name = &picked.file.name;
        let mut bytes = Vec::new();
        let file = std::fs::File::open(&path).ok();
        let file = file.map(|file| file.take(CUSTOM_EMOJI_MAX_BYTES as u64 + 1));
        let read = file.and_then(|mut file| file.read_to_end(&mut bytes).ok());
        read.ok_or_else(|| format!("Couldn't open “{name}”."))?;
        Ok(Media {
            content_type: picked.file.content_type,
            bytes: bytes.into(),
        })
    });
    let failed = |_| "Could not add this emoji.".to_owned();
    reading.await.map_err(failed)?
}

/// Reads a theme file, though no more of it than shows that it is too large. The error is for the
/// user.
pub async fn read_theme(file: gio::File) -> Result<Vec<u8>, String> {
    let reading = in_background(move || {
        let path = file
            .path()
            .ok_or("Only a file on this computer can be a theme.")?;
        look(&path).map_err(|_| "Couldn’t open that file.")?;
        let mut bytes = Vec::new();
        let file = std::fs::File::open(&path).ok();
        let file = file.map(|file| file.take(MAX_FILE_BYTES as u64 + 1));
        let read = file.and_then(|mut file| file.read_to_end(&mut bytes).ok());
        read.map(|_| bytes).ok_or("Couldn’t open that file.")
    });
    let read = reading.await.unwrap_or(Err("Couldn’t open that file."));
    read.map_err(ToOwned::to_owned)
}

/// Reads a picture and makes it a photo as Signal has them. The error is for the user.
pub async fn read_photo(file: gio::File) -> Result<Media, String> {
    let reading = in_background(move || {
        let path = file.path()?;
        look(&path).ok()?;
        let bytes = std::fs::read(&path).ok()?;
        let photo = snowdrop_pictures::portrait(&bytes).ok()?;
        Some(Media {
            content_type: "image/jpeg".to_owned(),
            bytes: photo.into(),
        })
    });
    let photo = reading.await.ok().flatten();
    photo.ok_or_else(|| "Couldn't read that image. Pick a JPEG, PNG, GIF or WebP file.".to_owned())
}

/// The files that can be attached, and why the others can't. They stay where they are, and are
/// read when they are sent.
pub async fn look_at(files: Vec<gio::File>) -> (Vec<Picked>, Option<String>) {
    let looking = in_background(move || {
        let mut problem = None;
        let mut picked = Vec::new();
        for file in files {
            let path = file.path().ok_or_else(|| NOT_LOCAL.to_owned());
            match path.and_then(|path| look(&path)) {
                Ok(file) => picked.push(file),
                Err(why) => problem = problem.or(Some(why)),
            }
        }
        (picked, problem)
    });
    looking.await.unwrap_or_default()
}

fn look(path: &Path) -> Result<Picked, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let unread = |_| format!("Couldn't open “{name}”.");
    // Before it is opened: a pipe would wait for someone to write into it.
    let about = std::fs::metadata(path).map_err(unread)?;
    if about.is_dir() {
        return Err(FOLDER.to_owned());
    }
    if !about.is_file() {
        return Err(format!("Couldn't open “{name}”."));
    }
    let mut start = Vec::new();
    let file = std::fs::File::open(path).map_err(unread)?;
    let read = file.take(LOOKED_AT as u64).read_to_end(&mut start);
    read.map_err(unread)?;
    Ok(Picked {
        file: OutgoingFile {
            name: name.into_owned(),
            content_type: kind_of(path, &start),
            data: FileData::Disk(path.to_owned()),
            size: None,
            voice_note: false,
        },
        bytes: about.len(),
    })
}

fn kind_of(path: &Path, start: &[u8]) -> String {
    let (kind, _) = gio::content_type_guess(Some(path), start);
    // Not every system names kinds as mail does.
    gio::content_type_get_mime_type(&kind)
        .map_or_else(|| "application/octet-stream".to_owned(), Into::into)
}

/// The address of a web page comes as a list of files too, as from a browser.
pub fn is_web_page(file: &gio::File) -> bool {
    file.has_uri_scheme("https") || file.has_uri_scheme("http")
}

/// What there is to paste that is not text.
pub enum Pasted {
    Files(Vec<gio::File>),
    Picture(gdk::Texture),
    /// Nothing but text after all.
    Text,
}

/// Something is on the clipboard that may be a file or a picture. Text with a picture of itself,
/// as from a spreadsheet, is text.
pub fn may_have_files(clipboard: &gdk::Clipboard) -> bool {
    let formats = clipboard.formats().union_deserialize_types();
    let has = |kind: glib::Type| formats.contains_type(kind);
    has(gdk::FileList::static_type())
        || (has(gdk::Texture::static_type()) && !has(glib::Type::STRING))
}

pub async fn pasted(clipboard: &gdk::Clipboard) -> Result<Pasted, glib::Error> {
    let formats = clipboard.formats().union_deserialize_types();
    let priority = glib::Priority::DEFAULT;
    if formats.contains_type(gdk::FileList::static_type()) {
        let list = clipboard
            .read_value_future(gdk::FileList::static_type(), priority)
            .await?;
        let files = list.get::<gdk::FileList>().map(|list| list.files());
        let files = files.unwrap_or_default();
        let is_text = files.iter().all(is_web_page);
        return Ok(if is_text && formats.contains_type(glib::Type::STRING) {
            Pasted::Text
        } else {
            Pasted::Files(files)
        });
    }
    let picture = clipboard.read_texture_future().await?;
    Ok(picture.map_or(Pasted::Text, Pasted::Picture))
}

/// A pasted picture as a file.
pub async fn as_file(picture: gdk::Texture) -> Option<Picked> {
    let encoding = in_background(move || picture.save_to_png_bytes());
    let bytes = encoding.await.ok()?;
    let data: std::sync::Arc<[u8]> = (*bytes).into();
    Some(Picked {
        bytes: data.len() as u64,
        file: OutgoingFile {
            name: "pasted-image.png".to_owned(),
            content_type: "image/png".to_owned(),
            data: FileData::Memory(data),
            size: None,
            voice_note: false,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_name_and_its_start() {
        let folder = tempfile::tempdir().expect("there is room for one");
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).expect("it can be written");
            look(&path).expect("it can be looked at")
        };
        let text = write("notes.txt", b"hello");
        assert_eq!(text.file.name, "notes.txt");
        assert_eq!((&*text.file.content_type, text.bytes), ("text/plain", 5));
        let bare = write("picture", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
        assert_eq!(bare.file.content_type, "image/png");
    }

    #[test]
    fn a_folder_and_what_is_gone_are_refused() {
        let folder = tempfile::tempdir().expect("there is room for one");
        assert_eq!(look(folder.path()), Err(FOLDER.to_owned()));
        let gone = look(&folder.path().join("a.txt"));
        assert_eq!(gone, Err("Couldn't open “a.txt”.".to_owned()));
    }
}
