//! The words about what opens the data on this computer: for the settings, and for the screens
//! before there is anything to open.

use snowdrop_core::storage::{KeyringKind, LockedBy};
use snowdrop_domain::text::trim;

/// The shortest passphrase the app accepts.
const SHORTEST: usize = 8;
const TOO_SHORT: &str = "Use at least 8 characters.";
pub const NO_MATCH: &str = "That doesn't match.";

/// How long the web app takes this to be: a hint must not change with the window.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// What is wrong with a new passphrase by itself.
pub fn passphrase_problem(passphrase: &str) -> Option<&'static str> {
    if passphrase.is_empty() {
        Some("Enter a passphrase.")
    } else if trim(passphrase).is_empty() {
        Some("Use more than spaces.")
    } else if length(passphrase) < SHORTEST {
        Some(TOO_SHORT)
    } else {
        None
    }
}

/// The same, once it was typed again.
pub fn new_passphrase_problem(passphrase: &str, again: &str) -> Option<&'static str> {
    passphrase_problem(passphrase).or_else(|| (passphrase != again).then_some(NO_MATCH))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    Weak,
    Fair,
    Good,
}

impl Strength {
    /// A rough hint. What makes guessing slow is how the key is made from it.
    pub fn of(passphrase: &str) -> Self {
        let kinds: [fn(char) -> bool; 4] = [
            |c| c.is_ascii_lowercase(),
            |c| c.is_ascii_uppercase(),
            |c| c.is_ascii_digit(),
            |c| !c.is_ascii_alphanumeric(),
        ];
        let kinds = kinds.iter().filter(|is| passphrase.chars().any(is)).count();
        match length(passphrase) {
            16.. => Self::Good,
            12.. if kinds >= 2 => Self::Good,
            SHORTEST.. => Self::Fair,
            _ => Self::Weak,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Weak => "weak",
            Self::Fair => "fair",
            Self::Good => "good",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Weak => "Weak passphrase",
            Self::Fair => "Fair passphrase",
            Self::Good => "Good passphrase",
        }
    }
}

/// A recovery key in groups of four, however it came.
pub fn recovery_groups(key: &str) -> Vec<String> {
    let clean: Vec<char> = key
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    clean
        .chunks(4)
        .map(|group| group.iter().collect())
        .collect()
}

/// Whether `typed` is the last group of `key`: the user has it before them.
pub fn is_last_group(key: &str, typed: &str) -> bool {
    recovery_groups(key)
        .last()
        .is_some_and(|last| *last == trim(typed).to_uppercase())
}

pub const fn keyring_name(kind: KeyringKind) -> &'static str {
    match kind {
        KeyringKind::SecretService => {
            "your system keyring (GNOME Keyring, KWallet, KeePassXC or similar)"
        }
        KeyringKind::MacKeychain => "the macOS Keychain",
        KeyringKind::WindowsCredentials => "Windows Credential Manager",
    }
}

/// Why the user has to unlock the app, and what the button that tries again says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WhyLocked {
    pub title: &'static str,
    pub body: &'static str,
    pub again: &'static str,
}

impl WhyLocked {
    /// `can_unlock`: there is a recovery key or a passphrase.
    pub const fn of(reason: Option<LockedBy>, can_unlock: bool) -> Self {
        let (title, body, again) = match (reason, can_unlock) {
            (Some(LockedBy::KeyringUnavailable), true) => (
                "No keyring is available",
                "Snowdrop couldn’t reach a keyring service on this system.",
                CHECK_KEYRING,
            ),
            (Some(LockedBy::KeyringUnavailable), false) => (
                "No keyring is available",
                "Snowdrop couldn’t reach a keyring service on this system. Without a recovery key \
                 or passphrase, the data on this computer can’t be opened.",
                CHECK_KEYRING,
            ),
            (Some(LockedBy::KeyringLocked), true) => (
                "Your keyring is locked",
                "Unlock it, then try again — or unlock with your recovery key or passphrase below.",
                CHECK_KEYRING,
            ),
            (Some(LockedBy::KeyringLocked), false) => (
                "Your keyring is locked",
                "Unlock it, then try again. There’s no recovery key or passphrase set up as a \
                 fallback, so until then, the data on this computer can’t be opened.",
                CHECK_KEYRING,
            ),
            (Some(LockedBy::KeyringSecretMissing), true) => (
                "Your keyring doesn’t have Snowdrop’s key",
                "This happens after switching keyrings. Unlock with your recovery key or \
                 passphrase, and Snowdrop will save its key to your current keyring.",
                CHECK_KEYRING,
            ),
            (Some(LockedBy::KeyringSecretMissing), false) => (
                "Your keyring doesn’t have Snowdrop’s key",
                "This happens after switching keyrings. Without a recovery key, the data on this \
                 computer can’t be opened.",
                CHECK_KEYRING,
            ),
            (Some(LockedBy::PassphraseRequired), _) => (
                "Enter your passphrase",
                "Snowdrop is set up to ask for a passphrase at every launch.",
                TRY_AGAIN,
            ),
            (None, true) => (
                "Snowdrop is locked",
                "Unlock with your recovery key or passphrase to continue.",
                TRY_AGAIN,
            ),
            (None, false) => (
                "Snowdrop is locked",
                "There’s no recovery key or passphrase set up, so the data on this computer can’t \
                 be opened.",
                TRY_AGAIN,
            ),
        };
        Self { title, body, again }
    }
}

const CHECK_KEYRING: &str = "Check keyring again";
const TRY_AGAIN: &str = "Try again";

/// What a new passphrase is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// The app is set up with it.
    SetUp,
    /// It unlocks the app. Fields the user has not come to yet are left alone.
    Unlock,
    /// It opens an exported file.
    Export,
}

/// What to say of a passphrase and the same typed again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judged {
    /// Below each field.
    pub hints: [Option<&'static str>; 2],
    /// Why it can't be used.
    pub problem: Option<&'static str>,
}

/// `is_tried`: the user is done typing, or thinks so. Nothing is said before.
pub fn judge(purpose: Purpose, [first, again]: [&str; 2], is_tried: bool) -> Judged {
    let problem = match purpose {
        Purpose::SetUp | Purpose::Unlock => passphrase_problem(first),
        Purpose::Export => (length(first) < SHORTEST).then_some(TOO_SHORT),
    };
    let other = (first != again).then_some(NO_MATCH);
    if purpose == Purpose::SetUp {
        let missing = again.is_empty().then_some("Confirm your passphrase.");
        let other = other.filter(|_| problem.is_none());
        return Judged {
            hints: [problem, other.and(missing).or(other)].map(|hint| hint.filter(|_| is_tried)),
            problem: problem.or(other),
        };
    }
    let is_said = |typed: &str| is_tried && (purpose == Purpose::Export || !typed.is_empty());
    Judged {
        hints: [
            problem.filter(|_| is_said(first)),
            other.filter(|_| is_said(again)),
        ],
        problem: problem.or(other),
    }
}
