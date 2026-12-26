//! Where a file waits on its way to signal-cli (docs/agents/ENCRYPTION.md, "Outgoing attachments").
//!
//! A big file sent as a base64 `data:` URI inside one JSON-RPC line made signal-cli's reader refuse the line (and, before
//! its patch 0030, exit). `send` also takes a file *path*, so the desktop shell stages the bytes in a private scratch
//! folder, hands the UI the path to give to `send`, and removes the file once the send has answered.
//!
//! The file is the user's plaintext, so the folder lives where plaintext may live: the RAM-backed runtime folder
//! (`$XDG_RUNTIME_DIR/<app id>/outgoing`, tmpfs, never the disk; `vault::runtime`). When there is none the staging is
//! refused and the file is sent inline instead.
//!
//! - The folder is `0700`; each file sits alone in a folder of its own named by 128 random bits, mode `0700`, and the
//!   file is `0600`. The file keeps the user's file name (signal-cli takes the name sent from the path's last part),
//!   cut down to one plain path component.
//! - Nothing here is ever read back: the files are only written, deleted, and swept.
//! - The folder is emptied at start (a crash leaves files behind) and at exit, and every send removes its own file
//!   whether the send worked or not.
//! - `owns` is what lets a request from the UI carry a path at all (`rpc_guard`): only `<folder>/<32 hex>/<name>` that is
//!   a regular file this module wrote. The UI cannot make signal-cli read anything else.

use std::fs;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, ErrorKind};

/// The largest file staged: Snowdrop's own limit on an attachment (`MAX_ATTACHMENT_BYTES`, 100 MiB).
pub const MAX_STAGED_BYTES: usize = 100 * 1024 * 1024;

/// The longest file name kept, in bytes (most filesystems allow 255 for one component).
const MAX_NAME_BYTES: usize = 200;

/// Random bytes in a file's folder name.
const TOKEN_BYTES: usize = 16;

pub struct AttachmentScratch {
    root: PathBuf,
}

impl AttachmentScratch {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Creates the folder (`0700`, also when it already existed with looser rights) and empties it.
    pub fn prepare(&self) -> Result<(), Error> {
        self.ensure_root()?;
        self.sweep();
        Ok(())
    }

    fn ensure_root(&self) -> Result<(), Error> {
        let fail = |e: std::io::Error| {
            Error::new(
                ErrorKind::Internal,
                format!("Couldn't prepare the attachment folder: {e}"),
            )
        };
        if let Ok(meta) = fs::symlink_metadata(&self.root)
            && !meta.file_type().is_dir()
        {
            return Err(Error::new(
                ErrorKind::Internal,
                "The attachment folder is not a plain folder.",
            ));
        }
        fs::create_dir_all(&self.root).map_err(fail)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700)).map_err(fail)?;
        }
        Ok(())
    }

    /// Removes everything in the folder (not the folder), links included and never followed. Best effort.
    pub fn sweep(&self) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // `file_type` of a directory entry does not follow a link, and `remove_dir_all` does not either.
            let removed = match entry.file_type() {
                Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
                _ => fs::remove_file(&path),
            };
            if let Err(e) = removed {
                log::warn!("attachment scratch: couldn't remove a leftover entry: {e}");
            }
        }
    }

    /// Stages `bytes` as a file named like `file_name` and returns its path.
    pub fn write(&self, file_name: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
        if bytes.len() > MAX_STAGED_BYTES {
            return Err(Error::new(
                ErrorKind::Config,
                "That file is larger than 100 MB.",
            ));
        }
        self.ensure_root()?;
        let fail = |e: std::io::Error| {
            Error::new(
                ErrorKind::Internal,
                format!("Couldn't stage the attachment: {e}"),
            )
        };
        let mut token = [0u8; TOKEN_BYTES];
        getrandom::getrandom(&mut token).map_err(|e| {
            Error::new(
                ErrorKind::Internal,
                format!("No randomness for the attachment folder: {e}"),
            )
        })?;
        let folder = self
            .root
            .join(token.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.create(&folder).map_err(fail)?;
        let path = folder.join(plain_file_name(file_name));
        let written = (|| {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&path)?;
            file.write_all(bytes)?;
            file.flush()
        })();
        match written {
            Ok(()) => Ok(path),
            Err(e) => {
                let _ = fs::remove_dir_all(&folder);
                Err(fail(e))
            }
        }
    }

    /// `(folder, file)` when `path` is spelled `<root>/<32 lowercase hex>/<one name>`, by its text alone.
    fn parts(&self, path: &str) -> Option<(PathBuf, PathBuf)> {
        let path = Path::new(path);
        if !path.is_absolute() {
            return None;
        }
        let mut parts = path.strip_prefix(&self.root).ok()?.components();
        let (Component::Normal(token), Some(Component::Normal(_)), None) =
            (parts.next()?, parts.next(), parts.next())
        else {
            return None;
        };
        let token = token.to_str()?;
        let is_token = token.len() == TOKEN_BYTES * 2
            && token
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        is_token.then(|| (self.root.join(token), path.to_owned()))
    }

    /// Removes a staged file and the folder it sits in. A path that is not one of ours is an error and nothing is
    /// touched; one already gone is fine.
    pub fn remove(&self, path: &str) -> Result<(), Error> {
        let Some((folder, _)) = self.parts(path) else {
            return Err(Error::new(
                ErrorKind::Config,
                "That is not a staged attachment.",
            ));
        };
        match fs::symlink_metadata(&folder) {
            Ok(meta) if meta.file_type().is_dir() => fs::remove_dir_all(&folder),
            // Something put a link there: the link goes, what it points at is never touched.
            Ok(_) => fs::remove_file(&folder),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
        .map_err(|e| {
            Error::new(
                ErrorKind::Internal,
                format!("Couldn't remove a staged attachment: {e}"),
            )
        })
    }

    /// Whether `path` is a regular file this module staged: `<folder>/<32 lowercase hex>/<one plain name>`, no links.
    pub fn owns(&self, path: &str) -> bool {
        let Some((folder, file)) = self.parts(path) else {
            return false;
        };
        let is = |path: &Path, want_dir: bool| {
            fs::symlink_metadata(path).is_ok_and(|m| {
                if want_dir {
                    m.file_type().is_dir()
                } else {
                    m.file_type().is_file()
                }
            })
        };
        is(&folder, true) && is(&file, false)
    }
}

/// `name` as one plain path component: the last part after a `/` or `\`, no control characters, never empty, `.` or
/// `..`, and at most [`MAX_NAME_BYTES`] bytes (the extension is kept when the name is cut).
pub fn plain_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last.chars().filter(|c| !c.is_control()).collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return "file".to_owned();
    }
    if cleaned.len() <= MAX_NAME_BYTES {
        return cleaned.to_owned();
    }
    let (stem, extension) = match cleaned.rfind('.') {
        Some(at) if at > 0 && cleaned.len() - at <= 20 => cleaned.split_at(at),
        _ => (cleaned, ""),
    };
    let mut end = (MAX_NAME_BYTES - extension.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{extension}", &stem[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use tempfile::TempDir;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn scratch() -> (TempDir, AttachmentScratch) {
        let base = tempfile::Builder::new()
            .prefix("snowdrop-scratch-test-")
            .tempdir()
            .unwrap();
        let scratch = AttachmentScratch::new(base.path().join("outgoing"));
        scratch.prepare().unwrap();
        (base, scratch)
    }

    #[test]
    fn the_folder_is_private_even_when_it_existed_with_looser_rights() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("outgoing");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
        let scratch = AttachmentScratch::new(root.clone());
        scratch.prepare().unwrap();
        assert_eq!(mode(&root), 0o700);
    }

    #[test]
    fn a_staged_file_is_private_keeps_its_name_and_sits_alone_in_a_private_folder() {
        let (_base, scratch) = scratch();
        let path = scratch.write("big file.zip", b"the bytes").unwrap();
        assert_eq!(path.file_name().unwrap(), "big file.zip");
        assert_eq!(fs::read(&path).unwrap(), b"the bytes");
        assert_eq!(mode(&path), 0o600);
        let folder = path.parent().unwrap();
        assert_eq!(mode(folder), 0o700);
        assert_eq!(folder.parent().unwrap(), scratch.root());
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
        assert_eq!(fs::read_dir(scratch.root()).unwrap().count(), 1);
    }

    #[test]
    fn the_folder_name_is_128_random_bits_that_do_not_repeat() {
        let (_base, scratch) = scratch();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..50 {
            let path = scratch.write("a.txt", b"x").unwrap();
            let token = path
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            assert_eq!(token.len(), 32);
            assert!(
                token
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{token}"
            );
            assert!(seen.insert(token), "a repeated folder name");
        }
    }

    #[test]
    fn a_hostile_or_odd_name_becomes_one_plain_component_inside_the_folder() {
        let (_base, scratch) = scratch();
        for name in [
            "../../etc/passwd",
            "a/b/c.txt",
            "..\\..\\x.txt",
            "..",
            ".",
            "",
            "  ",
            "nul\0byte.txt",
            "line\nbreak.txt",
            "/abs.txt",
        ] {
            let path = scratch.write(name, b"x").unwrap();
            assert!(scratch.owns(path.to_str().unwrap()), "{name:?} -> {path:?}");
            assert_eq!(
                path.parent().unwrap().parent().unwrap(),
                scratch.root(),
                "{name:?}"
            );
            let kept = path.file_name().unwrap().to_str().unwrap();
            assert!(
                !kept.is_empty() && kept != "." && kept != "..",
                "{name:?} -> {kept:?}"
            );
            assert!(
                !kept.contains(['/', '\\', '\0', '\n']),
                "{name:?} -> {kept:?}"
            );
        }
        assert_eq!(plain_file_name("../../etc/passwd"), "passwd");
        assert_eq!(plain_file_name("C:\\Users\\me\\photo.png"), "photo.png");
        assert_eq!(
            plain_file_name("holiday photos 2026.jpg"),
            "holiday photos 2026.jpg"
        );
        assert_eq!(plain_file_name(""), "file");
        assert_eq!(plain_file_name(".."), "file");
    }

    #[test]
    fn a_long_name_is_cut_but_keeps_its_extension() {
        let long = format!("{}.tar.gz", "a".repeat(400));
        let name = plain_file_name(&long);
        assert!(name.len() <= MAX_NAME_BYTES, "{}", name.len());
        assert!(name.ends_with(".gz"), "{name}");
        let multibyte = format!("{}.png", "é".repeat(300));
        let name = plain_file_name(&multibyte);
        assert!(
            name.len() <= MAX_NAME_BYTES && name.ends_with(".png"),
            "{name}"
        );
        let (_base, scratch) = scratch();
        scratch.write(&long, b"x").unwrap();
    }

    #[test]
    fn a_file_over_the_limit_is_refused_and_nothing_is_left() {
        let (_base, scratch) = scratch();
        let too_big = vec![0u8; MAX_STAGED_BYTES + 1];
        let error = scratch.write("big.bin", &too_big).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Config);
        assert_eq!(fs::read_dir(scratch.root()).unwrap().count(), 0);
    }

    #[test]
    fn the_sweep_at_start_removes_what_a_crash_left_links_included_and_never_follows_them() {
        let (base, scratch) = scratch();
        let left = scratch.write("left.txt", b"x").unwrap();
        fs::write(scratch.root().join("stray-file"), b"y").unwrap();
        fs::create_dir_all(scratch.root().join("stray-dir/inner")).unwrap();
        let outside = base.path().join("outside-dir");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("precious"), b"keep").unwrap();
        symlink(&outside, scratch.root().join("link-to-dir")).unwrap();
        symlink(
            outside.join("precious"),
            scratch.root().join("link-to-file"),
        )
        .unwrap();

        scratch.prepare().unwrap();

        assert!(!left.exists());
        assert_eq!(fs::read_dir(scratch.root()).unwrap().count(), 0);
        assert_eq!(
            fs::read(outside.join("precious")).unwrap(),
            b"keep",
            "a link was followed"
        );
        assert_eq!(mode(scratch.root()), 0o700);
    }

    #[test]
    fn removing_deletes_the_file_and_its_folder_and_is_fine_twice() {
        let (_base, scratch) = scratch();
        let path = scratch.write("a.txt", b"x").unwrap();
        let folder = path.parent().unwrap().to_owned();
        scratch.remove(path.to_str().unwrap()).unwrap();
        assert!(!path.exists() && !folder.exists());
        assert!(scratch.root().is_dir());
        scratch.remove(path.to_str().unwrap()).unwrap();
    }

    #[test]
    fn removing_a_path_that_is_not_ours_touches_nothing() {
        let (base, scratch) = scratch();
        let outside = base.path().join("outside.txt");
        fs::write(&outside, b"keep").unwrap();
        let staged = scratch.write("a.txt", b"x").unwrap();
        let sneaky = format!("{}/../../outside.txt", staged.parent().unwrap().display());
        for bad in [
            outside.to_str().unwrap(),
            sneaky.as_str(),
            scratch.root().to_str().unwrap(),
            "relative.txt",
            "",
            "/etc/passwd",
        ] {
            assert_eq!(
                scratch.remove(bad).unwrap_err().kind,
                ErrorKind::Config,
                "{bad}"
            );
        }
        assert_eq!(fs::read(&outside).unwrap(), b"keep");
        assert!(staged.exists());
        assert!(scratch.root().is_dir());
    }

    #[test]
    fn only_a_regular_file_we_staged_is_owned() {
        let (base, scratch) = scratch();
        let staged = scratch.write("a.txt", b"x").unwrap();
        let folder = staged.parent().unwrap();
        assert!(scratch.owns(staged.to_str().unwrap()));

        // Not ours: outside, the folder itself, a level too high or too low, odd spellings, a name that is not hex.
        let outside = base.path().join("outside.txt");
        fs::write(&outside, b"x").unwrap();
        let deeper = folder.join("deeper");
        fs::create_dir(&deeper).unwrap();
        fs::write(deeper.join("b.txt"), b"x").unwrap();
        let not_hex = scratch.root().join("not-hex-at-all-not-hex-at-all-xx");
        fs::create_dir(&not_hex).unwrap();
        fs::write(not_hex.join("c.txt"), b"x").unwrap();
        let sneaky = format!(
            "{}/../{}/a.txt",
            folder.display(),
            folder.file_name().unwrap().to_str().unwrap()
        );
        let upper = staged.to_str().unwrap().to_uppercase();
        for bad in [
            outside.to_str().unwrap(),
            scratch.root().to_str().unwrap(),
            folder.to_str().unwrap(),
            deeper.join("b.txt").to_str().unwrap(),
            not_hex.join("c.txt").to_str().unwrap(),
            sneaky.as_str(),
            upper.as_str(),
            "a.txt",
            "",
            "/etc/passwd",
        ] {
            assert!(!scratch.owns(bad), "{bad}");
        }
        // Gone is not owned; a directory or a link in the place of the file is not owned.
        let gone = scratch.write("gone.txt", b"x").unwrap();
        fs::remove_file(&gone).unwrap();
        assert!(!scratch.owns(gone.to_str().unwrap()));
        let linked = scratch.write("link.txt", b"x").unwrap();
        fs::remove_file(&linked).unwrap();
        symlink(&outside, &linked).unwrap();
        assert!(
            !scratch.owns(linked.to_str().unwrap()),
            "a link to another file"
        );
        let in_a_linked_folder = scratch.write("f.txt", b"x").unwrap();
        let folder = in_a_linked_folder.parent().unwrap().to_owned();
        let moved = base.path().join("moved-folder");
        fs::rename(&folder, &moved).unwrap();
        symlink(&moved, &folder).unwrap();
        assert!(
            !scratch.owns(in_a_linked_folder.to_str().unwrap()),
            "a link in place of the folder"
        );
    }
}
