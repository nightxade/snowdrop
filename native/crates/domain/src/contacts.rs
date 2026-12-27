//! Who can be chosen for a new chat or a group, and how names are sorted.

use std::cmp::Ordering;
use std::fmt;

use icu_collator::options::CollatorOptions;
use icu_collator::{Collator, CollatorBorrowed};
use icu_locale_core::Locale;

use crate::contact::Contact;
use crate::ids::ContactId;

/// How one locale orders names.
pub struct NameOrder(CollatorBorrowed<'static>);

impl fmt::Debug for NameOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NameOrder")
    }
}

impl NameOrder {
    /// `None` if `locale` is not a locale name.
    pub fn new(locale: &str) -> Option<Self> {
        let locale = Locale::try_from_str(locale).ok()?;
        Collator::try_new((&locale).into(), CollatorOptions::default())
            .ok()
            .map(Self)
    }

    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        self.0.compare(a, b)
    }
}

/// Everyone a message can go to (not us, blocked, hidden or gone), by name.
pub fn composable_contacts<'a>(
    contacts: impl IntoIterator<Item = &'a Contact>,
    self_id: Option<&ContactId>,
    order: &NameOrder,
) -> Vec<&'a Contact> {
    let mut out: Vec<&Contact> = contacts
        .into_iter()
        .filter(|c| {
            !c.is_self && self_id != Some(&c.id) && !c.blocked && !c.hidden && !c.unregistered
        })
        .collect();
    out.sort_by(|a, b| {
        order
            .compare(&a.name, &b.name)
            .then_with(|| order.compare(a.id.as_str(), b.id.as_str()))
    });
    out
}
