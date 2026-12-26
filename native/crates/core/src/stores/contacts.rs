//! The people known.

use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use snowdrop_domain::ContactId;
use snowdrop_domain::contact::Contact;

/// Shown where a name is wanted and nothing is known, so that no label is empty.
pub const UNKNOWN_CONTACT_NAME: &str = "Unknown contact";

#[derive(Default)]
pub struct Contacts {
    by_id: IndexMap<ContactId, Rc<Contact>>,
}

impl fmt::Debug for Contacts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Contacts").finish_non_exhaustive()
    }
}

impl Contacts {
    pub fn get(&self, id: &ContactId) -> Option<&Rc<Contact>> {
        self.by_id.get(id)
    }

    /// Everyone, in the order first seen.
    pub fn all(&self) -> impl Iterator<Item = &Rc<Contact>> {
        self.by_id.values()
    }

    pub fn display_name(&self, id: &ContactId) -> &str {
        self.get(id).map_or(UNKNOWN_CONTACT_NAME, |c| &c.name)
    }

    pub fn upsert_many(&mut self, contacts: impl IntoIterator<Item = Contact>) {
        for contact in contacts {
            if self.by_id.get(&contact.id).is_none_or(|c| **c != contact) {
                self.by_id.insert(contact.id.clone(), Rc::new(contact));
            }
        }
    }

    pub fn upsert(&mut self, contact: Contact) {
        self.upsert_many([contact]);
    }
}
