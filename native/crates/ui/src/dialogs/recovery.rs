//! Shows a new recovery key. It is shown only here, so the dialog stays until the user proved
//! that they have it.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use gtk::prelude::*;
use snowdrop_core::storage::Secret;
use snowdrop_view::settings::encryption::Encryption;

use crate::context::Context;
use crate::controls::Alert;
use crate::downloads;
use crate::modal::{Dialog, Frame, Size};
use crate::recovery::RecoveryKey;

const ABOUT: &str = "Save this somewhere safe. Anyone with it — and access to this computer's \
    data — could unlock it, so keep it as carefully as a password. This is the only time it's \
    shown, so this window stays open until you confirm you've saved it by typing the last group \
    below.";
const STAYS: &str =
    "Type the last group below to confirm you’ve saved the key, then this window closes.";

pub struct Reveal {
    frame: Frame,
    key: Rc<RecoveryKey>,
    stays: Alert,
}

impl Reveal {
    pub fn new(context: &Context, encryption: &Encryption, key: &Secret) -> Rc<Self> {
        let frame = Frame::new(Size::Medium, gtk::AccessibleRole::Dialog);
        frame.say("Your recovery key", Some(ABOUT));
        frame.close.set_visible(false);
        let stays = Alert::new();
        frame.body.append(&stays.0);
        let runtime = context.app.app().runtime.clone();
        let folder = Rc::clone(&context.downloads);
        let keep = move |name, media| -> LocalBoxFuture<'static, _> {
            Box::pin(downloads::write(&folder, Some(name), media))
        };
        let (over, encryption) = (context.over.clone(), encryption.clone());
        let key = RecoveryKey::new(runtime, key, keep, move || {
            let (over, confirmed) = (over.clone(), encryption.confirm_recovery());
            Box::pin(async move {
                confirmed.await?;
                over.close();
                Ok(())
            })
        });
        frame.body.append(&key.root);
        // The key that was there, if there was one, still works.
        let over = context.over.clone();
        let with = Rc::downgrade(&key);
        key.discard.connect_clicked(move |_| {
            if with.upgrade().is_some_and(|key| !key.is_busy()) {
                over.close();
            }
        });
        Rc::new(Self { frame, key, stays })
    }
}

impl Dialog for Reveal {
    fn frame(&self) -> &Frame {
        &self.frame
    }

    fn first(&self) -> gtk::Widget {
        self.key.first().clone().upcast()
    }

    fn refresh(&self) -> bool {
        true
    }

    fn is_busy(&self) -> bool {
        self.key.is_busy()
    }

    fn turn_back(&self) -> bool {
        // Each time, or it would seem to do nothing.
        self.stays.say(None);
        self.stays.say(Some(STAYS));
        true
    }
}
