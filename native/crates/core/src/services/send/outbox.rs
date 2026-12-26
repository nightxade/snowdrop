//! How a message that is still to go out is stored: a JSON description, then the bytes of its files
//! one after the other. A file is copied in, so that what is sent after a restart is what the user
//! picked, even if it is gone or changed on the disk.

use std::io;

use serde::{Deserialize, Serialize};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{BodyRange, Quote, StickerContent};
use snowdrop_history::OutboxEntry;

use crate::backend::{
    FileData, Media, OutgoingContent, OutgoingEmoji, OutgoingFile, OutgoingPoll, OutgoingPreview,
    OutgoingText, SendInput,
};

#[derive(Serialize, Deserialize)]
struct Stored {
    content: Content,
    quote: Option<Quote>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Content {
    Text {
        body: String,
        ranges: Vec<BodyRange>,
        files: Vec<File>,
        emoji: Vec<Emoji>,
        preview: Option<Preview>,
    },
    Sticker(StickerContent),
    Poll {
        question: String,
        options: Vec<String>,
        multiple: bool,
    },
}

#[derive(Serialize, Deserialize)]
struct File {
    name: String,
    content_type: String,
    /// In bytes.
    length: usize,
    size: Option<(u32, u32)>,
    voice_note: bool,
}

#[derive(Serialize, Deserialize)]
struct Emoji {
    name: String,
    content_type: String,
    length: usize,
}

#[derive(Serialize, Deserialize)]
struct Preview {
    url: String,
    title: String,
    description: Option<String>,
    image: Option<File>,
}

/// Reads the files, so not for the thread the window is on.
pub fn entry(nonce: String, created_at: Millis, input: &SendInput) -> io::Result<OutboxEntry> {
    let mut bytes = Vec::new();
    let mut file = |file: &OutgoingFile| -> io::Result<File> {
        let data = file.data.read()?;
        bytes.extend_from_slice(&data);
        Ok(File {
            name: file.name.clone(),
            content_type: file.content_type.clone(),
            length: data.len(),
            size: file.size,
            voice_note: file.voice_note,
        })
    };
    let content = match &input.content {
        OutgoingContent::Text(text) => {
            let files = text.files.iter().map(&mut file).collect::<Result<_, _>>()?;
            let preview = match &text.preview {
                Some(preview) => Some(Preview {
                    url: preview.url.clone(),
                    title: preview.title.clone(),
                    description: preview.description.clone(),
                    image: preview.image.as_ref().map(&mut file).transpose()?,
                }),
                None => None,
            };
            let emoji = text.custom_emoji.iter().map(|emoji| {
                bytes.extend_from_slice(&emoji.image.bytes);
                Emoji {
                    name: emoji.name.clone(),
                    content_type: emoji.image.content_type.clone(),
                    length: emoji.image.bytes.len(),
                }
            });
            Content::Text {
                body: text.body.clone(),
                ranges: text.ranges.clone(),
                files,
                emoji: emoji.collect(),
                preview,
            }
        }
        OutgoingContent::Sticker(sticker) => Content::Sticker(sticker.clone()),
        OutgoingContent::Poll(poll) => Content::Poll {
            question: poll.question.clone(),
            options: poll.options.clone(),
            multiple: poll.allow_multiple,
        },
    };
    let quote = input.quote.clone();
    let head = serde_json::to_vec(&Stored { content, quote })?;
    let mut payload = (head.len() as u64).to_le_bytes().to_vec();
    payload.extend_from_slice(&head);
    payload.extend_from_slice(&bytes);
    Ok(OutboxEntry {
        nonce,
        chat: input.chat.clone(),
        created_at,
        payload,
    })
}

/// Takes the files off the front of what follows the description.
struct Files<'a>(&'a [u8]);

impl Files<'_> {
    fn next(&mut self, length: usize) -> Option<std::sync::Arc<[u8]>> {
        let (bytes, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(bytes.into())
    }

    fn file(&mut self, file: File) -> Option<OutgoingFile> {
        Some(OutgoingFile {
            data: FileData::Memory(self.next(file.length)?),
            name: file.name,
            content_type: file.content_type,
            size: file.size,
            voice_note: file.voice_note,
        })
    }
}

/// `None` for something this version did not write.
pub fn input(entry: &OutboxEntry) -> Option<SendInput> {
    let (length, rest) = entry.payload.split_first_chunk()?;
    let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
    let (head, bytes) = rest.split_at_checked(length)?;
    let stored: Stored = serde_json::from_slice(head).ok()?;
    let mut data = Files(bytes);
    let content = match stored.content {
        Content::Text {
            body,
            ranges,
            files,
            emoji,
            preview,
        } => {
            let files = files.into_iter().map(|f| data.file(f));
            let files = files.collect::<Option<_>>()?;
            let preview = match preview {
                Some(preview) => Some(OutgoingPreview {
                    url: preview.url,
                    title: preview.title,
                    description: preview.description,
                    image: match preview.image {
                        Some(image) => Some(data.file(image)?),
                        None => None,
                    },
                }),
                None => None,
            };
            let emoji = emoji.into_iter().map(|emoji| {
                Some(OutgoingEmoji {
                    name: emoji.name,
                    image: Media {
                        content_type: emoji.content_type,
                        bytes: data.next(emoji.length)?,
                    },
                })
            });
            OutgoingContent::Text(OutgoingText {
                body,
                ranges,
                files,
                custom_emoji: emoji.collect::<Option<_>>()?,
                preview,
            })
        }
        Content::Sticker(sticker) => OutgoingContent::Sticker(sticker),
        Content::Poll {
            question,
            options,
            multiple,
        } => OutgoingContent::Poll(OutgoingPoll {
            question,
            options,
            allow_multiple: multiple,
        }),
    };
    Some(SendInput {
        chat: entry.chat.clone(),
        content,
        quote: stored.quote,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, bytes: &[u8]) -> OutgoingFile {
        OutgoingFile {
            name: name.into(),
            content_type: "image/png".into(),
            data: FileData::Memory(bytes.into()),
            size: Some((3, 2)),
            voice_note: false,
        }
    }

    fn text() -> OutgoingText {
        OutgoingText {
            body: "a :sun:".into(),
            ranges: Vec::new(),
            files: vec![file("one.png", b"first"), file("two.png", b"second")],
            custom_emoji: vec![OutgoingEmoji {
                name: "sun".into(),
                image: Media {
                    content_type: "image/gif".into(),
                    bytes: b"sun".as_slice().into(),
                },
            }],
            preview: Some(OutgoingPreview {
                url: "https://example.com".into(),
                title: "Example".into(),
                description: None,
                image: Some(file("", b"card")),
            }),
        }
    }

    fn send(content: OutgoingContent) -> SendInput {
        SendInput {
            chat: snowdrop_domain::ConversationId::group("walks"),
            content,
            quote: Some(Quote {
                author_id: "ana".into(),
                sent_at: 5,
                text: "when?".into(),
                ranges: None,
                attachments: None,
                sticker: None,
            }),
        }
    }

    #[test]
    fn every_kind_of_message_comes_back_as_it_was() {
        let sticker = StickerContent {
            pack_id: "p".into(),
            sticker_id: 4,
            emoji: None,
            url: None,
            backup_attachment: None,
        };
        let poll = OutgoingPoll {
            question: "Where?".into(),
            options: vec!["a".into(), "b".into()],
            allow_multiple: true,
        };
        for content in [
            OutgoingContent::Text(text()),
            OutgoingContent::Sticker(sticker),
            OutgoingContent::Poll(poll),
        ] {
            let sent = send(content);
            let stored = entry("n".into(), 7, &sent).expect("written");
            assert_eq!((stored.nonce.as_str(), stored.created_at), ("n", 7));
            assert_eq!(input(&stored), Some(sent));
        }
    }

    #[test]
    fn a_file_on_the_disk_is_copied_in() {
        let path = std::env::temp_dir().join(format!("snowdrop-outbox-{}", std::process::id()));
        std::fs::write(&path, b"picked").expect("written");
        let mut on_disk = file("a.txt", b"");
        on_disk.data = FileData::Disk(path.clone());
        let mut content = text();
        content.files = vec![on_disk];
        let sent = send(OutgoingContent::Text(content));
        let stored = entry("n".into(), 7, &sent).expect("written");
        std::fs::remove_file(&path).expect("removed");
        let Some(OutgoingContent::Text(back)) = input(&stored).map(|i| i.content) else {
            panic!("a text");
        };
        assert_eq!(
            back.files[0].data,
            FileData::Memory(b"picked".as_slice().into())
        );
        assert!(entry("n".into(), 7, &sent).is_err(), "it is gone now");
    }

    #[test]
    fn a_damaged_entry_is_refused_whole() {
        let mut stored = entry("n".into(), 7, &send(OutgoingContent::Text(text()))).expect("ok");
        stored.payload.pop();
        assert_eq!(input(&stored), None);
        for payload in [
            Vec::new(),
            vec![255; 20],
            vec![1, 0, 0, 0, 0, 0, 0, 0, b'{'],
        ] {
            stored.payload = payload;
            assert_eq!(input(&stored), None);
        }
    }
}
