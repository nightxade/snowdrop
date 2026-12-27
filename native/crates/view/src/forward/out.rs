//! What goes out, and what is said of how that went.

use snowdrop_core::backend::{FileData, OutgoingFile, OutgoingPreview};
use snowdrop_core::stores::ui::{ToastKind, Ui};
use snowdrop_domain::ConversationId;
use snowdrop_domain::message::Attachment;

use super::Inner;
use super::draft::Draft;
use super::send::{Content, End, Item, Outcome};
use super::targets::Target;
use crate::files::FileState;

/// A chat that did not get everything.
struct Unsent {
    chat: ConversationId,
    title: String,
    why: String,
    /// How many of the messages it has.
    got: usize,
    /// Otherwise nothing could be sent there any more.
    was_tried: bool,
}

impl Inner {
    pub(super) async fn items(&self, drafts: &[Draft]) -> Vec<Item> {
        let mut items = Vec::with_capacity(drafts.len());
        for draft in drafts {
            let content = if let Some(sticker) = &draft.sticker {
                Content::Sticker(sticker.clone())
            } else {
                Content::Text {
                    text: draft.text.clone(),
                    files: self.files_of(draft).await,
                    preview: self.preview_of(draft).await,
                }
            };
            items.push(Item {
                id: draft.id.clone(),
                content,
            });
        }
        items
    }

    async fn files_of(&self, draft: &Draft) -> Vec<OutgoingFile> {
        let mut files = Vec::with_capacity(draft.files.len());
        for file in &draft.files {
            // As it was sent, not the smaller one of the chat.
            let original = self.files.original_of(&file.attachment).await;
            let shown = match self.state(draft, file) {
                FileState::Ready(media) => Some(media),
                _ => None,
            };
            let Some(media) = original.or(shown) else {
                continue;
            };
            let Attachment { width, height, .. } = &file.attachment;
            files.push(OutgoingFile {
                name: file.name.clone(),
                content_type: file.attachment.content_type.clone(),
                data: FileData::Memory(media.bytes),
                size: width.zip(*height),
                voice_note: file.voice_note,
            });
        }
        files
    }

    /// A card whose picture can't be had goes without it.
    async fn preview_of(&self, draft: &Draft) -> Option<OutgoingPreview> {
        let card = draft.card()?;
        let image = match &card.image {
            Some(image) => {
                let media = self.files.bytes_of(&self.chat, image).await;
                media.map(|media| OutgoingFile {
                    name: "preview".to_owned(),
                    content_type: image.content_type.clone(),
                    data: FileData::Memory(media.bytes),
                    size: image.width.zip(image.height),
                    voice_note: false,
                })
            }
            None => None,
        };
        Some(OutgoingPreview {
            url: card.url.clone(),
            title: card.title.clone().unwrap_or_else(|| card.url.clone()),
            description: card.description.clone().filter(|text| !text.is_empty()),
            image,
        })
    }

    pub(super) fn sent(&self, picked: &[Target], items: usize, outcomes: Vec<Outcome>) {
        // As they were called when they were picked: a chat may have gone since.
        let title = |chat: &ConversationId| {
            let target = picked.iter().find(|target| target.chat == *chat);
            let title = target.map(|target| target.title.clone());
            title
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| "this chat".to_owned())
        };
        let (mut to, mut others) = (Vec::new(), Vec::new());
        for Outcome {
            chat,
            progress,
            end,
        } in outcomes
        {
            let (title, got) = (title(&chat), progress.delivered.len());
            let mut all = self.progress.borrow_mut();
            let (why, was_tried) = match end {
                End::Sent => {
                    all.remove(&chat);
                    to.push(title);
                    continue;
                }
                End::Skipped(why) => (why, false),
                End::Failed(why) => (why, true),
            };
            all.insert(chat.clone(), progress);
            others.push(Unsent {
                chat,
                title,
                why,
                got,
                was_tried,
            });
        }
        // With nothing sent at all the dialog stays, for the user to pick others.
        let (failed, skipped): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|one| one.was_tried || to.is_empty());
        if failed.is_empty() {
            let skipped: Vec<_> = skipped
                .iter()
                .map(|one| format!("{} ({})", one.title, one.why.trim_end_matches('.')))
                .collect();
            self.done(&to, &skipped);
        } else if self.closed.get() {
            let chats = match failed.len() {
                1 => "1 chat".to_owned(),
                count => format!("{count} chats"),
            };
            let said = format!("Couldn't forward to {chats}");
            self.app.tell(ToastKind::Error, said);
        } else {
            let left = |chat: &ConversationId| failed.iter().any(|one| one.chat == *chat);
            self.picked.borrow_mut().retain(left);
            let titles: Vec<_> = failed.iter().map(|one| one.title.clone()).collect();
            let mut said = Vec::new();
            if !to.is_empty() {
                said.push(format!("Sent to {}.", name_list(&to)));
            }
            let why = &failed[0].why;
            said.push(format!("Couldn't send to {}: {why}", name_list(&titles)));
            for Unsent { title, got, .. } in failed.iter().filter(|one| one.got > 0) {
                said.push(format!(
                    "{title} has {got} of {items}; Send will add only the rest."
                ));
            }
            self.failure.replace(Some(said.join(" ")));
            self.sending.set(false);
            self.changed.emit(&());
        }
    }

    fn done(&self, to: &[String], skipped: &[String]) {
        let forwarded = match to {
            [only] => format!("Forwarded to {only}"),
            many => format!("Forwarded to {} chats", many.len()),
        };
        let (kind, said) = if skipped.is_empty() {
            (ToastKind::Success, forwarded)
        } else {
            let said = format!("{forwarded}. Not sent to {}.", name_list(skipped));
            (ToastKind::Info, said)
        };
        self.app.tell(kind, said);
        if !self.closed.get() {
            self.app.stores.ui.update(Ui::close_modal);
        }
    }
}

/// "Mira", "Mira and Jon", "Mira, Jon and 1 more".
pub(super) fn name_list(names: &[String]) -> String {
    match names {
        [first, second, rest @ ..] if !rest.is_empty() => {
            format!("{first}, {second} and {} more", rest.len())
        }
        few => few.join(" and "),
    }
}
