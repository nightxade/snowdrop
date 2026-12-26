//! The shell's failures as the app's.

use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_shell::error::{Error as ShellError, ErrorKind as ShellKind};
use snowdrop_shell::redact::redact_home_dir;
use snowdrop_signal_cli::errors::{Circumstances, signal_error};

fn kind(kind: ShellKind) -> ErrorKind {
    match kind {
        ShellKind::Unreachable => ErrorKind::Unreachable,
        ShellKind::Timeout => ErrorKind::Timeout,
        ShellKind::NotInstalled => ErrorKind::NotInstalled,
        ShellKind::Config => ErrorKind::Config,
        ShellKind::InvalidResponse => ErrorKind::InvalidResponse,
        ShellKind::Cancelled => ErrorKind::Cancelled,
        ShellKind::Aborted => ErrorKind::Aborted,
        ShellKind::KeyringUnavailable => ErrorKind::KeyringUnavailable,
        ShellKind::KeyringLocked => ErrorKind::KeyringLocked,
        ShellKind::KeyringCorrupt => ErrorKind::KeyringCorrupt,
        ShellKind::KeyringSecretMissing => ErrorKind::KeyringSecretMissing,
        ShellKind::AuthFailed => ErrorKind::AuthFailed,
        ShellKind::SlotMissing => ErrorKind::SlotMissing,
        ShellKind::LastUnlockMethod => ErrorKind::LastUnlockMethod,
        ShellKind::KeysFileCorrupt => ErrorKind::KeysFileCorrupt,
        ShellKind::RecoveryCodeTypo => ErrorKind::RecoveryCodeTypo,
        ShellKind::VaultCorrupt => ErrorKind::VaultCorrupt,
        ShellKind::VaultBlobCorrupt => ErrorKind::VaultBlobCorrupt,
        ShellKind::NoRamDir => ErrorKind::NoRamDir,
        ShellKind::AlreadyRunning => ErrorKind::AlreadyRunning,
        ShellKind::StorageLocked => ErrorKind::StorageLocked,
        ShellKind::Internal => ErrorKind::Internal,
    }
}

/// A failure of the shell itself. The home folder, which names the user, is left out.
pub fn to_core(error: &ShellError) -> Error {
    Error::new(kind(error.kind), redact_home_dir(&error.message))
}

/// A failure while reaching signal-cli. What only storage or the installer can say means nothing
/// there and is an internal error, except what the interface has its own words for.
pub(crate) fn on_the_way(error: &ShellError) -> Error {
    let kind = match error.kind {
        // Unlocking takes the user: trying again does not.
        ShellKind::StorageLocked => ErrorKind::Config,
        known @ (ShellKind::Unreachable
        | ShellKind::Timeout
        | ShellKind::NotInstalled
        | ShellKind::Config
        | ShellKind::InvalidResponse
        | ShellKind::Aborted
        | ShellKind::VaultCorrupt
        | ShellKind::VaultBlobCorrupt
        | ShellKind::NoRamDir) => kind(known),
        _ => ErrorKind::Internal,
    };
    signal_error(
        kind,
        redact_home_dir(&error.message),
        Circumstances::default(),
    )
}
