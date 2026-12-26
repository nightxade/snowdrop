//! The user's own profile (name, about, photo), edited from Settings.

use std::fmt;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_channel::oneshot;
use snowdrop_domain::contact::Contact;

use super::{App, Queue};
use crate::backend::{AvatarChange, Feature, ProfileUpdate};

/// Why a profile was not saved; the text is what Settings shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProfileFailure {
    #[error("This connection can't change your profile.")]
    Unavailable,
    #[error("Couldn't save your profile. Check your connection and try again.")]
    Failed,
}

/// Saves and then shows at once. signal-cli lists no photo back, so what was just set is kept for
/// this session.
async fn save(app: &App, profile: ProfileUpdate) -> Result<(), ProfileFailure> {
    if !app.can(Feature::Profile) {
        return Err(ProfileFailure::Unavailable);
    }
    let held = app
        .stores
        .session
        .get()
        .me
        .as_ref()
        .and_then(|me| me.avatar_url.clone());
    let photo = match &profile.avatar {
        AvatarChange::Keep => held.filter(|url| !url.is_empty()),
        AvatarChange::Remove => None,
        AvatarChange::Set(media) => Some(format!(
            "data:{};base64,{}",
            media.content_type,
            STANDARD.encode(&media.bytes)
        )),
    };
    let fresh = app.backend.update_profile(profile).await.map_err(|error| {
        log::error!("a profile update failed: {:?}", error.kind);
        ProfileFailure::Failed
    })?;
    let me = Contact {
        is_self: true,
        avatar_url: photo,
        ..fresh
    };
    app.stores.session.update(|s| s.me = Some(me.clone()));
    app.stores.contacts.update(|c| c.upsert(me));
    Ok(())
}

struct Inner {
    app: Rc<App>,
    /// One save after another, so that each reads the photo the one before left.
    queue: Queue,
}

#[derive(Clone)]
pub struct ProfileService(Rc<Inner>);

impl fmt::Debug for ProfileService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileService").finish_non_exhaustive()
    }
}

impl ProfileService {
    pub fn new(app: Rc<App>) -> Self {
        let queue = Queue::new(&app.runtime);
        Self(Rc::new(Inner { app, queue }))
    }

    /// Nothing changes on failure.
    pub fn save(
        &self,
        profile: ProfileUpdate,
    ) -> impl Future<Output = Result<(), ProfileFailure>> + use<> {
        let (tell, told) = oneshot::channel();
        let app = Rc::clone(&self.0.app);
        self.0.queue.push("saving the profile", async move {
            // Nobody has to be waiting.
            let _ = tell.send(save(&app, profile).await);
            Ok(())
        });
        async move { told.await.unwrap_or(Err(ProfileFailure::Failed)) }
    }
}
