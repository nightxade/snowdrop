//! Our requests as signal-cli's JSON-RPC parameters. The names are the CLI's flags in camel case
//! (`--quote-timestamp` is `quoteTimestamp`); a flag given many times takes an array under its
//! singular name.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::{Map, Value, json};
use snowdrop_core::backend::{
    AvatarChange, FailureReason, GroupChange, Media, NewGroup, OutgoingPoll, PollVoteInput,
    ProfileUpdate, ReadSummary, ReceiptOutcome, RecipientFailure, SyncOutcome,
};
use snowdrop_core::error::{ErrorKind, Result};
use snowdrop_domain::conversation::{GroupLinkMode, GroupPermission};
use snowdrop_domain::groups::{
    MAX_DESCRIPTION_BYTES, MAX_DESCRIPTION_GRAPHEMES, MAX_TITLE_BYTES, MAX_TITLE_GRAPHEMES,
};
use snowdrop_domain::ids::Millis;
use snowdrop_domain::message::{BodyRange, Quote, QuotedAttachment};
use snowdrop_domain::profile::{ABOUT_LIMIT, FieldLimit, NAME_LIMIT};
use snowdrop_domain::text::{graphemes, trim, utf16_len};
use snowdrop_domain::{ContactId, ConversationId, ConversationKind};

use crate::errors::{RpcError, failure, signal_error};
use crate::identity::SelfIdentity;
use crate::normalise::{mention_params, text_style_params};
use crate::wire;

pub type Params = Map<String, Value>;

/// Who a failure names when the reply gives neither uuid nor number: an id no contact has.
pub const UNKNOWN_RECIPIENT_ID: &str = "unknown-recipient";

/// An emoji is one character; the byte cap keeps a pasted string out.
const ABOUT_EMOJI_LIMIT: FieldLimit = FieldLimit {
    graphemes: 1,
    bytes: 32,
};
const POLL_QUESTION_GRAPHEMES: usize = 100;
/// signal-cli counts UTF-16 units when sending.
const POLL_OPTION_UNITS: usize = 100;
const POLL_OPTIONS: std::ops::RangeInclusive<usize> = 2..=10;
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

fn refused(message: &str) -> snowdrop_core::error::Error {
    failure(ErrorKind::User, message)
}

/// Where a chat's messages go. `address_for` says where a direct chat keyed by an id is really
/// addressed (see [`crate::peers::DirectPeers::address_for`]).
pub fn target_params(
    chat: &ConversationId,
    identity: &SelfIdentity,
    address_for: &dyn Fn(&str) -> Option<String>,
) -> Result<Params> {
    let Some((kind, target)) = chat.parts() else {
        return Err(refused(&format!("Not a conversation id: {chat}")));
    };
    let params = match kind {
        ConversationKind::Group => [("groupId".to_owned(), json!(target))],
        // To our own address it must be a note to self, or only the other devices get it.
        ConversationKind::Direct if identity.is_self(target) => {
            [("noteToSelf".to_owned(), json!(true))]
        }
        ConversationKind::Direct => {
            let address = address_for(target).filter(|a| !a.is_empty()).ok_or_else(|| {
                refused(
                    "This number now belongs to someone else, so you can't message it from this \
                     chat.",
                )
            })?;
            [("recipient".to_owned(), json!([address]))]
        }
    };
    Ok(params.into_iter().collect())
}

/// Percent-encodes all but the characters `encodeURIComponent` keeps.
fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            for digit in [byte >> 4, byte & 0xf] {
                out.extend(char::from_digit(u32::from(digit), 16).map(|c| c.to_ascii_uppercase()));
            }
        }
    }
    out
}

fn is_media_type(text: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
    };
    text.split_once('/')
        .is_some_and(|(kind, sub)| part(kind) && part(sub))
}

/// An RFC 2397 data URI with signal-cli's `filename`, encoded since signal-cli decodes it (and a
/// `;` or `,` would break the URI).
pub fn to_data_uri(content_type: &str, file_name: &str, base64: &str) -> Result<String> {
    // signal-cli takes what fails its pattern, which needs data, as a path on its own machine.
    if base64.is_empty() {
        return Err(refused("Empty files can't be sent."));
    }
    // No parameters: a recorder's `audio/webm;codecs=opus` goes out as `audio/webm`.
    let bare = trim(content_type.split(';').next().unwrap_or_default());
    let content_type = if is_media_type(bare) {
        bare
    } else {
        "application/octet-stream"
    };
    let name = if file_name.is_empty() {
        "file"
    } else {
        file_name
    };
    Ok(format!(
        "data:{content_type};filename={};base64,{base64}",
        encode_component(name)
    ))
}

/// [`to_data_uri`] of bytes.
pub fn data_uri(content_type: &str, file_name: &str, bytes: &[u8]) -> Result<String> {
    to_data_uri(content_type, file_name, &STANDARD.encode(bytes))
}

fn within(text: &str, limit: FieldLimit) -> bool {
    text.len() <= limit.bytes && graphemes(text).nth(limit.graphemes).is_none()
}

fn to_params(value: &impl Serialize) -> Params {
    match serde_json::to_value(value) {
        Ok(Value::Object(params)) => params,
        _ => Params::new(),
    }
}

/// `updateProfile`. Every text is sent, so that clearing one works; the photo only when it changes.
/// The limits are Signal Desktop's, checked here so that nothing over them reaches the server.
pub fn profile_params(update: &ProfileUpdate) -> Result<Params> {
    let given = trim(&update.given_name);
    if given.is_empty() {
        return Err(refused("A first name is required."));
    }
    let family = trim(&update.family_name);
    let checks = [
        (given, NAME_LIMIT),
        (family, NAME_LIMIT),
        (update.about.as_str(), ABOUT_LIMIT),
        (update.about_emoji.as_str(), ABOUT_EMOJI_LIMIT),
    ];
    if !checks.into_iter().all(|(text, limit)| within(text, limit)) {
        return Err(refused("That profile text is too long."));
    }
    let mut params = to_params(&json!({
        "givenName": given,
        "familyName": family,
        "about": update.about,
        "aboutEmoji": update.about_emoji,
    }));
    match &update.avatar {
        AvatarChange::Keep => {}
        AvatarChange::Remove => {
            params.insert("removeAvatar".to_owned(), json!(true));
        }
        AvatarChange::Set(photo) => {
            let uri = data_uri(&photo.content_type, "avatar", &photo.bytes)?;
            params.insert("avatar".to_owned(), json!(uri));
        }
    }
    Ok(params)
}

/// A group photo is an image of a type we know; nothing else reaches signal-cli.
fn group_avatar(photo: &Media) -> Result<String> {
    let known = matches!(
        photo.content_type.as_str(),
        "image/jpeg" | "image/png" | "image/gif" | "image/webp"
    );
    if !known || photo.bytes.is_empty() {
        return Err(refused("That group photo is not usable."));
    }
    data_uri(&photo.content_type, "avatar", &photo.bytes)
}

fn group_title(title: &str) -> Result<&str> {
    let title = trim(title);
    if title.is_empty() {
        return Err(refused("A group needs a name."));
    }
    check_group_text(title, MAX_TITLE_GRAPHEMES, MAX_TITLE_BYTES, "group name")?;
    Ok(title)
}

fn check_group_text(text: &str, max: usize, max_bytes: usize, what: &str) -> Result<()> {
    let limit = FieldLimit {
        graphemes: max,
        bytes: max_bytes,
    };
    if within(text, limit) {
        Ok(())
    } else {
        Err(refused(&format!("That {what} is too long.")))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateGroup<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    group_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    avatar: Option<String>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    member: &'a [ContactId],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    remove_member: &'a [ContactId],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    admin: &'a [ContactId],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    remove_admin: &'a [ContactId],
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    reset_link: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_permission_add_member: Option<GroupPermission>,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_permission_edit_details: Option<GroupPermission>,
    #[serde(skip_serializing_if = "Option::is_none")]
    set_permission_send_messages: Option<GroupPermission>,
}

/// `updateGroup` for a change: only what is set is sent.
pub fn group_change_params(group_id: &str, change: &GroupChange) -> Result<Params> {
    let name = change.title.as_deref().map(group_title).transpose()?;
    let description = change.description.as_deref();
    if let Some(description) = description {
        check_group_text(
            description,
            MAX_DESCRIPTION_GRAPHEMES,
            MAX_DESCRIPTION_BYTES,
            "group description",
        )?;
    }
    Ok(to_params(&UpdateGroup {
        group_id: Some(group_id),
        name,
        description,
        avatar: change.avatar.as_ref().map(group_avatar).transpose()?,
        member: &change.add_members,
        remove_member: &change.remove_members,
        admin: &change.add_admins,
        remove_admin: &change.remove_admins,
        link: change.link.map(|link| match link {
            GroupLinkMode::Off => "disabled",
            GroupLinkMode::On => "enabled",
            GroupLinkMode::Approval => "enabled-with-approval",
        }),
        reset_link: change.reset_link,
        set_permission_add_member: change.who_adds_members,
        set_permission_edit_details: change.who_edits_details,
        set_permission_send_messages: change.who_sends,
    }))
}

/// `updateGroup` without a `groupId` makes the group.
pub fn new_group_params(group: &NewGroup) -> Result<Params> {
    let name = group_title(&group.title)?;
    Ok(to_params(&UpdateGroup {
        group_id: None,
        name: Some(name),
        description: None,
        avatar: group.avatar.as_ref().map(group_avatar).transpose()?,
        member: &group.members,
        remove_member: &[],
        admin: &[],
        remove_admin: &[],
        link: None,
        reset_link: false,
        set_permission_add_member: None,
        set_permission_edit_details: None,
        set_permission_send_messages: None,
    }))
}

/// A custom emoji used in a body, for a daemon that can deliver them.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct CustomEmoji {
    pub name: String,
    /// A data URI.
    pub attachment: String,
}

/// The preview to attach, its image already a data URI.
#[derive(Clone, PartialEq, Eq)]
pub struct PreviewParam {
    pub url: String,
    pub title: String,
    pub description: Option<String>,
    pub image: Option<String>,
}

crate::lenient::private_debug!(CustomEmoji, PreviewParam);

impl std::fmt::Debug for MessageInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MessageInput")
    }
}

/// A send or an edit. The files are already data URIs or paths.
#[derive(Clone, Copy, Default)]
pub struct MessageInput<'a> {
    pub body: &'a str,
    pub ranges: &'a [BodyRange],
    pub quote: Option<&'a Quote>,
    pub attachments: &'a [String],
    /// Every audio file of this send is a voice note.
    pub voice_note: bool,
    /// Makes this an edit of the message sent at this time.
    pub edit_timestamp: Option<Millis>,
    pub custom_emoji: &'a [CustomEmoji],
    pub preview: Option<&'a PreviewParam>,
    /// From [`sticker_param`].
    pub sticker: Option<&'a str>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Send<'a> {
    message: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    text_style: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mention: Vec<String>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    attachment: &'a [String],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    voice_note: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    edit_timestamp: Option<Millis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sticker: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_description: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_image: Option<&'a str>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    custom_emoji: &'a [CustomEmoji],
    #[serde(skip_serializing_if = "Option::is_none")]
    quote_timestamp: Option<Millis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote_author: Option<&'a ContactId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote_message: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    quote_text_style: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    quote_mention: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    quote_attachment: Vec<String>,
}

fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|t| !t.is_empty())
}

pub fn message_params(input: &MessageInput<'_>) -> Params {
    let preview = input.preview;
    let quote = input.quote;
    let quoted_ranges = quote.and_then(|q| q.ranges.as_deref()).unwrap_or_default();
    to_params(&Send {
        message: input.body,
        text_style: text_style_params(input.ranges),
        mention: mention_params(input.ranges),
        attachment: input.attachments,
        voice_note: input.voice_note && !input.attachments.is_empty(),
        edit_timestamp: input.edit_timestamp,
        sticker: input.sticker,
        preview_url: preview.map(|p| p.url.as_str()),
        // signal-cli takes a missing title as "", and an empty card helps nobody.
        preview_title: preview.map(|p| {
            if p.title.is_empty() {
                p.url.as_str()
            } else {
                p.title.as_str()
            }
        }),
        preview_description: preview.and_then(|p| filled(p.description.as_deref())),
        preview_image: preview.and_then(|p| filled(p.image.as_deref())),
        custom_emoji: input.custom_emoji,
        quote_timestamp: quote.map(|q| q.sent_at),
        quote_author: quote.map(|q| &q.author_id),
        quote_message: quote.map(|q| q.text.as_str()),
        quote_text_style: text_style_params(quoted_ranges),
        quote_mention: mention_params(quoted_ranges),
        quote_attachment: quote
            .and_then(|q| q.attachments.as_deref())
            .map(quote_attachment_params)
            .unwrap_or_default(),
    })
}

/// `quoteAttachment`: `contentType[:filename]`. A third part would be a preview file's path, so
/// colons in names are replaced and types that are not `type/subtype` skipped.
pub fn quote_attachment_params(attachments: &[QuotedAttachment]) -> Vec<String> {
    attachments
        .iter()
        .filter(|a| is_media_type(&a.content_type))
        .map(|a| match a.file_name.as_deref().filter(|n| !n.is_empty()) {
            Some(name) => format!("{}:{}", a.content_type, name.replace(':', "_")),
            None => a.content_type.clone(),
        })
        .collect()
}

/// `sendPollCreate`, checked here so that nothing signal-cli would refuse reaches it.
pub fn poll_create_params(poll: &OutgoingPoll) -> Result<Params> {
    let question = trim(&poll.question);
    let options: Vec<&str> = poll
        .options
        .iter()
        .map(|o| trim(o))
        .filter(|o| !o.is_empty())
        .collect();
    let fine = !question.is_empty()
        && graphemes(question).nth(POLL_QUESTION_GRAPHEMES).is_none()
        && POLL_OPTIONS.contains(&options.len())
        && options.iter().all(|o| utf16_len(o) <= POLL_OPTION_UNITS);
    if !fine {
        return Err(refused("This poll can't be sent."));
    }
    let mut params = to_params(&json!({ "question": question, "option": options }));
    if !poll.allow_multiple {
        params.insert("noMulti".to_owned(), json!(true));
    }
    Ok(params)
}

/// `sendPollVote`. The options are sent even when empty (a vote taken back). Signal numbers them 0
/// to 9 and counts votes from 1.
pub fn poll_vote_params(vote: &PollVoteInput) -> Result<Params> {
    let distinct = vote
        .options
        .iter()
        .enumerate()
        .all(|(at, o)| *o <= 9 && !vote.options[..at].contains(o));
    let fine = distinct
        && (1..=MAX_SAFE_INTEGER).contains(&vote.poll.sent_at)
        && (1..=i32::MAX.unsigned_abs()).contains(&vote.vote_count);
    if !fine {
        return Err(refused("This vote can't be sent."));
    }
    Ok(to_params(&json!({
        "pollAuthor": vote.poll.author,
        "pollTimestamp": vote.poll.sent_at,
        "option": vote.options,
        "voteCount": vote.vote_count,
    })))
}

/// `--sticker`: `packIdHex:stickerId`. A malformed pair fails here, not in the daemon, whose
/// message would repeat it.
pub fn sticker_param(pack_id: &str, sticker_id: u32) -> Result<String> {
    let hex = !pack_id.is_empty()
        && pack_id
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if hex {
        Ok(format!("{pack_id}:{sticker_id}"))
    } else {
        Err(failure(ErrorKind::InvalidParams, "Invalid sticker"))
    }
}

/// How long a pin lasts, a Java int on the daemon's side; -1 is until unpinned.
pub fn pin_duration(seconds: Option<u32>) -> i32 {
    match seconds {
        None | Some(0) => -1,
        Some(seconds) => i32::try_from(seconds).unwrap_or(i32::MAX),
    }
}

fn failure_reason(kind: &str) -> FailureReason {
    match kind {
        "NETWORK_FAILURE" => FailureReason::Network,
        "UNREGISTERED_FAILURE" => FailureReason::Unregistered,
        "IDENTITY_FAILURE" => FailureReason::UntrustedIdentity,
        "RATE_LIMIT_FAILURE" => FailureReason::RateLimited,
        _ => FailureReason::Unknown,
    }
}

/// The name a receipt's failure is written with.
fn reason_name(reason: FailureReason) -> &'static str {
    match reason {
        FailureReason::Network => "network",
        FailureReason::Unregistered => "unregistered",
        FailureReason::UntrustedIdentity => "untrusted-identity",
        FailureReason::RateLimited => "rate-limited",
        FailureReason::Unknown => "unknown",
    }
}

/// What `markRead` did, from its `sendReceipt` replies, one per author. The receipt is the first
/// failure if there is one; so is the sync, and it is unreported if a reply did not say.
pub fn summarise_read_replies(replies: &[Value]) -> ReadSummary {
    let mut receipts = Vec::new();
    let mut syncs = Vec::new();
    for reply in replies {
        let reply = wire::receipt_reply(reply);
        let (results, sync) = reply.map_or_else(Default::default, |r| (r.results, r.sync));
        receipts.extend(
            results
                .iter()
                .map(|r| (r.kind != "SUCCESS").then(|| reason_name(failure_reason(&r.kind)))),
        );
        syncs.push(sync.unwrap_or_else(|| "unreported".to_owned()));
    }
    let receipt = match receipts.iter().find_map(|r| *r) {
        Some(why) => ReceiptOutcome::Failed(why.to_owned()),
        None if receipts.is_empty() => ReceiptOutcome::NoneSent,
        None => ReceiptOutcome::Success,
    };
    let failed = syncs.iter().find(|s| *s != "success" && *s != "unreported");
    let sync = match failed {
        Some(why) if why == "none" => SyncOutcome::NoneSent,
        Some(why) => SyncOutcome::Failed(why.clone()),
        None if syncs.iter().any(|s| s == "unreported") => SyncOutcome::Unreported,
        None if syncs.is_empty() => SyncOutcome::NoneSent,
        None => SyncOutcome::Success,
    };
    ReadSummary {
        receipt,
        sync,
        failure: None,
    }
}

/// Who a send's reply says did not get it.
pub fn recipient_failures(reply: &wire::SendReply) -> Vec<RecipientFailure> {
    reply
        .results
        .iter()
        .filter(|r| r.kind != "SUCCESS")
        .map(|r| {
            let to = r.recipient_address.as_ref();
            let id = wire::address(
                to.and_then(|a| a.uuid.as_ref()),
                to.and_then(|a| a.number.as_ref()),
                None,
            );
            RecipientFailure {
                recipient: ContactId::from(id.unwrap_or(UNKNOWN_RECIPIENT_ID)),
                reason: failure_reason(&r.kind),
            }
        })
        .collect()
}

/// A send that reached nobody is an error whose `data.response` says why for each: it becomes
/// `send-failed`, with those reasons.
pub fn enrich_send_error(mut error: RpcError) -> RpcError {
    let reply = error
        .data
        .as_ref()
        .and_then(|d| wire::send_result(d.get("response")?));
    let Some(reply) = reply else { return error };
    let failures = recipient_failures(&reply);
    if failures.is_empty() {
        return error;
    }
    error.retry_after_secs = reply
        .results
        .iter()
        .find_map(|r| r.retry_after_seconds)
        .map(|s| u64::from(wire::clamp_u32(s)));
    error.error = signal_error(
        ErrorKind::SendFailed,
        error.error.detail,
        crate::errors::Circumstances::default(),
    );
    error.failures = failures;
    error
}
