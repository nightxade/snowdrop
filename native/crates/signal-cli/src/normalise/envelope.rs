//! One envelope carries at most one thing (a data message, an edit, a sync transcript, a receipt, a
//! typing notice), and a data message is either an action on another message or visible content.
//! What is unknown or unsupported (calls, stories) is skipped, never an error.

use indexmap::IndexSet;
use serde::Deserialize;
use serde_json::Value;
use snowdrop_core::backend::{
    ClearedChat, DeletedAttachment, DeletedForMe, Edited, Event, MessageRef, PhoneAnswer,
    ReceiptKind,
};
use snowdrop_domain::body_limit::cap_body;
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{PollVote, Reaction, SystemAction};
use snowdrop_domain::reaction_emoji::is_reaction_emoji;
use snowdrop_domain::text::{strip_invisible, trim};
use snowdrop_domain::time::is_sent_time;
use snowdrop_domain::{ContactId, ConversationId};

use super::content::{Meta, build_message, link_previews, system_message};
use super::ranges::body_ranges;
use super::{AdapterEvent, Context};
use crate::wire::{self, address, clamp_u32, whole};
use snowdrop_domain::group_lines::timer_sentence;

/// Signal's clients drop a typing notice after 15 s.
pub const TYPING_STALE_MS: Millis = 15_000;

/// A number that is a real sent time.
fn sent_time(value: f64) -> Option<Millis> {
    whole(value).filter(|&at| is_sent_time(at))
}

fn direct(peer: &str) -> ConversationId {
    ConversationId::direct(&ContactId::from(peer))
}

/// The envelope and what every part of it is read with.
struct Read<'a> {
    context: &'a Context<'a>,
    /// When the server got it, which the sender's clock cannot say.
    server_at: Option<Millis>,
    /// What stands for a sender's time that is not a real one, so that none is stored that would
    /// break every date made from it.
    fallback: Millis,
}

impl Read<'_> {
    fn time(&self, value: f64) -> Millis {
        sent_time(value).unwrap_or(self.fallback)
    }

    fn resolve(&self, id: &str) -> String {
        self.context.resolve(id)
    }

    /// A name for a plain-text sentence, stripped here since no later layer can protect it.
    fn name_of(&self, id: &str, fallback: Option<&str>) -> String {
        if id == self.context.identity.self_id() {
            return "You".to_owned();
        }
        readable((self.context.name_of)(id).as_deref().or(fallback), id)
    }
}

fn readable(name: Option<&str>, id: &str) -> String {
    let name = strip_invisible(name.unwrap_or(id));
    match trim(&name) {
        "" => id.to_owned(),
        name => name.to_owned(),
    }
}

/// Where a data message belongs and whose it is.
struct Origin {
    author: String,
    chat: ConversationId,
    own: bool,
    actor_name: String,
    /// Where an own message's disappearing timer starts.
    timer_start: Millis,
}

/// Parses one SSE `receive` payload, already JSON, into events: none for what cannot or need not
/// be said.
pub fn normalise_receive(payload: &Value, context: &Context<'_>) -> Vec<AdapterEvent> {
    let receive = payload
        .is_object()
        .then(|| wire::Receive::deserialize(payload).ok());
    let Some(Some(receive)) = receive else {
        (context.skipped)("a malformed receive payload");
        return Vec::new();
    };
    if receive.exception.is_some() {
        (context.skipped)("the daemon reported a receive exception");
    }
    let Some(envelope) = receive.envelope else {
        return Vec::new();
    };
    let server_at = envelope.server_received_timestamp.and_then(sent_time);
    let read = Read {
        context,
        server_at,
        fallback: server_at.unwrap_or(context.now),
    };
    if let Some(exception) = receive.exception
        && let Some(notice) = decryption_failure(&envelope, exception.kind.as_deref(), &read)
    {
        return vec![notice];
    }
    normalise_envelope(&envelope, &read)
}

/// An envelope that could not be decrypted would leave an unseen gap, so it becomes a system line
/// that points at the phone.
fn decryption_failure(
    envelope: &wire::Envelope,
    kind: Option<&str>,
    read: &Read<'_>,
) -> Option<AdapterEvent> {
    let has_content = envelope.data_message.is_some()
        || envelope.edit_message.is_some()
        || envelope.sync_message.is_some()
        || envelope.receipt_message.is_some()
        || envelope.typing_message.is_some();
    let sender = address(
        envelope.source_uuid.as_ref(),
        envelope.source_number.as_ref(),
        envelope.source.as_ref(),
    )
    .filter(|id| !id.is_empty() && !read.context.identity.is_self(id))?;
    if has_content {
        return None;
    }
    let known = (read.context.name_of)(sender);
    let name = readable(known.as_deref().or(envelope.source_name.as_deref()), sender);
    // As Signal Desktop words it, with its button. signal-cli holds the message until the user
    // trusts the new key, then delivers it.
    let (text, action) = if kind == Some("UntrustedIdentityException") {
        let contact_id = ContactId::from(sender);
        (
            format!("Safety Number with {name} has changed"),
            Some(SystemAction::SafetyNumber { contact_id }),
        )
    } else {
        let text = format!(
            "Couldn't decrypt a message from {name}. Check the safety number on your phone."
        );
        (text, None)
    };
    let message = system_message(
        direct(sender),
        sender,
        read.context.now,
        read.time(envelope.timestamp),
        text,
        "decrypt",
        action,
    );
    Some(said(message, None))
}

fn said(message: snowdrop_domain::Message, server_at: Option<Millis>) -> AdapterEvent {
    AdapterEvent::Event(Event::Message {
        message: Box::new(message),
        server_at,
    })
}

fn normalise_envelope(envelope: &wire::Envelope, read: &Read<'_>) -> Vec<AdapterEvent> {
    let context = read.context;
    let skip = |why| {
        (context.skipped)(why);
        Vec::new()
    };
    let raw = address(
        envelope.source_uuid.as_ref(),
        envelope.source_number.as_ref(),
        envelope.source.as_ref(),
    );
    let Some(raw) = raw.filter(|id| !id.is_empty()) else {
        return skip("an envelope without a source");
    };
    let source = read.resolve(raw);

    if let Some(receipt) = &envelope.receipt_message {
        return from_receipt(receipt, source);
    }
    if let Some(typing) = &envelope.typing_message {
        return from_typing(typing, envelope.timestamp, &source, read);
    }
    if let Some(sync) = &envelope.sync_message {
        // Only our own devices send these: from anyone else one is forged or misrouted, and none of
        // it is acted on.
        if source != context.identity.self_id() {
            return skip("a sync message not from us");
        }
        return from_sync(sync, read.time(envelope.timestamp), read);
    }

    let edit = envelope.edit_message.as_ref();
    let data = envelope
        .data_message
        .as_ref()
        .or(edit.map(|e| &e.data_message));
    if let Some(data) = data {
        let origin = Origin {
            chat: data
                .group_info
                .as_ref()
                .map_or_else(|| direct(&source), |g| ConversationId::group(&g.group_id.0)),
            own: source == context.identity.self_id(),
            actor_name: read.name_of(&source, envelope.source_name.as_deref()),
            timer_start: context.now.min(read.server_at.unwrap_or(context.now)),
            author: source,
        };
        return match edit {
            Some(edit) => vec![from_edit(edit, &origin, read)],
            None => from_data(data, &origin, read),
        };
    }

    skip(if envelope.call_message.is_some() {
        "a call message"
    } else if envelope.story_message.is_some() {
        "a story"
    } else {
        "an empty envelope"
    })
}

fn from_receipt(receipt: &wire::Receipt, from: String) -> Vec<AdapterEvent> {
    let kind = if receipt.is_read == Some(true) {
        ReceiptKind::Read
    } else if receipt.is_viewed == Some(true) {
        ReceiptKind::Viewed
    } else if receipt.is_delivery == Some(true) {
        ReceiptKind::Delivered
    } else {
        return Vec::new();
    };
    if receipt.timestamps.is_empty() {
        return Vec::new();
    }
    vec![AdapterEvent::Event(Event::Receipt {
        from: ContactId::from(from),
        sent_ats: receipt.timestamps.iter().map(|t| t.0).collect(),
        kind,
    })]
}

fn from_typing(
    typing: &wire::Typing,
    envelope_time: f64,
    source: &str,
    read: &Read<'_>,
) -> Vec<AdapterEvent> {
    if source == read.context.identity.self_id() {
        return Vec::new();
    }
    // A replay after a reconnect must not show people typing minutes ago. The server's receive time
    // is immune to the sender's clock; the sender's own is the last resort.
    let at = read
        .server_at
        .or_else(|| typing.timestamp.map(|t| read.time(t)))
        .unwrap_or_else(|| read.time(envelope_time));
    if read.context.now - at > TYPING_STALE_MS {
        return Vec::new();
    }
    let chat = typing
        .group_id
        .as_ref()
        .map_or_else(|| direct(source), |id| ConversationId::group(&id.0));
    vec![AdapterEvent::Event(Event::Typing {
        chat,
        who: ContactId::from(source),
        typing: typing.action.to_uppercase() == "STARTED",
    })]
}

fn from_sync(sync: &wire::SyncMessage, sent_at: Millis, read: &Read<'_>) -> Vec<AdapterEvent> {
    let skipped = read.context.skipped;
    let mut events = Vec::new();
    if let Some(sent) = &sync.sent_message {
        events.extend(from_transcript(sent, read));
    }
    if !sync.read_messages.is_empty() {
        events.push(AdapterEvent::Event(Event::ReadElsewhere {
            messages: sync
                .read_messages
                .iter()
                .filter_map(|r| {
                    let author = address(
                        r.sender_uuid.as_ref(),
                        r.sender_number.as_ref(),
                        r.sender.as_ref(),
                    );
                    let author = author.filter(|a| !a.is_empty())?;
                    Some(MessageRef {
                        author: ContactId::from(read.resolve(author)),
                        sent_at: r.timestamp.0,
                    })
                })
                .collect(),
            // The sync message's own time is when the other device sent it: when it was read.
            at: Some(sent_at),
        }));
    }
    if let Some(deleted) = &sync.delete_for_me {
        match deleted_for_me(deleted, read) {
            Some(deleted) => {
                events.push(AdapterEvent::Event(Event::DeletedForMe(Box::new(deleted))));
            }
            None => skipped("a synced delete with nothing to apply"),
        }
    }
    if let Some(answer) = &sync.message_request_response {
        match request_answered(answer, sent_at, read) {
            Some(event) => events.push(AdapterEvent::Event(event)),
            None => skipped("a synced message request answer of no known kind or target"),
        }
    }
    if let Some(verified) = &sync.verified {
        match identity_marked(verified, sent_at, read) {
            Some(event) => events.push(AdapterEvent::Event(event)),
            None => skipped("a synced verification of no known state or target"),
        }
    }
    // Right after linking, these say there is fresh directory data to list, whatever is cached.
    if matches!(sync.kind.as_deref(), Some("CONTACTS_SYNC" | "GROUPS_SYNC"))
        || !sync.blocked_numbers.is_empty()
        || !sync.blocked_group_ids.is_empty()
    {
        events.push(AdapterEvent::ContactsChanged);
    }
    if events.is_empty() {
        skipped("an unrecognised sync message");
        events.push(AdapterEvent::DirectoryHint {
            sync_type: sync
                .kind
                .as_deref()
                .filter(|kind| !kind.is_empty())
                .map(|kind| first_units(kind, 64)),
        });
    }
    events
}

/// The longest start of `text` of at most `units` UTF-16 units.
fn first_units(text: &str, units: usize) -> String {
    let mut left = units;
    text.chars()
        .take_while(|c| {
            let fits = left >= c.len_utf16();
            left = left.saturating_sub(c.len_utf16());
            fits
        })
        .collect()
}

fn from_transcript(sent: &wire::SentTranscript, read: &Read<'_>) -> Vec<AdapterEvent> {
    let to = &sent.to;
    let me = read.context.identity.self_id();
    // No destination and no group: a note to self.
    let peer = address(
        to.destination_uuid.as_ref(),
        to.destination_number.as_ref(),
        to.destination.as_ref(),
    )
    .filter(|d| !d.is_empty())
    .map_or_else(|| me.to_owned(), |d| read.resolve(d));
    let group = sent
        .data_message
        .as_ref()
        .or(to.edit_message.as_ref().map(|e| &e.data_message))
        .and_then(|d| d.group_info.as_ref());
    let origin = Origin {
        author: me.to_owned(),
        chat: group.map_or_else(|| direct(&peer), |g| ConversationId::group(&g.group_id.0)),
        own: true,
        actor_name: "You".to_owned(),
        timer_start: read
            .context
            .now
            .min(read.server_at.unwrap_or(read.context.now)),
    };
    let mut events = Vec::new();
    if let Some(edit) = &to.edit_message {
        events.push(from_edit(edit, &origin, read));
    }
    if let Some(data) = &sent.data_message {
        events.extend(from_data(data, &origin, read));
    }
    events
}

fn request_answered(answer: &wire::RequestResponse, at: Millis, read: &Read<'_>) -> Option<Event> {
    let kind = match answer.kind.as_deref()? {
        "ACCEPT" => PhoneAnswer::Accept,
        "UNBLOCK_AND_ACCEPT" => PhoneAnswer::UnblockAndAccept,
        "DELETE" => PhoneAnswer::Delete,
        "BLOCK" => PhoneAnswer::Block,
        "BLOCK_AND_DELETE" => PhoneAnswer::BlockAndDelete,
        "SPAM" => PhoneAnswer::Spam,
        "BLOCK_AND_SPAM" => PhoneAnswer::BlockAndSpam,
        _ => return None,
    };
    let person = address(
        answer.thread_aci.as_ref(),
        answer.thread_e164.as_ref(),
        None,
    );
    let chat = match &answer.group_id {
        Some(group) => ConversationId::group(&group.0),
        None => direct(&read.resolve(person?)),
    };
    // Someone named by both ACI and number may be kept under the number.
    let also_known_as = match (&answer.group_id, &answer.thread_aci, &answer.thread_e164) {
        (None, Some(_), Some(number)) => Some(direct(&read.resolve(number))),
        _ => None,
    }
    .filter(|other| *other != chat);
    Some(Event::RequestAnswered {
        chat,
        also_known_as,
        answer: kind,
        at,
    })
}

fn identity_marked(verified: &wire::Verified, at: Millis, read: &Read<'_>) -> Option<Event> {
    let who = address(
        verified.destination_aci.as_ref(),
        verified.destination_number.as_ref(),
        None,
    )?;
    let state = verified.state.as_deref()?;
    matches!(state, "VERIFIED" | "DEFAULT" | "UNVERIFIED").then(|| Event::IdentityMarked {
        contact: ContactId::from(read.resolve(who)),
        verified: state == "VERIFIED",
        at,
    })
}

/// A PNI is printed with a prefix; without it it folds to the id every other sender arrives as.
fn plain_service_id(id: &str) -> &str {
    id.strip_prefix("PNI:").unwrap_or(id)
}

fn service_or_number<'a>(
    service: Option<&'a String>,
    number: Option<&'a String>,
) -> Option<&'a str> {
    match service.filter(|s| !s.is_empty()) {
        Some(service) => Some(plain_service_id(service)),
        None => number.map(String::as_str),
    }
    .filter(|id| !id.is_empty())
}

fn deleted_chat(thread: Option<&wire::DeletedThread>, read: &Read<'_>) -> Option<ConversationId> {
    let thread = thread?;
    if let Some(group) = thread.thread_group_id.as_deref().filter(|g| !g.is_empty()) {
        return Some(ConversationId::group(group));
    }
    let person = service_or_number(
        thread.thread_service_id.as_ref(),
        thread.thread_e164.as_ref(),
    )?;
    Some(direct(&read.resolve(person)))
}

fn deleted_ref(message: &wire::DeletedMessage, read: &Read<'_>) -> Option<MessageRef> {
    let author = service_or_number(
        message.author_service_id.as_ref(),
        message.author_e164.as_ref(),
    )?;
    Some(MessageRef {
        author: ContactId::from(read.resolve(author)),
        sent_at: message.sent_timestamp.0,
    })
}

/// A "delete for me" synced from another device. A "local only" delete is a full delete naming no
/// message. What names no chat or message is left out; `None` when nothing is left.
fn deleted_for_me(deleted: &wire::DeleteForMe, read: &Read<'_>) -> Option<DeletedForMe> {
    let refs = |list: &[wire::DeletedMessage]| -> Vec<MessageRef> {
        list.iter().filter_map(|m| deleted_ref(m, read)).collect()
    };
    let chat = |thread: &Option<wire::DeletedThread>| deleted_chat(thread.as_ref(), read);
    let mut messages = Vec::new();
    for delete in &deleted.message_deletes {
        if let Some(id) = chat(&delete.conversation) {
            messages.extend(refs(&delete.messages).into_iter().map(|m| (id.clone(), m)));
        }
    }
    let cleared = deleted.conversation_deletes.iter().filter_map(|d| {
        Some(ClearedChat {
            chat: chat(&d.conversation)?,
            newest: refs(&d.most_recent_messages),
            newest_lasting: refs(&d.most_recent_non_expiring_messages),
            whole: d.is_full_delete == Some(true),
        })
    });
    let local = deleted
        .local_only_conversation_deletes
        .iter()
        .filter_map(|d| {
            Some(ClearedChat {
                chat: chat(&d.conversation)?,
                newest: Vec::new(),
                newest_lasting: Vec::new(),
                whole: true,
            })
        });
    let chats: Vec<ClearedChat> = cleared.chain(local).collect();
    let named = |value: &Option<String>| value.clone().filter(|v| !v.is_empty());
    let attachments: Vec<DeletedAttachment> = deleted
        .attachment_deletes
        .iter()
        .filter_map(|d| {
            let file = DeletedAttachment {
                chat: chat(&d.conversation)?,
                message: deleted_ref(d.target_message.as_ref()?, read)?,
                client_uuid: named(&d.client_uuid),
                digest: named(&d.fallback_digest),
                plaintext_hash: named(&d.fallback_plaintext_hash),
            };
            // Naming no file, there is nothing to find.
            (file.client_uuid.is_some() || file.digest.is_some() || file.plaintext_hash.is_some())
                .then_some(file)
        })
        .collect();
    (!messages.is_empty() || !chats.is_empty() || !attachments.is_empty()).then_some(DeletedForMe {
        messages,
        chats,
        attachments,
        server_at: read.server_at,
    })
}

fn from_edit(edit: &wire::EditMessage, origin: &Origin, read: &Read<'_>) -> AdapterEvent {
    let data = &edit.data_message;
    let text = data.message.as_deref().unwrap_or_default();
    let ranges = body_ranges(text, &data.text_styles, &data.mentions, &|id| {
        read.resolve(id)
    });
    let (body, ranges) = match cap_body(text, &ranges) {
        Some(capped) => (capped.body, capped.ranges),
        None => (text, ranges),
    };
    let edited_at = read.time(data.timestamp);
    AdapterEvent::Event(Event::Edited(Box::new(Edited {
        chat: origin.chat.clone(),
        target: MessageRef {
            author: ContactId::from(origin.author.as_str()),
            sent_at: edit.target_sent_timestamp.0,
        },
        body: body.to_owned(),
        ranges,
        edited_at,
        server_at: read.server_at,
        previews: link_previews(&data.previews, &origin.author, edited_at),
    })))
}

/// The other message a data message acts on, by its author and time.
fn target(
    uuid: Option<&String>,
    number: Option<&String>,
    legacy: Option<&String>,
    sent_at: Millis,
    read: &Read<'_>,
) -> Option<MessageRef> {
    let author = read.resolve(address(uuid, number, legacy)?);
    (!author.is_empty()).then(|| MessageRef {
        author: ContactId::from(author),
        sent_at,
    })
}

fn target_of(to: &wire::Target, read: &Read<'_>) -> Option<MessageRef> {
    target(
        to.target_author_uuid.as_ref(),
        to.target_author_number.as_ref(),
        to.target_author.as_ref(),
        to.target_sent_timestamp.0,
        read,
    )
}

/// What a data message is.
enum Action {
    /// Something to show.
    Content,
    /// An action on another message; `None` when it says too little to be applied.
    OnMessage(Option<Event>),
}

fn action(data: &wire::DataMessage, origin: &Origin, read: &Read<'_>) -> Action {
    use Action::OnMessage;
    let chat = || origin.chat.clone();
    let author = || ContactId::from(origin.author.as_str());
    let at = || read.time(data.timestamp);

    if let Some(r) = &data.reaction {
        let target = target(
            r.target_author_uuid.as_ref(),
            r.target_author_number.as_ref(),
            r.target_author.as_ref(),
            r.target_sent_timestamp.0,
            read,
        );
        // A reaction is one emoji: free text from a sender is dropped.
        return OnMessage(
            target
                .filter(|_| is_reaction_emoji(&r.emoji))
                .map(|target| Event::Reaction {
                    chat: chat(),
                    target,
                    reaction: Reaction {
                        emoji: r.emoji.clone(),
                        author_id: author(),
                        at: at(),
                    },
                    remove: r.is_remove == Some(true),
                    server_at: read.server_at,
                }),
        );
    }
    if let Some(delete) = &data.remote_delete {
        return OnMessage(Some(Event::Deleted {
            chat: chat(),
            target: MessageRef {
                author: author(),
                sent_at: delete.timestamp.0,
            },
            by_admin: None,
        }));
    }
    if let Some(delete) = &data.admin_delete {
        // Only a group has admins: elsewhere this would let a peer delete our own messages.
        let target = data
            .group_info
            .as_ref()
            .and_then(|_| target_of(delete, read));
        return OnMessage(target.map(|target| Event::Deleted {
            chat: chat(),
            target,
            by_admin: Some(author()),
        }));
    }
    if let Some(pin) = data.pin_message.as_ref().or(data.unpin_message.as_ref()) {
        return OnMessage(target_of(pin, read).map(|target| Event::Pinned {
            chat: chat(),
            target,
            pinned: data.pin_message.is_some(),
            by: author(),
            at: at(),
        }));
    }
    // A vote naming an option that is no index is not a vote: it is read as absent.
    if let Some((vote, options)) = data
        .poll_vote
        .as_ref()
        .and_then(|vote| Some((vote, options_of(&vote.option_indexes)?)))
    {
        return OnMessage(poll_vote(vote, options, origin, at(), read));
    }
    data.poll_terminate.as_ref().map_or(Action::Content, |end| {
        OnMessage(Some(Event::PollEnded {
            chat: chat(),
            target: MessageRef {
                author: author(),
                sent_at: end.target_sent_timestamp.0,
            },
            at: at(),
            server_at: read.server_at,
        }))
    })
}

/// The options a vote chose, each once: a repeated one would count twice.
fn options_of(indexes: &[f64]) -> Option<Vec<usize>> {
    let mut options = IndexSet::new();
    for &index in indexes {
        let index = whole(index).and_then(|i| u32::try_from(i).ok())?;
        options.insert(usize::try_from(index).ok()?);
    }
    Some(options.into_iter().collect())
}

fn poll_vote(
    vote: &wire::PollVote,
    options: Vec<usize>,
    origin: &Origin,
    at: Millis,
    read: &Read<'_>,
) -> Option<Event> {
    let target = target(
        vote.author_uuid.as_ref(),
        vote.author_number.as_ref(),
        vote.author.as_ref(),
        vote.target_sent_timestamp.0,
        read,
    )?;
    Some(Event::PollVote {
        chat: origin.chat.clone(),
        target,
        vote: PollVote {
            voter_id: ContactId::from(origin.author.as_str()),
            option_indexes: options,
            vote_count: clamp_u32(vote.vote_count.unwrap_or(0.0)),
            at,
        },
        server_at: read.server_at,
    })
}

fn from_data(data: &wire::DataMessage, origin: &Origin, read: &Read<'_>) -> Vec<AdapterEvent> {
    if let Action::OnMessage(event) = action(data, origin, read) {
        return event.map(AdapterEvent::Event).into_iter().collect();
    }
    let sent_at = read.time(data.timestamp);
    let now = read.context.now;
    let line = |text, kind| {
        let chat = origin.chat.clone();
        said(
            system_message(chat, &origin.author, now, sent_at, text, kind, None),
            None,
        )
    };

    let mut events = Vec::new();
    let updated = data
        .group_info
        .as_ref()
        .filter(|g| g.kind.as_deref() == Some("UPDATE"));
    if let Some(group) = updated {
        // Only listing the group again tells what changed; a timer line here would take the same
        // id as the backend's line.
        events.push(AdapterEvent::GroupChanged {
            group_id: group.group_id.0.clone(),
            chat: origin.chat.clone(),
            actor: ContactId::from(origin.author.as_str()),
            sent_at,
        });
        let has_content = data.message.as_deref().is_some_and(|m| !m.is_empty())
            || !data.attachments.is_empty()
            || data.quote.is_some();
        if !has_content {
            return events;
        }
    } else if data.is_expiration_update == Some(true) {
        let seconds = data.expires_in_seconds.as_ref().map_or(0, |s| s.0);
        events.push(AdapterEvent::ExpirationChanged {
            chat: origin.chat.clone(),
            seconds,
        });
        let text = timer_sentence(Some(&origin.actor_name), seconds);
        events.push(line(text, "timer"));
        return events;
    }

    if data.group_call_update.is_some() {
        let name = read.name_of(&origin.author, Some(&origin.actor_name));
        events.push(line(format!("{name} started a group call."), "call"));
        return events;
    }

    let meta = Meta {
        chat: &origin.chat,
        author: &origin.author,
        sent_at,
        received_at: now,
        own: origin.own,
        timer_start: origin.timer_start,
    };
    match build_message(data, &meta, &|id| read.resolve(id)) {
        Some(message) => events.push(said(message, read.server_at)),
        None if events.is_empty() => (read.context.skipped)("a data message without content"),
        None => {}
    }
    events
}
