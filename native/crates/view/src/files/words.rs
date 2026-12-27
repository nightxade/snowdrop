//! What a file says of itself in each state.

use snowdrop_core::error::{Error, ErrorKind};
use snowdrop_domain::attachments::{AttachmentKind, attachment_kind, format_bytes};
use snowdrop_domain::message::Attachment;

use super::FileState;

const FROM_PHONE: &str = "Getting it from your phone…";

/// Why there is nothing to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Failure {
    /// The backend no longer has it, and has nothing to fetch it with.
    Missing,
    /// The server no longer has it.
    Expired,
    TooLarge,
    Timeout,
    /// It is here, but is not the picture it says it is.
    Unreadable,
    Download,
    /// signal-cli refused.
    Refused,
    /// The phone does not have it either.
    PhoneHasNone,
    PhoneIsSilent,
    /// The phone could not be asked.
    NotAsked,
}

impl Failure {
    /// By the kind alone where that says enough: the detail can name the file.
    pub fn of(error: &Error) -> Self {
        match error.kind {
            ErrorKind::Timeout => Self::Timeout,
            ErrorKind::TooLarge => Self::TooLarge,
            ErrorKind::User | ErrorKind::Io => {
                let detail = error.detail.to_ascii_lowercase();
                if detail.contains("no longer available") {
                    Self::Expired
                } else if detail.contains("could not find attachment") {
                    Self::Missing
                } else {
                    Self::Download
                }
            }
            ErrorKind::Unregistered
            | ErrorKind::UntrustedIdentity
            | ErrorKind::RateLimited
            | ErrorKind::CaptchaRejected
            | ErrorKind::InvalidParams
            | ErrorKind::MethodNotFound
            | ErrorKind::Internal => Self::Refused,
            _ => Self::Download,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Missing | Self::Expired | Self::PhoneHasNone | Self::PhoneIsSilent => {
                "No longer available"
            }
            Self::TooLarge => "Couldn't open here",
            Self::Timeout | Self::Download | Self::Refused => "Couldn't download",
            Self::Unreadable => "Couldn't display",
            Self::NotAsked => "Couldn't reach your phone",
        }
    }

    pub const fn detail(self) -> &'static str {
        match self {
            Self::Missing => "This file isn't on this device and can't be re-downloaded.",
            Self::Expired => "This file has expired and is no longer on the server.",
            Self::TooLarge => {
                "This file is too large to open in Snowdrop. Open it on your phone instead."
            }
            Self::Timeout => "Downloading this file took too long. Try again.",
            Self::Unreadable => "This file downloaded but couldn't be shown here.",
            Self::Download => "Downloading this file failed. Check your connection and try again.",
            Self::Refused => "Something went wrong downloading this file.",
            Self::PhoneHasNone => "Your phone doesn't have this file anymore.",
            Self::PhoneIsSilent => {
                "Your phone didn't answer — open Signal on your phone and try again."
            }
            Self::NotAsked => "The request didn't go through. Try again.",
        }
    }

    /// Whether another try could help.
    pub const fn can_retry(self) -> bool {
        !matches!(self, Self::Missing | Self::Expired | Self::TooLarge)
    }

    /// It is gone from here, and the phone may still have it.
    pub(super) const fn is_gone(self) -> bool {
        matches!(self, Self::Missing | Self::Expired)
    }

    /// The phone was asked in vain. Another try asks it again.
    pub(super) const fn is_phones(self) -> bool {
        matches!(
            self,
            Self::PhoneHasNone | Self::PhoneIsSilent | Self::NotAsked
        )
    }
}

/// The one thing that can be done about a file that is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Offer {
    Download,
    Retry,
    /// Has the phone send it again, which shows there.
    FromPhone,
}

impl Offer {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Download => "Download",
            Self::Retry => "Retry",
            Self::FromPhone => "Get from phone",
        }
    }
}

/// What stands where a file is, or would be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSays {
    pub says: String,
    /// In full, for a tooltip.
    pub detail: Option<&'static str>,
    /// It is not there, and is not coming by itself.
    pub failed: bool,
}

impl FileSays {
    /// In the place of a picture or a video. It says nothing while that is loading.
    pub fn tile(file: &Attachment, state: &FileState, offer: Option<Offer>, pending: bool) -> Self {
        let says = match state {
            FileState::Held => {
                let kind = match attachment_kind(file) {
                    AttachmentKind::Video => "Video",
                    _ => "Photo",
                };
                match file.size {
                    Some(size) => format!("{kind} · {}", format_bytes(size)),
                    None => kind.to_owned(),
                }
            }
            FileState::FromPhone => FROM_PHONE.to_owned(),
            FileState::Unavailable if !pending => "Not available".to_owned(),
            FileState::Failed(why) => why_not(*why, offer).0.to_owned(),
            FileState::Unavailable | FileState::Loading | FileState::Ready(_) => String::new(),
        };
        Self::with(says, state, offer, pending)
    }

    /// Under the name of any other file.
    pub fn card(file: &Attachment, state: &FileState, offer: Option<Offer>, pending: bool) -> Self {
        let size = file.size.map(format_bytes);
        let says = match state {
            FileState::Held => match size {
                Some(size) => format!("{size} · not downloaded"),
                None => "Not downloaded".to_owned(),
            },
            FileState::Loading | FileState::Unavailable if pending => "Uploading…".to_owned(),
            FileState::Loading => "Preparing…".to_owned(),
            FileState::Unavailable => "Not available on this device".to_owned(),
            FileState::FromPhone => FROM_PHONE.to_owned(),
            FileState::Failed(why) => why_not(*why, offer).0.to_owned(),
            FileState::Ready(_) => size.unwrap_or_default(),
        };
        Self::with(says, state, offer, pending)
    }

    fn with(says: String, state: &FileState, offer: Option<Offer>, pending: bool) -> Self {
        Self {
            says,
            detail: match state {
                FileState::Failed(why) => Some(why_not(*why, offer).1),
                _ => None,
            },
            failed: match state {
                FileState::Failed(_) => true,
                FileState::Unavailable => !pending,
                _ => false,
            },
        }
    }
}

const fn why_not(why: Failure, offer: Option<Offer>) -> (&'static str, &'static str) {
    if matches!(offer, Some(Offer::FromPhone)) {
        return (
            "Not on this device",
            "This file isn't on this device. Your phone can send it again, which shows a \
             notification there.",
        );
    }
    (why.label(), why.detail())
}

/// What a tile is called: the file's name, or what it is.
pub fn title(file: &Attachment) -> &str {
    file.file_name.as_deref().unwrap_or_else(|| {
        if super::is_media(file) {
            match attachment_kind(file) {
                AttachmentKind::Video => "Video",
                _ => "Image",
            }
        } else {
            "Untitled file"
        }
    })
}
