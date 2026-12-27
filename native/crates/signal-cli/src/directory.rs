//! The cached contacts and groups of one account.
//!
//! `listContacts` can be slow (signal-cli fetches stale profiles while it answers), so it runs in
//! the background and its reply may be older than what arrived meanwhile. Each listing takes a
//! number when it starts and every local change a later one: a reply never overwrites what changed
//! after it was asked for. The calls, and sharing one request between callers, are the backend's.

use std::collections::HashMap;
use std::fmt;

use indexmap::{IndexMap, IndexSet};
use snowdrop_domain::contact::Contact;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::{ContactId, ConversationId};

use crate::identity::SelfIdentity;
use crate::normalise::directory::{to_contact, to_group_conversation};
use crate::peers::DirectPeers;
use crate::wire::{self, clamp_u32};

/// Listed data is reused this long before it is listed again.
pub const DIRECTORY_TTL_MS: Millis = 10 * 60_000;
/// `listContacts` may fetch profiles from Signal's servers.
pub const CONTACTS_TIMEOUT_MS: u64 = 180_000;
/// Gathers the refreshes a burst of messages from strangers asks for.
pub const REFRESH_DEBOUNCE_MS: u64 = 10_000;
const MAX_REFRESH_REASONS: usize = 500;

/// A listing in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listing {
    epoch: u64,
    order: u64,
    started: Millis,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Changed {
    Timer(ContactId),
    Chat(ConversationId),
}

#[derive(Clone, Default, PartialEq)]
pub struct ContactChanges {
    /// New or different since the last listing.
    pub changed: Vec<Contact>,
    /// Whose picture may be another one now.
    pub new_pictures: Vec<ContactId>,
}

#[derive(Clone, Default, PartialEq)]
pub struct GroupFetch {
    /// `None` for a group that is not ours to show.
    pub conversation: Option<Conversation>,
    /// What to store now under the left-groups key, if it changed.
    pub left_to_store: Option<String>,
}

crate::lenient::private_debug!(ContactChanges, GroupFetch);

#[derive(Default)]
pub struct Directory {
    contacts: IndexMap<ContactId, Contact>,
    timers: HashMap<ContactId, u32>,
    groups: IndexMap<ConversationId, Conversation>,
    /// Photos set on a group in this session, as data URIs: `listGroups` reports none.
    group_avatars: HashMap<ConversationId, String>,
    /// How often a group's photo may have changed in this session.
    avatar_revisions: HashMap<ConversationId, i64>,
    /// Raw ids of the groups this device left.
    left: IndexSet<String>,
    contacts_loaded: Option<Millis>,
    groups_loaded: Option<Millis>,
    order: u64,
    changed_at: HashMap<Changed, u64>,
    refreshed_for: IndexMap<String, Millis>,
    /// Counts resets: a reply asked for before one belongs to another account.
    epoch: u64,
}

impl fmt::Debug for Directory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Directory({} contacts, {} groups)",
            self.contacts.len(),
            self.groups.len()
        )
    }
}

fn fresh(loaded: Option<Millis>, now: Millis) -> bool {
    loaded.is_some_and(|at| now - at <= DIRECTORY_TTL_MS)
}

/// Our own aliases first, then whichever form a peer has history under: the order the normaliser
/// uses, so that member ids match message authors.
fn resolve_id(identity: &SelfIdentity, peers: Option<&DirectPeers>, id: &str) -> String {
    if identity.is_self(id) {
        identity.self_id().to_owned()
    } else {
        peers.map_or(id, |p| p.resolve(id)).to_owned()
    }
}

/// Members carry both identifiers. Learnt first, since groups can load before the contacts.
fn learn_members(
    rows: &[wire::Group],
    identity: &mut SelfIdentity,
    mut peers: Option<&mut DirectPeers>,
) {
    for group in rows {
        let members = group.members.iter().map(|m| (&m.uuid, &m.number));
        let others = [
            Some(&group.admins),
            group.pending_members.as_ref(),
            group.requesting_members.as_ref(),
            group.banned.as_ref(),
        ];
        let others = others
            .into_iter()
            .flatten()
            .flatten()
            .map(|m| (&m.uuid, &m.number));
        for (uuid, number) in members.chain(others) {
            identity.learn_pair(uuid.as_deref(), number.as_deref());
            if let Some(peers) = peers.as_deref_mut() {
                peers.learn_pair(uuid.as_deref(), number.as_deref());
            }
        }
    }
}

impl Directory {
    /// Forgets everything: the account is another.
    pub fn reset(&mut self) {
        let epoch = self.epoch + 1;
        *self = Self {
            epoch,
            ..Self::default()
        };
    }

    pub fn contact(&self, id: &ContactId) -> Option<&Contact> {
        self.contacts.get(id)
    }

    pub fn contacts(&self) -> impl Iterator<Item = &Contact> {
        self.contacts.values()
    }

    pub fn group(&self, id: &ConversationId) -> Option<&Conversation> {
        self.groups.get(id)
    }

    pub fn groups(&self) -> impl Iterator<Item = &Conversation> {
        self.groups.values()
    }

    pub fn dm_timer(&self, id: &ContactId) -> u32 {
        self.timers.get(id).copied().unwrap_or(0)
    }

    fn touch(&mut self, what: Changed) {
        self.order += 1;
        self.changed_at.insert(what, self.order);
    }

    fn changed_since(&self, what: &Changed, listing: Listing) -> bool {
        self.changed_at
            .get(what)
            .is_some_and(|&at| at > listing.order)
    }

    pub fn set_dm_timer(&mut self, id: &ContactId, seconds: u32) {
        self.timers.insert(id.clone(), seconds);
        self.touch(Changed::Timer(id.clone()));
    }

    pub fn set_group(&mut self, group: Conversation) {
        let id = group.id.clone();
        self.groups.insert(id.clone(), group);
        self.touch(Changed::Chat(id));
    }

    fn with_avatar(&self, mut group: Conversation) -> Conversation {
        if let Some(url) = self.group_avatars.get(&group.id) {
            group.avatar_url = Some(url.as_str().into());
        }
        if let Some(&version) = self.avatar_revisions.get(&group.id) {
            group.avatar_version = Some(version);
        }
        group
    }

    /// Keeps a photo just set on a group, and gives the group with it, if it is known.
    pub fn remember_group_avatar(
        &mut self,
        id: &ConversationId,
        data_uri: String,
    ) -> Option<Conversation> {
        self.group_avatars.insert(id.clone(), data_uri);
        *self.avatar_revisions.entry(id.clone()).or_default() += 1;
        let next = self.with_avatar(self.groups.get(id)?.clone());
        self.set_group(next.clone());
        Some(next)
    }

    /// Takes what was stored under the left-groups key. A damaged list is the same as none: the
    /// group just is not kept after a restart.
    pub fn load_left(&mut self, stored: Option<&str>) {
        let parsed = stored.and_then(crate::parse_json);
        let ids = parsed.as_ref().and_then(|v| v.as_array());
        self.left = ids
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect();
    }

    /// Remembers that this device left a group, and gives what to store. signal-cli keeps the group
    /// but lists it as not joined, and a group we merely are not in (an invite, a request) must
    /// stay out of the list.
    pub fn mark_left(&mut self, raw_group_id: &str) -> String {
        self.left.insert(raw_group_id.to_owned());
        let ids: Vec<&String> = self.left.iter().collect();
        serde_json::to_string(&ids).unwrap_or_default()
    }

    /// The group after we left it: not ours to edit, its history kept.
    pub fn left_conversation(&mut self, group: &Conversation, me: &ContactId) -> Conversation {
        let mut next = group.clone();
        next.member_ids.retain(|m| m != me);
        next.admin_ids.retain(|m| m != me);
        next.left = true;
        self.set_group(next.clone());
        next
    }

    /// A listed group as a conversation: joined, or one we left.
    fn to_conversation(
        &self,
        row: &wire::Group,
        resolve: &dyn Fn(&str) -> String,
    ) -> Option<Conversation> {
        let member = row.is_member;
        if !member && !self.left.contains(&row.id) {
            return None;
        }
        let mut group = self.with_avatar(to_group_conversation(row, resolve, 0));
        group.left = !member;
        Some(group)
    }

    pub fn contacts_fresh(&self, now: Millis) -> bool {
        fresh(self.contacts_loaded, now)
    }

    pub fn groups_fresh(&self, now: Millis) -> bool {
        fresh(self.groups_loaded, now)
    }

    /// The next groups call lists again (a message came for a group we do not know).
    pub fn invalidate_groups(&mut self) {
        self.groups_loaded = None;
    }

    /// To be taken as a listing is asked for.
    pub fn begin_listing(&mut self, now: Millis) -> Listing {
        self.order += 1;
        Listing {
            epoch: self.epoch,
            order: self.order,
            started: now,
        }
    }

    /// Whatever is cached may be what made us ask: the next access asks again.
    pub fn contacts_failed(&mut self, listing: Listing) {
        if listing.epoch == self.epoch {
            self.contacts_loaded = None;
        }
    }

    /// Whether to list contacts again soon. Given a reason (who was unknown, which sync was not
    /// understood), the same one asks at most once in [`DIRECTORY_TTL_MS`]: a listing does not
    /// change what it could not tell us.
    pub fn wants_refresh(&mut self, reason: Option<&str>, now: Millis) -> bool {
        let Some(reason) = reason else { return true };
        let recent = |at: &Millis| now - at < DIRECTORY_TTL_MS;
        if self.refreshed_for.get(reason).is_some_and(recent) {
            return false;
        }
        if self.refreshed_for.len() >= MAX_REFRESH_REASONS {
            self.refreshed_for.retain(|_, at| recent(at));
            // Still full of recent ones: forget the oldest rather than grow.
            let excess = (self.refreshed_for.len() + 1).saturating_sub(MAX_REFRESH_REASONS);
            self.refreshed_for.drain(..excess);
        }
        self.refreshed_for.insert(reason.to_owned(), now);
        true
    }

    /// The reply to `listContacts`.
    pub fn apply_contacts(
        &mut self,
        listing: Listing,
        rows: &[wire::Contact],
        identity: &mut SelfIdentity,
        mut peers: Option<&mut DirectPeers>,
    ) -> ContactChanges {
        let mut changes = ContactChanges::default();
        if listing.epoch != self.epoch {
            return changes;
        }
        let me = ContactId::from(identity.self_id());
        let mut next = IndexMap::new();
        let mut timers = HashMap::new();
        for row in rows {
            identity.learn_pair(row.uuid.as_deref(), row.number.as_deref());
            if let Some(peers) = peers.as_deref_mut() {
                peers.learn_pair(row.uuid.as_deref(), row.number.as_deref());
            }
            let Some(mut contact) = to_contact(row, &me) else {
                continue;
            };
            let id = ContactId::from(resolve_id(identity, peers.as_deref(), contact.id.as_str()));
            if id != contact.id {
                contact.is_self = identity.is_self(contact.id.as_str());
                contact.id = id.clone();
            }
            next.insert(id.clone(), contact);
            let seconds = clamp_u32(row.message_expiration_time);
            if seconds > 0 {
                timers.insert(id, seconds);
            }
        }
        // A timer an envelope set after this listing began is newer than its reply.
        for (id, &seconds) in &self.timers {
            if self.changed_since(&Changed::Timer(id.clone()), listing) {
                timers.insert(id.clone(), seconds);
            }
        }
        self.timers = timers;
        let before = std::mem::replace(&mut self.contacts, next);
        self.contacts_loaded = Some(listing.started);
        for (id, contact) in &self.contacts {
            let previous = before.get(id);
            if previous == Some(contact) {
                continue;
            }
            if previous.is_some_and(|p| {
                p.has_avatar != contact.has_avatar || p.avatar_version != contact.avatar_version
            }) {
                changes.new_pictures.push(id.clone());
            }
            changes.changed.push(contact.clone());
        }
        changes
    }

    /// The reply to `listGroups`. Gives the groups that are new or different.
    pub fn apply_groups(
        &mut self,
        listing: Listing,
        rows: &[wire::Group],
        identity: &mut SelfIdentity,
        mut peers: Option<&mut DirectPeers>,
    ) -> Vec<Conversation> {
        if listing.epoch != self.epoch {
            return Vec::new();
        }
        learn_members(rows, identity, peers.as_deref_mut());
        let resolve = |id: &str| resolve_id(identity, peers.as_deref(), id);
        let before = std::mem::take(&mut self.groups);
        for row in rows {
            let Some(group) = self.to_conversation(row, &resolve) else {
                continue;
            };
            // A group changed locally after this listing began is newer than it.
            let newer = before
                .get(&group.id)
                .filter(|_| self.changed_since(&Changed::Chat(group.id.clone()), listing));
            let group = newer.cloned().unwrap_or(group);
            self.groups.insert(group.id.clone(), group);
        }
        // One it lacks that was set after it began is a new group.
        for (id, group) in &before {
            if !self.groups.contains_key(id)
                && self.changed_since(&Changed::Chat(id.clone()), listing)
            {
                self.groups.insert(id.clone(), group.clone());
            }
        }
        self.groups_loaded = Some(listing.started);
        self.groups
            .values()
            .filter(|group| before.get(&group.id) != Some(group))
            .cloned()
            .collect()
    }

    /// The reply to a `listGroups` for one group, after it changed: its photo may be new. A group
    /// we were in that now lists us as no member is marked left.
    pub fn apply_group(
        &mut self,
        listing: Listing,
        row: &wire::Group,
        identity: &mut SelfIdentity,
        mut peers: Option<&mut DirectPeers>,
    ) -> GroupFetch {
        let mut fetched = GroupFetch::default();
        if listing.epoch != self.epoch {
            return fetched;
        }
        let id = ConversationId::group(&row.id);
        *self.avatar_revisions.entry(id.clone()).or_default() += 1;
        learn_members(std::slice::from_ref(row), identity, peers.as_deref_mut());
        let resolve = |id: &str| resolve_id(identity, peers.as_deref(), id);
        let mut group = self.to_conversation(row, &resolve);
        if group.is_none() && self.groups.get(&id).is_some_and(|g| !g.left) {
            fetched.left_to_store = Some(self.mark_left(&row.id));
            group = self.to_conversation(row, &resolve);
        }
        if let Some(group) = &group {
            self.set_group(group.clone());
        }
        fetched.conversation = group;
        fetched
    }
}
