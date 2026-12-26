//! Safety numbers: reading one, marking it verified, clearing that, and approving a changed key so
//! that a blocked send can go out.
//!
//! Every change goes to the backend first; the trust shown here and the line in the chat follow
//! only once it went through. A safety number is never stored or logged: the store keeps trust
//! levels only, and failures are logged by kind alone.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use snowdrop_domain::ids::Millis;
use snowdrop_domain::text::strip_bidi_controls;
use snowdrop_domain::{ContactId, ConversationId};

use super::App;
use super::system_line::{SystemLine, add_local_system_line};
use crate::backend::{Feature, IdentityTrust, SafetyNumber};
use crate::stores::identities::KnownTrust;

/// What asking for a safety number found.
#[derive(Clone, PartialEq, Eq)]
pub enum Loaded {
    Ready(SafetyNumber),
    /// No key yet: it can't be verified until messages have been exchanged.
    None,
    Failed,
}

impl fmt::Debug for Loaded {
    /// Without the number.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ready(_) => "Ready",
            Self::None => "None",
            Self::Failed => "Failed",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verification {
    Done,
    /// The key moved on while the user was comparing, so nothing was verified.
    Changed,
    Failed,
}

#[derive(Clone, Copy)]
enum Mark {
    Verified,
    NotVerified,
}

struct Inner {
    app: Rc<App>,
    /// When each person's verification was last set, here or on the phone: older syncs are
    /// replays.
    changed_at: RefCell<HashMap<ContactId, Millis>>,
    /// Per person, moved on by every read and change of their trust: a read that finds it moved
    /// when its answer arrives is stale and writes nothing.
    stamps: RefCell<HashMap<ContactId, u64>>,
}

#[derive(Clone)]
pub struct IdentityService(Rc<Inner>);

impl fmt::Debug for IdentityService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdentityService").finish_non_exhaustive()
    }
}

impl Inner {
    fn available(&self) -> bool {
        self.app.can(Feature::SafetyNumbers)
    }

    fn touch(&self, who: &ContactId) -> u64 {
        let mut stamps = self.stamps.borrow_mut();
        let stamp = stamps.entry(who.clone()).or_default();
        *stamp += 1;
        *stamp
    }

    fn store(&self, who: &ContactId, trust: KnownTrust) {
        self.app
            .stores
            .identities
            .update(|i| i.set_trust(who, trust));
    }

    /// Records a trust level as the latest word, dropping any read still on its way.
    fn set_trust(&self, who: &ContactId, trust: IdentityTrust) {
        self.touch(who);
        self.store(who, KnownTrust::Key(trust));
    }

    fn changed_now(&self, who: &ContactId) {
        let now = self.app.runtime.now();
        self.changed_at.borrow_mut().insert(who.clone(), now);
    }

    /// The stamp is taken at this call.
    fn load(self: Rc<Self>, who: ContactId) -> impl Future<Output = Loaded> + use<> {
        let stamp = self.available().then(|| self.touch(&who));
        async move {
            let Some(stamp) = stamp else {
                return Loaded::Failed;
            };
            match self.app.backend.safety_number(&who).await {
                Ok(number) => {
                    if self.stamps.borrow().get(&who) == Some(&stamp) {
                        let trust = number
                            .as_ref()
                            .map_or(KnownTrust::NoKey, |n| KnownTrust::Key(n.trust));
                        self.store(&who, trust);
                    }
                    number.map_or(Loaded::None, Loaded::Ready)
                }
                Err(error) => {
                    log::error!("reading a safety number failed: {:?}", error.kind);
                    Loaded::Failed
                }
            }
        }
    }

    async fn peek(&self, who: &ContactId) -> Option<SafetyNumber> {
        if !self.available() {
            return None;
        }
        self.app.backend.safety_number(who).await.ok().flatten()
    }

    /// The line for a change of verification, in a chat that exists. `elsewhere` is when it was
    /// done on another device.
    async fn note_line(&self, who: &ContactId, mark: Mark, elsewhere: Option<Millis>) {
        let chat = ConversationId::direct(who);
        let Some(me) = self.app.self_id() else {
            return;
        };
        if self.app.stores.conversations.get().get(&chat).is_none() {
            return;
        }
        let name = {
            let contacts = self.app.stores.contacts.get();
            let name = contacts.get(who).map_or("this person", |c| &c.name);
            strip_bidi_controls(name).into_owned()
        };
        let (word, tag) = match mark {
            Mark::Verified => ("verified", "identity-verified"),
            Mark::NotVerified => ("not verified", "identity-not-verified"),
        };
        let (from, other) = match elsewhere {
            Some(_) => (" from another device", "-other"),
            None => ("", ""),
        };
        let text = format!("You marked your Safety Number with {name} as {word}{from}");
        let line = SystemLine {
            at: elsewhere,
            ..SystemLine::new(chat, me, text, format!("{tag}{other}"))
        };
        if let Err(error) = add_local_system_line(&self.app, line).await {
            log::error!("noting a safety number change failed: {:?}", error.kind);
        }
    }
}

impl IdentityService {
    pub fn new(app: Rc<App>) -> Self {
        Self(Rc::new(Inner {
            app,
            changed_at: RefCell::default(),
            stamps: RefCell::default(),
        }))
    }

    /// Whether the backend has safety numbers at all; menus hide the rest.
    pub fn available(&self) -> bool {
        self.0.available()
    }

    /// Reads their safety number and records how far their key is trusted.
    pub fn load(&self, who: ContactId) -> impl Future<Output = Loaded> + use<> {
        Rc::clone(&self.0).load(who)
    }

    /// Refreshes only the trust level (the verified badge); quiet when there is none to read.
    pub fn refresh_trust(&self, who: ContactId) -> impl Future<Output = ()> + use<> {
        let load = self.load(who);
        async move {
            load.await;
        }
    }

    /// Marks the number the user compared as verified.
    pub fn verify(
        &self,
        who: ContactId,
        digits: String,
    ) -> impl Future<Output = Verification> + use<> {
        let inner = Rc::clone(&self.0);
        async move {
            if !inner.available() {
                return Verification::Failed;
            }
            if let Err(error) = inner.app.backend.verify_identity(&who, &digits).await {
                log::error!("marking a safety number verified failed: {:?}", error.kind);
                // A different number now means the key changed right after it was opened.
                return match inner.peek(&who).await {
                    Some(now) if now.digits != digits => Verification::Changed,
                    _ => Verification::Failed,
                };
            }
            inner.set_trust(&who, IdentityTrust::Verified);
            inner.changed_now(&who);
            inner.note_line(&who, Mark::Verified, None).await;
            Verification::Done
        }
    }

    /// The key stays accepted, no longer marked verified.
    pub fn clear_verification(&self, who: ContactId) -> impl Future<Output = bool> + use<> {
        let inner = Rc::clone(&self.0);
        async move {
            if !inner.available() {
                return false;
            }
            if let Err(error) = inner.app.backend.approve_identity(&who).await {
                log::error!("clearing a verification failed: {:?}", error.kind);
                return false;
            }
            inner.set_trust(&who, IdentityTrust::Default);
            inner.changed_now(&who);
            inner.note_line(&who, Mark::NotVerified, None).await;
            true
        }
    }

    /// The user marked this person's number verified (or not) on their phone; nothing is sent. A
    /// line is written only when the verified state really moves: never over an untrusted key, as
    /// the sync names no key. The trust is then read again, so the badge shows signal-cli's.
    pub async fn apply_synced(&self, who: ContactId, verified: bool, at: Millis) {
        let inner = &self.0;
        if inner
            .changed_at
            .borrow()
            .get(&who)
            .is_some_and(|&last| at <= last)
        {
            return;
        }
        inner.changed_at.borrow_mut().insert(who.clone(), at);
        let trust = inner.app.stores.identities.get().trust(&who);
        let was_verified = trust == Some(KnownTrust::Key(IdentityTrust::Verified));
        let untrusted = trust == Some(KnownTrust::Key(IdentityTrust::Untrusted));
        if verified && !untrusted && !was_verified {
            inner.set_trust(&who, IdentityTrust::Verified);
            inner.note_line(&who, Mark::Verified, Some(at)).await;
        } else if !verified && was_verified {
            inner.set_trust(&who, IdentityTrust::Default);
            inner.note_line(&who, Mark::NotVerified, Some(at)).await;
        }
        self.refresh_trust(who).await;
    }

    /// "Send anyway": accepts each person's current key. One already trusted is left as it is.
    /// False if any could not be approved.
    pub fn approve_all(&self, who: Vec<ContactId>) -> impl Future<Output = bool> + use<> {
        let inner = Rc::clone(&self.0);
        async move {
            if !inner.available() {
                return false;
            }
            let mut all = true;
            for one in who {
                // Asked first: approving a key already trusted is an error to the backend.
                if let Some(now) = inner.peek(&one).await
                    && now.trust != IdentityTrust::Untrusted
                {
                    inner.set_trust(&one, now.trust);
                    continue;
                }
                match inner.app.backend.approve_identity(&one).await {
                    Ok(()) => inner.set_trust(&one, IdentityTrust::Default),
                    Err(error) => {
                        log::error!("approving a safety number failed: {:?}", error.kind);
                        all = false;
                    }
                }
            }
            all
        }
    }

    /// Their key stopped a send, so the badge no longer calls them verified.
    pub fn note_untrusted(&self, who: &[ContactId]) {
        for one in who {
            self.0.set_trust(one, IdentityTrust::Untrusted);
        }
    }
}
