//! Previews of links, looked up by the shell.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::LocalBoxFuture;
use snowdrop_core::backend::{FileData, OutgoingFile, OutgoingPreview};
use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_shell::link_preview::{FetchedImage, FetchedPreview, link_preview_fetch};

use crate::Worker;

/// Asks the address itself, by the rules of the shell: nothing on this computer or its network.
#[derive(Clone, Debug)]
pub struct FromTheWeb(pub Worker);

impl LinkPreviews for FromTheWeb {
    fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Option<OutgoingPreview>> {
        let fetched = self.0.run(link_preview_fetch(url.to_owned()));
        Box::pin(async move { fetched.await.ok().flatten().map(outgoing) })
    }
}

fn outgoing(found: FetchedPreview) -> OutgoingPreview {
    OutgoingPreview {
        url: found.url,
        title: found.title,
        description: found.description,
        image: found.image.and_then(picture),
    }
}

fn picture(image: FetchedImage) -> Option<OutgoingFile> {
    // A card without its picture is still one.
    let bytes = STANDARD.decode(image.base64).ok()?;
    Some(OutgoingFile {
        name: "preview".to_owned(),
        content_type: image.content_type,
        data: FileData::Memory(bytes.into()),
        size: image.width.zip(image.height),
        voice_note: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(base64: &str) -> OutgoingPreview {
        outgoing(FetchedPreview {
            url: "https://example.com/a".to_owned(),
            title: "A page".to_owned(),
            description: None,
            image: Some(FetchedImage {
                content_type: "image/png".to_owned(),
                base64: base64.to_owned(),
                width: Some(4),
                height: Some(3),
            }),
        })
    }

    #[test]
    fn what_was_fetched_can_be_sent() {
        let preview = found("AQID");
        assert_eq!(preview.title, "A page");
        let image = preview.image.unwrap();
        assert_eq!(image.data, FileData::Memory([1, 2, 3][..].into()));
        assert_eq!(image.size, Some((4, 3)));
    }

    #[test]
    fn a_picture_that_makes_no_sense_is_left_out() {
        assert_eq!(found("?").image, None);
    }
}
