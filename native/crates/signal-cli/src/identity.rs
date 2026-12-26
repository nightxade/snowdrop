//! Who we are on the daemon, and every identifier that means us.
//!
//! A multi-account daemon tells both our ACI and number. A single-account one has no such method, so
//! the other half is learnt as it shows up: the `account` of a receive payload, or an envelope or
//! contact whose number and uuid hold a known alias. All resolve to one id, so that our messages,
//! reaction targets and mentions line up however the daemon addresses us.

use std::fmt;

use indexmap::IndexSet;

pub fn is_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(at, b)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

#[derive(Clone)]
pub struct SelfIdentity {
    self_id: String,
    aliases: IndexSet<String>,
    number: Option<String>,
}

impl fmt::Debug for SelfIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelfIdentity")
    }
}

impl SelfIdentity {
    /// `self_id` is the ACI when known up front, else what the user configured.
    pub fn new<'a>(self_id: &'a str, others: impl IntoIterator<Item = &'a str>) -> Self {
        let mut identity = Self {
            self_id: self_id.to_owned(),
            aliases: IndexSet::new(),
            number: None,
        };
        for id in std::iter::once(self_id).chain(others) {
            identity.add(id);
        }
        identity
    }

    pub fn self_id(&self) -> &str {
        &self.self_id
    }

    pub fn number(&self) -> Option<&str> {
        self.number.as_deref()
    }

    pub fn aliases(&self) -> impl Iterator<Item = &str> {
        self.aliases.iter().map(String::as_str)
    }

    /// Any alias of ours as `self_id`; other ids as they are.
    pub fn resolve<'a>(&'a self, id: &'a str) -> &'a str {
        if self.is_self(id) { &self.self_id } else { id }
    }

    pub fn is_self(&self, id: &str) -> bool {
        self.aliases.contains(id)
    }

    /// A number and uuid seen together: if either is us, both are.
    pub fn learn_pair(&mut self, uuid: Option<&str>, number: Option<&str>) {
        if [uuid, number]
            .into_iter()
            .flatten()
            .any(|id| self.is_self(id))
        {
            for id in [uuid, number].into_iter().flatten() {
                self.add(id);
            }
        }
    }

    pub fn add(&mut self, id: &str) {
        if id.is_empty() {
            return;
        }
        self.aliases.insert(id.to_owned());
        if !is_uuid(id) && self.number.is_none() {
            self.number = Some(id.to_owned());
        }
    }
}
