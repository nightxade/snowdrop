//! From what the user typed to what goes out.

use std::rc::Rc;

use snowdrop_domain::body_limit::MAX_BODY_BYTES;
use snowdrop_domain::limits::{
    AttachmentProblem, MAX_ATTACHMENTS, attachment_problem, attachment_problem_message,
};
use snowdrop_domain::markdown::{self, ParsedMarkdown};
use snowdrop_domain::mentions::attach_mentions;
use snowdrop_domain::message::{Attachment, LinkPreview, Quote, SentCustomEmoji};
use snowdrop_domain::{ContactId, ConversationId};

use super::SendService;
use crate::backend::{OutgoingEmoji, OutgoingFile, OutgoingPreview};
use crate::error::{Error, ErrorKind, Result};
use crate::stores::custom_emoji::{
    EmojiBody, emoji_image_key, expand_text_emoticons, extract_names, image_of,
};

pub const MESSAGE_TOO_LONG: &str = "This message is too long to send.";

/// How the text of a draft is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftFormat {
    /// Generated text that relies on escaping says so, whatever the user's setting.
    Markdown,
    Plain,
}

/// What the composer hands over. Plugins see and change this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingDraft {
    pub chat: ConversationId,
    /// With a U+FFFC where each mention goes.
    pub text: String,
    /// In the order they are in the text.
    pub mentions: Vec<ContactId>,
    pub quote: Option<Quote>,
    pub files: Vec<OutgoingFile>,
    /// `None`: as the user's markdown setting says.
    pub format: Option<DraftFormat>,
    pub preview: Option<OutgoingPreview>,
}

impl OutgoingDraft {
    pub fn text(chat: ConversationId, text: impl Into<String>) -> Self {
        Self {
            chat,
            text: text.into(),
            mentions: Vec::new(),
            quote: None,
            files: Vec::new(),
            format: None,
            preview: None,
        }
    }
}

/// What plugins do to drafts on their way out.
pub trait DraftPipeline {
    fn transform(&self, draft: OutgoingDraft) -> OutgoingDraft {
        draft
    }

    /// `false` where a plugin keeps typing to itself.
    fn allows_typing(&self, _chat: &ConversationId) -> bool {
        true
    }
}

/// No plugin changes anything.
#[derive(Clone, Copy, Debug)]
pub struct Unchanged;

impl DraftPipeline for Unchanged {}

/// The image emoji a body uses.
#[derive(Debug, Default)]
pub(super) struct UsedEmoji {
    /// What the message keeps, to show them whatever becomes of the user's collection.
    pub refs: Vec<SentCustomEmoji>,
    pub images: Vec<OutgoingEmoji>,
}

/// Refused rather than cut: the draft stays as the user wrote it.
pub(super) fn require_sendable_length(body: &str) -> Result<()> {
    if body.len() > MAX_BODY_BYTES {
        return Err(Error::refused(MESSAGE_TOO_LONG));
    }
    Ok(())
}

pub(super) fn size_of(file: &OutgoingFile) -> Result<u64> {
    let size = file.data.size();
    size.map_err(|error| Error::new(ErrorKind::Io, error.to_string()))
}

/// The composer refuses these already; this is for the ways around it.
pub(super) fn require_sendable_files(files: &[OutgoingFile]) -> Result<()> {
    if files.len() > MAX_ATTACHMENTS {
        let why = attachment_problem_message(None, AttachmentProblem::TooMany);
        return Err(Error::refused(why));
    }
    for file in files {
        if let Some(problem) = attachment_problem(size_of(file)?) {
            let why = attachment_problem_message(Some(&file.name), problem);
            return Err(Error::refused(why));
        }
    }
    Ok(())
}

/// How a file of our own shows before the backend has answered.
pub(super) fn shown_file(file: &OutgoingFile, id: String) -> Result<Attachment> {
    Ok(Attachment {
        id,
        content_type: file.content_type.clone(),
        file_name: Some(file.name.clone()),
        size: Some(size_of(file)?),
        width: file.size.map(|(width, _)| width),
        height: file.size.map(|(_, height)| height),
        voice_note: file.voice_note,
        ..Attachment::default()
    })
}

/// How a link preview of our own shows before the backend has answered.
pub(super) fn shown_preview(preview: &OutgoingPreview, name: &str) -> Result<LinkPreview> {
    let image = preview.image.as_ref();
    let shown = image.map(|image| shown_file(image, preview_id(name)));
    Ok(LinkPreview {
        url: preview.url.clone(),
        title: Some(preview.title.clone()).filter(|t| !t.is_empty()),
        description: preview.description.clone().filter(|d| !d.is_empty()),
        image: shown.transpose()?.map(|image| Attachment {
            file_name: None,
            ..image
        }),
    })
}

pub(super) fn file_id(nonce: &str, at: usize) -> String {
    format!("{nonce}-{at}")
}

pub(super) fn preview_id(name: &str) -> String {
    format!("{name}-preview")
}

impl SendService {
    /// The body and ranges of a text as typed.
    pub fn compose(
        &self,
        text: &str,
        mentions: &[ContactId],
        format: Option<DraftFormat>,
    ) -> ParsedMarkdown {
        let stores = &self.0.app.stores;
        let markdown = format.map_or_else(
            || stores.settings.get().behaviour.markdown,
            |format| format == DraftFormat::Markdown,
        );
        let library = Rc::clone(stores.local.get().custom_emoji());
        let mut parsed = if markdown {
            // Escaped, so that nothing in an emoticon reads as a style the user did not type.
            markdown::parse(&expand_text_emoticons(text, &library, markdown::escape))
        } else {
            ParsedMarkdown {
                body: expand_text_emoticons(text, &library, str::to_owned),
                ranges: Vec::new(),
            }
        };
        parsed.ranges = attach_mentions(&parsed.body, &parsed.ranges, mentions);
        parsed
    }

    /// The image emoji in `body` as the collection has them now, each image stored before any
    /// message refers to it. One the collection no longer has, but the message had (`kept`), stays
    /// as it was.
    pub(super) async fn used_emoji(
        &self,
        body: &str,
        kept: &[SentCustomEmoji],
    ) -> Result<UsedEmoji> {
        let library = Rc::clone(self.0.app.stores.local.get().custom_emoji());
        let mut used = UsedEmoji::default();
        for name in extract_names(body) {
            let ours = library.iter().find_map(|e| match e.body() {
                EmojiBody::Image(url) if e.name() == name => Some(Rc::clone(url)),
                _ => None,
            });
            let (found, url) = if let Some(url) = ours {
                let image = emoji_image_key(&url);
                self.keep_emoji_image(&image, Rc::clone(&url)).await?;
                let name = name.to_owned();
                (SentCustomEmoji { name, image }, Some(url))
            } else if let Some(old) = kept.iter().find(|k| k.name == name) {
                (old.clone(), self.emoji_image(&old.image).await?)
            } else {
                continue;
            };
            used.refs.push(found);
            used.images.extend(
                url.and_then(|url| image_of(&url))
                    .map(|image| OutgoingEmoji {
                        name: name.to_owned(),
                        image,
                    }),
            );
        }
        Ok(used)
    }

    async fn keep_emoji_image(&self, key: &str, url: Rc<str>) -> Result<()> {
        let (id, stored) = (key.to_owned(), url.to_string());
        let archive = &self.0.app.archive;
        archive
            .run(move |h| h.put_emoji_image(&id, stored.as_bytes()))
            .await?;
        self.0.images.borrow_mut().remember(key, url);
        Ok(())
    }

    /// The same as [`Self::emoji_image`] if it was used lately, without a wait.
    pub fn recent_emoji_image(&self, key: &str) -> Option<Rc<str>> {
        self.0.images.borrow().recall(key)
    }

    /// The `data:` URI of an emoji some message was sent with.
    pub async fn emoji_image(&self, key: &str) -> Result<Option<Rc<str>>> {
        let recent = self.recent_emoji_image(key);
        if recent.is_some() {
            return Ok(recent);
        }
        let id = key.to_owned();
        let stored = self.0.app.archive.run(move |h| h.read_emoji_image(&id));
        let url = stored.await?.and_then(|url| String::from_utf8(url).ok());
        let url: Option<Rc<str>> = url.map(Into::into);
        if let Some(url) = &url {
            self.0.images.borrow_mut().remember(key, Rc::clone(url));
        }
        Ok(url)
    }
}
