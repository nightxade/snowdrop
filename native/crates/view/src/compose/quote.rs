//! What an answer shows of the message it answers.

use snowdrop_domain::Message;
use snowdrop_domain::message::{Quote, QuotedAttachment, QuotedSticker};
use snowdrop_domain::poll::poll_preview_text;

pub fn quote_of(message: &Message) -> Quote {
    // A poll has no text: it is quoted as its question, as Signal Desktop does.
    let text = match &message.poll {
        Some(poll) if message.body.is_empty() => poll_preview_text(&poll.question),
        _ => message.body.clone(),
    };
    let files = message.attachments.iter().map(|file| QuotedAttachment {
        content_type: file.content_type.clone(),
        file_name: file.file_name.clone(),
    });
    let sticker = message.sticker.as_ref();
    let attachments: Vec<_> = if sticker.is_some() {
        // The other apps know no quoted stickers: they show a picture.
        vec![QuotedAttachment {
            content_type: "image/webp".to_owned(),
            file_name: None,
        }]
    } else {
        files.collect()
    };
    Quote {
        author_id: message.author_id.clone(),
        sent_at: message.sent_at,
        text,
        ranges: (!message.ranges.is_empty()).then(|| message.ranges.clone()),
        attachments: (!attachments.is_empty()).then_some(attachments),
        sticker: sticker.map(|sticker| QuotedSticker {
            emoji: sticker.emoji.clone().filter(|emoji| !emoji.is_empty()),
        }),
    }
}
