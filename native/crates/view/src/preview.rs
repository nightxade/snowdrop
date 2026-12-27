//! The card of a link: what the sender's app found there. Nothing here ever asks the address.

use std::fmt;
use std::rc::Rc;

use snowdrop_core::backend::MessageRef;
use snowdrop_domain::Message;
use snowdrop_domain::links::{explicit, host};
use snowdrop_domain::message::Attachment;

use crate::files::{Attached, fitted_into, is_held};
use crate::look::Look;

/// What its picture is fitted into, in px of the design.
const LARGE: (u32, u32) = (400, 220);
const SMALL: (u32, u32) = (80, 80);

#[derive(Clone, PartialEq, Eq)]
pub struct Preview {
    pub url: String,
    /// "example.com", as it would be looked up: no letters that only look like others.
    pub host: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub picture: Option<PreviewPicture>,
    /// Someone's in a message request: it leads nowhere yet.
    pub held: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct PreviewPicture {
    /// To be fetched like any file of the message.
    pub file: Attached,
    /// Large and below the words, not small and beside them.
    pub wide: bool,
    pub size: (u32, u32),
}

/// Quiet about where it leads.
impl fmt::Debug for Preview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Preview").finish_non_exhaustive()
    }
}

impl fmt::Debug for PreviewPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreviewPicture").finish_non_exhaustive()
    }
}

/// Such as the banner of an article.
fn is_wide(picture: &Attachment) -> bool {
    let sides = picture.width.zip(picture.height);
    sides.is_some_and(|(wide, high)| {
        wide > 0 && high > 0 && u64::from(wide) * 10 >= u64::from(high) * 16
    })
}

/// "example.com", without the "www." before it.
pub(crate) fn shown_host(url: &str) -> String {
    let host = host(url).unwrap_or_else(|| url.to_owned());
    match host.split_at_checked(4) {
        Some((start, rest)) if start.eq_ignore_ascii_case("www.") => rest.to_owned(),
        _ => host,
    }
}

impl Preview {
    /// Only one whose address is still in the text: an edit may have taken it out, and what the
    /// card opens must be what the reader sees.
    pub(crate) fn of(look: &Look<'_>, message: &Message) -> Option<Self> {
        let preview = message.previews.as_ref()?.first()?;
        let mut links = explicit(&message.body).into_iter();
        if message.deleted || !links.any(|link| link.href == preview.url) {
            return None;
        }
        let held = is_held(look, &message.conversation_id, &message.author_id);
        let words = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
        Some(Self {
            url: preview.url.clone(),
            host: shown_host(&preview.url),
            title: words(&preview.title),
            description: words(&preview.description),
            picture: preview.image.as_ref().map(|picture| {
                let wide = is_wide(picture);
                PreviewPicture {
                    file: Attached {
                        chat: message.conversation_id.clone(),
                        message: MessageRef::to(message),
                        files: Rc::new([picture.clone()]),
                        pending: false,
                        held,
                    },
                    wide,
                    size: fitted_into(picture, if wide { LARGE } else { SMALL }),
                }
            }),
            held,
        })
    }
}
