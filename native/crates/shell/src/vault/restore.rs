//! Vault → runtime restore (docs/agents/ENCRYPTION.md, "Restore"): decrypt the
//! manifest (falling back to `manifest.prev`), write every entry the caller's
//! filter accepts into the runtime dir, verify each one's hash, and set its
//! mtime back to what the manifest recorded.

use sha2::{Digest, Sha256};
use std::path::Path;

use crate::error::{Error, ErrorKind};

use super::manifest::{self, ManifestSource};
use super::{
    Vault, blobs, create_secure_dir, is_allowlisted, to_hex, validate_relpath, write_secure_file,
};

/// What a [`Vault::restore`] did.
#[derive(Debug, Clone)]
pub struct RestoreReport {
    /// Which manifest generation was used — [`ManifestSource::Empty`] only
    /// for an old vault that never committed (a new one has an empty
    /// generation 0).
    pub source: ManifestSource,
    /// How many entries `filter` accepted and were written.
    pub restored: usize,
}

pub(crate) fn restore(
    vault: &Vault,
    runtime_dir: &Path,
    filter: impl Fn(&str) -> bool,
) -> Result<RestoreReport, Error> {
    let (manifest, source) = manifest::load_with_fallback(&vault.dir, &vault.key, &vault.vault_id)?;
    create_secure_dir(runtime_dir)?;

    let mut restored = 0usize;
    for (relpath, entry) in &manifest.entries {
        validate_relpath(relpath)?;
        // Never restore a manifest entry outside signal-cli's own data dirs
        // (`super::ALLOWED_TOP_DIRS`) — defense in depth against a manifest
        // left over from before that allowlist existed (see its docs).
        if !is_allowlisted(relpath) || !filter(relpath) {
            continue;
        }
        restore_entry(vault, runtime_dir, relpath, entry)?;
        restored += 1;
    }
    Ok(RestoreReport { source, restored })
}

/// Restores one manifest entry by relpath, verified the same way a full
/// [`restore`] verifies every entry it writes — used by
/// `session::VaultSession::ensure_media` to hydrate a single on-demand media
/// file (docs/agents/ENCRYPTION.md, "Attachment budget"). `Ok(false)` if `relpath`
/// isn't tracked in the current manifest at all; nothing is written then.
///
/// Unlike a full restore, this runs while a sync may be walking the runtime
/// dir, so the file must appear whole or not at all: it's written (mtime
/// included) under a temporary name directly in `runtime_dir` — outside the
/// allowlisted top-level dirs, so a walk never sees it — and then renamed
/// into place. Anything half-written would otherwise look like a changed
/// file to that walk and replace the good blob with a truncated one.
pub(crate) fn restore_one(vault: &Vault, runtime_dir: &Path, relpath: &str) -> Result<bool, Error> {
    validate_relpath(relpath)?;
    if !is_allowlisted(relpath) {
        return Ok(false);
    }
    let (manifest, _source) =
        manifest::load_with_fallback(&vault.dir, &vault.key, &vault.vault_id)?;
    let Some(entry) = manifest.entries.get(relpath) else {
        return Ok(false);
    };
    #[cfg(test)]
    super::sync::test_hooks::fire(&vault.dir, "hydrate-manifest", relpath);
    let plaintext = read_entry(vault, relpath, entry)?;
    create_secure_dir(runtime_dir)?;

    let dest = runtime_dir.join(relpath);
    if let Some(parent) = dest.parent()
        && parent != runtime_dir
    {
        create_secure_dir(parent)?;
    }
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = runtime_dir.join(format!(
        ".hydrate-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let placed = write_secure_file(&tmp, &plaintext)
        .and_then(|()| set_mtime(&tmp, entry.mtime_ns))
        .and_then(|()| std::fs::rename(&tmp, &dest).map_err(|e| super::io_err(&dest, e)));
    if placed.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    placed?;
    Ok(true)
}

/// Reads and verifies one entry's blob: decrypts it and checks it against the
/// manifest's recorded hash.
fn read_entry(
    vault: &Vault,
    relpath: &str,
    entry: &manifest::ManifestEntry,
) -> Result<Vec<u8>, Error> {
    let id = blobs::id_from_hex(&entry.blob).ok_or_else(|| {
        Error::new(
            ErrorKind::VaultCorrupt,
            format!("vault: manifest entry {relpath:?} has a malformed blob id."),
        )
    })?;
    let plaintext = blobs::read(&vault.dir, &vault.key, &vault.vault_id, &id)?;

    let actual_sha256 = to_hex(&Sha256::digest(&plaintext));
    if actual_sha256 != entry.sha256 {
        return Err(Error::new(
            ErrorKind::VaultBlobCorrupt,
            format!("vault: blob for {relpath:?} doesn't match its recorded hash."),
        ));
    }
    Ok(plaintext)
}

fn restore_entry(
    vault: &Vault,
    runtime_dir: &Path,
    relpath: &str,
    entry: &manifest::ManifestEntry,
) -> Result<(), Error> {
    let plaintext = read_entry(vault, relpath, entry)?;

    let dest = runtime_dir.join(relpath);
    if let Some(parent) = dest.parent()
        && parent != runtime_dir
    {
        create_secure_dir(parent)?;
    }
    write_secure_file(&dest, &plaintext)?;
    set_mtime(&dest, entry.mtime_ns)
}

#[cfg(unix)]
#[allow(
    clippy::cast_possible_wrap,
    reason = "a file time: the seconds fit, the nanoseconds are under a billion"
)]
fn set_mtime(path: &Path, mtime_ns: u64) -> Result<(), Error> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|e| Error::new(ErrorKind::Internal, format!("vault: bad path: {e}")))?;
    let times = [
        libc::timespec {
            tv_sec: 0,
            tv_nsec: libc::UTIME_OMIT,
        },
        libc::timespec {
            tv_sec: (mtime_ns / 1_000_000_000) as libc::time_t,
            tv_nsec: (mtime_ns % 1_000_000_000) as i64,
        },
    ];
    // SAFETY: `c_path` is NUL-terminated and `times` holds the two entries the call reads; both outlive it.
    #[allow(unsafe_code)]
    let rc = unsafe { libc::utimensat(libc::AT_FDCWD, c_path.as_ptr(), times.as_ptr(), 0) };
    if rc != 0 {
        return Err(super::io_err(path, std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_mtime(_path: &Path, _mtime_ns: u64) -> Result<(), Error> {
    Ok(())
}

/// Reads a file's mtime back as nanoseconds since the epoch, the same units
/// a manifest entry stores it in — used by tests to confirm [`set_mtime`]
/// round-trips.
#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    reason = "a file time: the seconds fit, the nanoseconds are under a billion"
)]
pub(crate) fn mtime_ns(path: &Path) -> u64 {
    use std::time::{Duration, SystemTime};
    let modified = std::fs::metadata(path).unwrap().modified().unwrap();
    modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_nanos() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn set_mtime_round_trips() {
        // Removed on drop (rather than left under `/tmp/snowdrop-*` forever).
        let dir = tempfile::Builder::new()
            .prefix(&format!(
                "snowdrop-vault-restore-mtime-{}-",
                std::process::id()
            ))
            .tempdir()
            .unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, b"content").unwrap();

        let target_ns: u64 = 1_700_000_000_123_456_789;
        set_mtime(&path, target_ns).unwrap();
        assert_eq!(mtime_ns(&path), target_ns);
    }
}
