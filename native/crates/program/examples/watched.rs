//! The program as it is, but a journey can look at it, and answers what it asks of the world: which
//! files the user chooses, and what is behind a link.

use std::env;
use std::fs;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use gtk::gio;
use snowdrop_core::backend::{FileData, OutgoingFile, OutgoingPreview};
use snowdrop_core::services::link_previews::LinkPreviews;
use snowdrop_program::Outside;

/// The files the journey laid out, if it did.
fn chosen() -> Vec<gio::File> {
    let folder = env::var_os("SNOWDROP_CHOOSES").and_then(|folder| fs::read_dir(folder).ok());
    let files = folder.into_iter().flatten().flatten();
    files.map(|file| gio::File::for_path(file.path())).collect()
}

/// Any will do.
const PICTURE: &[u8] = include_bytes!("../../tray/icon.png");

struct MadeUp;

impl LinkPreviews for MadeUp {
    fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Option<OutgoingPreview>> {
        let host = url.split('/').nth(2).unwrap_or(url);
        let picture = OutgoingFile {
            name: "preview.png".to_owned(),
            content_type: "image/png".to_owned(),
            data: FileData::Memory(Arc::from(PICTURE)),
            size: None,
            voice_note: false,
        };
        let preview = OutgoingPreview {
            url: url.to_owned(),
            title: format!("Story at {host}"),
            description: Some("A page made up for a journey".to_owned()),
            image: Some(picture),
        };
        async move { Some(preview) }.boxed_local()
    }
}

fn main() -> ExitCode {
    snowdrop_program::run(Outside {
        started: Box::new(|| {
            snowdrop_inspector::waits_while(snowdrop_core::working::is_working);
            snowdrop_inspector::start().expect("the socket is ours alone");
        }),
        choose_files: Box::new(|_, _, then| then(chosen())),
        link_previews: Some(Rc::new(MadeUp)),
        // Longer than any desktop of a journey takes to start.
        tray_within: match env::var_os("SNOWDROP_TRAY_COMES") {
            Some(_) => Duration::from_secs(60),
            None => Outside::default().tray_within,
        },
    })
}
