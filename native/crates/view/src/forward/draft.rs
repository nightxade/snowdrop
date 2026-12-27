//! What of a message goes on, and what the user changed about that.
//!
//! The text goes with its styles, a mention as plain `@name`; every file from its bytes, a voice
//! note as one; a sticker by itself; and the card of a link that is still in the text. The message
//! it answered, its reactions and edits, and who wrote it stay behind.

use std::collections::HashSet;

use snowdrop_domain::attachments::is_voice_note;
use snowdrop_domain::forward::is_forward_editable;
use snowdrop_domain::ids::Seq;
use snowdrop_domain::markdown::escape;
use snowdrop_domain::markdown_writer::write;
use snowdrop_domain::message::{Attachment, LinkPreview, Message, StickerContent};
use snowdrop_domain::segments::{Spoilers, plain_text};
use snowdrop_domain::text::trim;
use snowdrop_domain::{ContactId, MessageId};

#[derive(Clone)]
pub(super) struct File {
    pub attachment: Attachment,
    pub name: String,
    pub voice_note: bool,
}

#[derive(Clone)]
pub(super) struct Draft {
    pub id: MessageId,
    pub author: ContactId,
    pub sticker: Option<StickerContent>,
    /// The body as Markdown.
    pub text: String,
    /// The same to read.
    pub plain: String,
    pub files: Vec<File>,
    pub preview: Option<LinkPreview>,
    /// The text and the files can change: it is no sticker and no voice note.
    pub editable: bool,
}

/// What the user changed. All else follows the message: if that is edited meanwhile, the edited
/// one is forwarded.
#[derive(Clone, Default)]
pub(super) struct Edit {
    pub text: Option<String>,
    /// The ids of files that stay behind.
    pub without: HashSet<String>,
    pub without_preview: bool,
}

/// Several are sent in the order they are in the chat.
#[allow(clippy::cast_precision_loss, reason = "a time, which fits")]
pub(super) fn place(message: &Message) -> f64 {
    let received = message.received_at as f64;
    message.seq.map_or(received, Seq::get)
}

impl Draft {
    pub fn of(message: &Message, edit: Option<&Edit>, name: &dyn Fn(&ContactId) -> String) -> Self {
        let mut draft = Self {
            id: message.id.clone(),
            author: message.author_id.clone(),
            sticker: message.sticker.clone(),
            text: String::new(),
            plain: String::new(),
            files: Vec::new(),
            preview: None,
            editable: is_forward_editable(message),
        };
        if draft.sticker.is_some() {
            return draft;
        }
        let (body, ranges) = (&message.body, &message.ranges);
        let plain = plain_text(body, ranges, name, Spoilers::Show);
        trim(&plain).clone_into(&mut draft.plain);
        // A name with stars in it is not bold.
        draft.text = write(body, ranges, &|who| escape(&name(who))).text;
        let files = message.attachments.iter().zip(1..);
        draft.files = files.map(|(file, number)| File::of(file, number)).collect();
        let preview = message.previews.as_ref().and_then(|all| all.first());
        draft.preview = preview.filter(|p| body.contains(&p.url)).cloned();
        if let Some(edit) = edit {
            draft.change(edit);
        }
        draft
    }

    fn change(&mut self, edit: &Edit) {
        if let Some(text) = &edit.text {
            self.text.clone_from(text);
        }
        let stays = |file: &File| !edit.without.contains(&file.attachment.id);
        self.files.retain(stays);
        if edit.without_preview {
            self.preview = None;
        }
    }

    pub fn has_content(&self) -> bool {
        self.sticker.is_some() || !trim(&self.text).is_empty() || !self.files.is_empty()
    }

    /// The card, while its link is still in the text.
    pub fn card(&self) -> Option<&LinkPreview> {
        let card = self.preview.as_ref()?;
        self.text
            .replace('\\', "")
            .contains(&card.url)
            .then_some(card)
    }
}

impl File {
    fn of(attachment: &Attachment, number: usize) -> Self {
        // Each by itself: a photo beside a voice note stays a photo.
        let voice_note = is_voice_note(attachment);
        let name = attachment.file_name.clone().unwrap_or_else(|| {
            if voice_note {
                "voice-message".to_owned()
            } else {
                format!("attachment-{number}")
            }
        });
        Self {
            attachment: attachment.clone(),
            name,
            voice_note,
        }
    }
}
