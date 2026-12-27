//! The chats a message can be forwarded to.

use std::collections::HashSet;

use snowdrop_core::stores::views::{Row, TitleOrder, conversation_rows};
use snowdrop_domain::contact::{Contact, format_phone};
use snowdrop_domain::contacts::composable_contacts;
use snowdrop_domain::conversation::Conversation;
use snowdrop_domain::fuzzy::fuzzy_match;
use snowdrop_domain::ids::ConversationKind;
use snowdrop_domain::message_actions::{Refusal, send_refusal};
use snowdrop_domain::message_requests::MessageRequestState;
use snowdrop_domain::text::{is_space, trim};
use snowdrop_domain::{ContactId, ConversationId};

use crate::face::Face;
use crate::look::Look;

/// As few digits as are looked for in numbers.
const DIGITS: usize = 3;

#[derive(Clone)]
pub(super) struct Target {
    pub chat: ConversationId,
    pub title: String,
    pub face: Face,
    /// Whose chat it is. `None` for a group.
    pub who: Option<ContactId>,
    number: Option<String>,
    /// There is a chat already, not only a contact.
    pub begun: bool,
    /// "Direct message", "12 members"…
    kind: String,
    archived: bool,
    /// Why nothing can be sent there. It is listed all the same, so that this can be said.
    pub unavailable: Option<&'static str>,
    /// Not accepted yet: forwarding into it accepts it.
    pub request: bool,
}

/// One that was found, and which characters of its title were, in UTF-16 units.
pub(super) struct Found<'a> {
    pub target: &'a Target,
    pub marks: Vec<usize>,
}

/// Why nothing can be sent to a chat now.
pub(super) fn unavailable(look: &Look<'_>, chat: &Conversation) -> Option<&'static str> {
    if chat.kind == ConversationKind::Group && chat.left {
        return Some("You left this group");
    }
    let contact = |id: &str| look.contacts.get(&id.into()).map(AsRef::as_ref);
    match send_refusal(Some(chat), &contact, look.session.self_id()) {
        Some(Refusal::Blocked) => Some("Blocked"),
        Some(Refusal::LeftGroup) => Some("You left this group"),
        Some(Refusal::AdminsOnly) => Some("Only admins can send here"),
        None => {
            let is_gone = look.peer(chat).is_some_and(|peer| peer.unregistered);
            is_gone.then_some("No longer on Signal")
        }
    }
}

/// The chats, the latest first and the archived ones last, and then the contacts without one.
pub(super) fn targets(look: &Look<'_>, order: &TitleOrder) -> Vec<Target> {
    let rows = conversation_rows(&look.conversations, look.local.conversations(), order);
    let (archived, listed): (Vec<_>, Vec<_>) = rows.iter().partition(|row| row.local.archived);
    let mut targets: Vec<Target> = listed
        .into_iter()
        .chain(archived)
        .map(|row| of_chat(look, row))
        .collect();

    let begun: HashSet<_> = rows.iter().map(|row| &row.conversation.id).collect();
    let me = look.session.me.as_ref();
    let without_chat = |who: &&Contact| !begun.contains(&ConversationId::direct(&who.id));
    targets.extend(me.into_iter().filter(without_chat).map(|me| Target {
        title: "Note to Self".to_owned(),
        kind: String::new(),
        number: None,
        ..of_contact(look, me)
    }));
    let everyone = look.contacts.all().map(AsRef::as_ref);
    let people = composable_contacts(everyone, me.map(|me| &me.id), order);
    targets.extend(
        people
            .into_iter()
            .filter(without_chat)
            .map(|contact| of_contact(look, contact)),
    );
    targets
}

fn of_chat(look: &Look<'_>, row: &Row) -> Target {
    let chat = &*row.conversation;
    let me = look.session.self_id();
    let peer = look.peer(chat);
    let who = match chat.kind {
        ConversationKind::Group => None,
        ConversationKind::Direct => {
            let mut members = chat.member_ids.iter();
            members
                .find(|id| Some(*id) != me)
                .or(chat.member_ids.first())
        }
    };
    let is_me = who == me || peer.is_some_and(|peer| peer.is_self);
    let kind = match (chat.kind, chat.member_ids.len()) {
        (ConversationKind::Group, _) if chat.left => "Left group".to_owned(),
        (ConversationKind::Group, 1) => "1 member".to_owned(),
        (ConversationKind::Group, members) => format!("{members} members"),
        (ConversationKind::Direct, _) if is_me => String::new(),
        (ConversationKind::Direct, _) => "Direct message".to_owned(),
    };
    Target {
        chat: chat.id.clone(),
        title: chat.title.clone(),
        face: Face::of_chat(look, chat),
        who: who.cloned(),
        number: peer.and_then(|peer| peer.number.clone()),
        begun: true,
        kind,
        archived: row.local.archived,
        unavailable: unavailable(look, chat),
        request: look.request_state(&chat.id) == MessageRequestState::Request,
    }
}

fn of_contact(look: &Look<'_>, contact: &Contact) -> Target {
    Target {
        chat: ConversationId::direct(&contact.id),
        title: contact.name.clone(),
        face: Face::of_person(look, contact, None),
        who: Some(contact.id.clone()),
        number: contact.number.clone(),
        begun: false,
        kind: "Contact".to_owned(),
        archived: false,
        unavailable: None,
        request: false,
    }
}

impl Target {
    /// What is said beside the title.
    pub fn about(&self) -> String {
        let number = self.number.as_deref().map(format_phone);
        let parts = match self.unavailable {
            Some(why) => [why.to_owned(), String::new(), String::new()],
            None => [
                self.kind.clone(),
                if self.archived { "Archived" } else { "" }.to_owned(),
                number.unwrap_or_default(),
            ],
        };
        let request = if self.request { "Message request" } else { "" };
        let mut parts: Vec<_> = parts.iter().map(String::as_str).collect();
        parts.push(request);
        parts.retain(|part| !part.is_empty());
        parts.join(" · ")
    }
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// Those that match by name or number, the best first; all of them for no query.
pub(super) fn search<'a>(query: &str, targets: &'a [Target]) -> Vec<Found<'a>> {
    let query = trim(query);
    if query.is_empty() {
        let all = targets.iter().map(|target| Found {
            target,
            marks: Vec::new(),
        });
        return all.collect();
    }
    let number = digits(query);
    let is_number = number.len() >= DIGITS
        && query
            .chars()
            .all(|c| c.is_ascii_digit() || is_space(c) || "+().-".contains(c));
    let mut found: Vec<(f64, Found<'_>)> = targets
        .iter()
        .filter_map(|target| {
            if let Some(name) = fuzzy_match(query, &target.title) {
                let marks = name.indices;
                return Some((name.score, Found { target, marks }));
            }
            let has_number = target
                .number
                .as_deref()
                .is_some_and(|of| digits(of).contains(&number));
            let marks = Vec::new();
            (is_number && has_number).then_some((0.0, Found { target, marks }))
        })
        .collect();
    found.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    found.into_iter().map(|(_, found)| found).collect()
}
