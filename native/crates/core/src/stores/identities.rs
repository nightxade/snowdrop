//! How far each person's current key is trusted, as last read from the backend. Not persisted, and
//! holds no safety numbers or keys: only enough for the verified badge to follow a change.

use std::collections::HashMap;
use std::fmt;

use snowdrop_domain::ContactId;

use crate::backend::IdentityTrust;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownTrust {
    /// Asked, and there is no key yet.
    NoKey,
    Key(IdentityTrust),
}

#[derive(Default)]
pub struct Identities {
    trust: HashMap<ContactId, KnownTrust>,
}

impl fmt::Debug for Identities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identities").finish_non_exhaustive()
    }
}

impl Identities {
    /// `None`: not asked yet.
    pub fn trust(&self, contact: &ContactId) -> Option<KnownTrust> {
        self.trust.get(contact).copied()
    }

    pub fn is_verified(&self, contact: &ContactId) -> bool {
        self.trust(contact) == Some(KnownTrust::Key(IdentityTrust::Verified))
    }

    pub fn set_trust(&mut self, contact: &ContactId, trust: KnownTrust) {
        self.trust.insert(contact.clone(), trust);
    }
}
