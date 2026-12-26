//! signal-cli's JSON records (`org.asamk.signal.json.*`). Nearly everything is optional, and nested
//! parts that can be skipped without losing the message are read leniently. Deprecated legacy
//! fields (`source`, `author`, `targetAuthor`) are fallbacks only: the number and uuid are what
//! counts.

#![allow(
    clippy::struct_field_names,
    reason = "the fields are named as signal-cli names them"
)]

use serde::de::{Error as _, IgnoredAny};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use snowdrop_core::backend::PhonePrivacy;

use crate::lenient::{
    Wire, items, list, maybe, object, or_default, private_debug, record, required, strict,
};

/// The longest disappearing-message timer: a protocol `uint32` of seconds.
pub const MAX_EXPIRE_SECONDS: u32 = u32::MAX;

/// The largest whole number JSON readers keep exact.
pub(crate) const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// A time (epoch ms) another message is named by: a positive whole number.
#[derive(Clone, Copy)]
pub(crate) struct Time(pub i64);

#[allow(
    clippy::cast_possible_truncation,
    reason = "checked to be a whole number that fits"
)]
pub(crate) fn whole(value: f64) -> Option<i64> {
    (value.fract() == 0.0 && value.abs() <= MAX_SAFE_INTEGER).then_some(value as i64)
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        whole(f64::deserialize(d)?)
            .filter(|&at| at > 0)
            .map(Time)
            .ok_or_else(|| D::Error::custom("not a time"))
    }
}

/// An id: an empty one names nothing, and must not read as absent.
pub(crate) struct NonEmpty(pub String);

impl<'de> Deserialize<'de> for NonEmpty {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let id = String::deserialize(d)?;
        (!id.is_empty())
            .then_some(Self(id))
            .ok_or_else(|| D::Error::custom("an empty id"))
    }
}

/// A timer in seconds, brought within what the protocol can carry.
pub(crate) struct Seconds(pub u32);

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the range first"
)]
pub(crate) fn clamp_u32(value: f64) -> u32 {
    value.trunc().clamp(0.0, f64::from(u32::MAX)) as u32
}

impl Wire for Seconds {
    fn read(value: Value) -> Option<Self> {
        value.as_f64().map(|n| Self(clamp_u32(n)))
    }
}

impl Wire for Time {
    fn read(value: Value) -> Option<Self> {
        Self::deserialize(value).ok()
    }
}

impl Wire for NonEmpty {
    fn read(value: Value) -> Option<Self> {
        Self::deserialize(value).ok()
    }
}

/// Our identity for an address: the ACI when known (stable), else the number.
pub(crate) fn address<'a>(
    uuid: Option<&'a String>,
    number: Option<&'a String>,
    legacy: Option<&'a String>,
) -> Option<&'a str> {
    uuid.or(number).or(legacy).map(String::as_str)
}

/// The fields of a struct of the wire: all of them optional unless the attribute says otherwise.
macro_rules! wire_struct {
    ($(#[$meta:meta])* $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub(crate) struct $name { $($body)* }
        record!($name);
    };
}

wire_struct!(Mention {
    #[serde(default, deserialize_with = "maybe")]
    pub number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub uuid: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub name: Option<String>,
    pub start: f64,
    pub length: f64,
});

/// `{style, start, length}`, or the CLI's `"start:length:STYLE"`, which some wrappers forward.
#[derive(Deserialize)]
pub(crate) struct StyleSpan {
    pub style: String,
    pub start: f64,
    pub length: f64,
}

impl Wire for StyleSpan {
    fn read(value: Value) -> Option<Self> {
        let Value::String(text) = value else {
            return object(value);
        };
        let number = |part: &str| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse::<f64>().ok())?
        };
        let mut parts = text.splitn(3, ':');
        let (start, length) = (number(parts.next()?)?, number(parts.next()?)?);
        let style = parts.next()?;
        let named =
            !style.is_empty() && style.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_');
        named.then(|| Self {
            style: style.to_owned(),
            start,
            length,
        })
    }
}

fn octet_stream() -> String {
    "application/octet-stream".to_owned()
}

wire_struct!(Attachment {
    #[serde(default, deserialize_with = "maybe")]
    pub content_type: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub filename: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub size: Option<f64>,
    #[serde(default, deserialize_with = "maybe")]
    pub width: Option<f64>,
    #[serde(default, deserialize_with = "maybe")]
    pub height: Option<f64>,
    #[serde(default, deserialize_with = "maybe")]
    pub is_voice_note: Option<bool>,
    #[serde(default, deserialize_with = "maybe")]
    pub client_uuid: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub digest: Option<String>,
});

impl Attachment {
    pub(crate) fn content_type_or_default(&self) -> String {
        self.content_type.clone().unwrap_or_else(octet_stream)
    }
}

wire_struct!(Preview {
    pub url: String,
    #[serde(default, deserialize_with = "maybe")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub image: Option<Attachment>,
});

wire_struct!(IdOnly {
    #[serde(default, deserialize_with = "maybe")]
    pub id: Option<String>,
});

wire_struct!(QuotedFile {
    #[serde(default, deserialize_with = "maybe")]
    pub content_type: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub filename: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub thumbnail: Option<IdOnly>,
});

impl QuotedFile {
    pub(crate) fn content_type_or_default(&self) -> String {
        self.content_type.clone().unwrap_or_else(octet_stream)
    }
}

wire_struct!(Quote {
    pub id: Time,
    #[serde(default, deserialize_with = "maybe")]
    pub author: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub author_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub author_uuid: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub text: Option<String>,
    #[serde(default, deserialize_with = "list")]
    pub mentions: Vec<Mention>,
    #[serde(default, deserialize_with = "list")]
    pub attachments: Vec<QuotedFile>,
    #[serde(default, deserialize_with = "list")]
    pub text_styles: Vec<StyleSpan>,
});

wire_struct!(Reaction {
    pub emoji: String,
    #[serde(default, deserialize_with = "maybe")]
    pub target_author: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub target_author_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub target_author_uuid: Option<String>,
    pub target_sent_timestamp: Time,
    #[serde(default, deserialize_with = "maybe")]
    pub is_remove: Option<bool>,
});

// The target of an admin delete, a pin or an unpin.
wire_struct!(Target {
    #[serde(default, deserialize_with = "maybe")]
    pub target_author: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub target_author_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub target_author_uuid: Option<String>,
    pub target_sent_timestamp: Time,
});

wire_struct!(GroupInfo {
    pub group_id: NonEmpty,
    /// `UPDATE` for a change to the group, `DELIVER` for an ordinary message.
    #[serde(default, deserialize_with = "maybe", rename = "type")]
    pub kind: Option<String>,
});

wire_struct!(PersonName {
    #[serde(default, deserialize_with = "maybe")]
    pub nickname: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub given: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub family: Option<String>,
});

wire_struct!(ContactAvatar {
    #[serde(default, deserialize_with = "maybe")]
    pub attachment: Option<IdOnly>,
});

wire_struct!(SharedContact {
    #[serde(default, deserialize_with = "maybe")]
    pub name: Option<PersonName>,
    #[serde(default, deserialize_with = "maybe")]
    pub organization: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub avatar: Option<ContactAvatar>,
});

wire_struct!(PollCreate {
    pub question: String,
    #[serde(default, deserialize_with = "maybe")]
    pub allow_multiple: Option<bool>,
    #[serde(default, deserialize_with = "list")]
    pub options: Vec<String>,
});

wire_struct!(PollVote {
    #[serde(default, deserialize_with = "maybe")]
    pub author: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub author_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub author_uuid: Option<String>,
    pub target_sent_timestamp: Time,
    #[serde(default, deserialize_with = "list")]
    pub option_indexes: Vec<f64>,
    #[serde(default, deserialize_with = "maybe")]
    pub vote_count: Option<f64>,
});

wire_struct!(Sticker {
    pub pack_id: String,
    pub sticker_id: f64,
});

wire_struct!(RemoteDelete { pub timestamp: Time, });

wire_struct!(PollTerminate { pub target_sent_timestamp: Time, });

wire_struct!(CustomEmoji {
    pub name: String,
    #[serde(deserialize_with = "required")]
    pub attachment: Attachment,
});

wire_struct!(DataMessage {
    pub timestamp: f64,
    #[serde(default, deserialize_with = "maybe")]
    pub message: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub expires_in_seconds: Option<Seconds>,
    #[serde(default, deserialize_with = "maybe")]
    pub is_expiration_update: Option<bool>,
    #[serde(default, deserialize_with = "maybe")]
    pub view_once: Option<bool>,
    #[serde(default)]
    pub group_call_update: Option<IgnoredAny>,
    #[serde(default, deserialize_with = "maybe")]
    pub reaction: Option<Reaction>,
    #[serde(default, deserialize_with = "maybe")]
    pub quote: Option<Quote>,
    #[serde(default)]
    pub payment: Option<IgnoredAny>,
    #[serde(default, deserialize_with = "list")]
    pub mentions: Vec<Mention>,
    #[serde(default, deserialize_with = "list")]
    pub attachments: Vec<Attachment>,
    #[serde(default, deserialize_with = "list")]
    pub previews: Vec<Preview>,
    #[serde(default, deserialize_with = "maybe")]
    pub sticker: Option<Sticker>,
    #[serde(default, deserialize_with = "maybe")]
    pub remote_delete: Option<RemoteDelete>,
    #[serde(default, deserialize_with = "list")]
    pub contacts: Vec<SharedContact>,
    #[serde(default, deserialize_with = "maybe")]
    pub poll_create: Option<PollCreate>,
    #[serde(default, deserialize_with = "maybe")]
    pub poll_vote: Option<PollVote>,
    #[serde(default, deserialize_with = "maybe")]
    pub poll_terminate: Option<PollTerminate>,
    #[serde(default, deserialize_with = "list")]
    pub text_styles: Vec<StyleSpan>,
    // A group id that does not read must drop the message, not make it a direct one.
    #[serde(default, deserialize_with = "strict")]
    pub group_info: Option<GroupInfo>,
    #[serde(default, deserialize_with = "maybe")]
    pub pin_message: Option<Target>,
    #[serde(default, deserialize_with = "maybe")]
    pub unpin_message: Option<Target>,
    #[serde(default, deserialize_with = "maybe")]
    pub admin_delete: Option<Target>,
    /// Snowdrop's custom-emoji extension (patches/signal-cli).
    #[serde(default, deserialize_with = "list")]
    pub custom_emoji: Vec<CustomEmoji>,
});

wire_struct!(EditMessage {
    pub target_sent_timestamp: Time,
    #[serde(deserialize_with = "required")]
    pub data_message: DataMessage,
});

wire_struct!(Destination {
    #[serde(default, deserialize_with = "maybe")]
    pub destination: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub destination_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub destination_uuid: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub edit_message: Option<EditMessage>,
});

/// A message sent from another of our devices. The data message's fields sit beside the
/// destination, and `timestamp` is there only when there is one.
pub(crate) struct SentTranscript {
    pub to: Destination,
    pub data_message: Option<DataMessage>,
}

impl Wire for SentTranscript {
    fn read(value: Value) -> Option<Self> {
        if !value.is_object() {
            return None;
        }
        let to = Destination::deserialize(&value).ok()?;
        let has_data = value.get("timestamp").is_some_and(|t| !t.is_null());
        Some(Self {
            to,
            data_message: if has_data { object(value) } else { None },
        })
    }
}

wire_struct!(SyncRead {
    #[serde(default, deserialize_with = "maybe")]
    pub sender: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub sender_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub sender_uuid: Option<String>,
    pub timestamp: Time,
});

// A message request answered on the phone.
wire_struct!(RequestResponse {
    #[serde(default, deserialize_with = "maybe", rename = "type")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub thread_aci: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub thread_e164: Option<String>,
    #[serde(default, deserialize_with = "strict")]
    pub group_id: Option<NonEmpty>,
});

// A safety number marked on the phone.
wire_struct!(Verified {
    #[serde(default, deserialize_with = "maybe")]
    pub destination_aci: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub destination_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub state: Option<String>,
});

// A chat named by a "delete for me" (patches/signal-cli 0027).
wire_struct!(DeletedThread {
    /// An ACI, or `PNI:` and a PNI.
    #[serde(default, deserialize_with = "maybe")]
    pub thread_service_id: Option<String>,
    #[serde(default, deserialize_with = "maybe", rename = "threadE164")]
    pub thread_e164: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub thread_group_id: Option<String>,
});

wire_struct!(DeletedMessage {
    #[serde(default, deserialize_with = "maybe")]
    pub author_service_id: Option<String>,
    #[serde(default, deserialize_with = "maybe", rename = "authorE164")]
    pub author_e164: Option<String>,
    pub sent_timestamp: Time,
});

wire_struct!(MessageDeletes {
    #[serde(default, deserialize_with = "maybe")]
    pub conversation: Option<DeletedThread>,
    #[serde(default, deserialize_with = "list")]
    pub messages: Vec<DeletedMessage>,
});

wire_struct!(ConversationDelete {
    #[serde(default, deserialize_with = "maybe")]
    pub conversation: Option<DeletedThread>,
    #[serde(default, deserialize_with = "list")]
    pub most_recent_messages: Vec<DeletedMessage>,
    #[serde(default, deserialize_with = "list")]
    pub most_recent_non_expiring_messages: Vec<DeletedMessage>,
    #[serde(default, deserialize_with = "maybe")]
    pub is_full_delete: Option<bool>,
});

wire_struct!(LocalOnlyDelete {
    #[serde(default, deserialize_with = "maybe")]
    pub conversation: Option<DeletedThread>,
});

// One file removed from a message (0028); the byte fields are base64.
wire_struct!(AttachmentDelete {
    #[serde(default, deserialize_with = "maybe")]
    pub conversation: Option<DeletedThread>,
    #[serde(default, deserialize_with = "maybe")]
    pub target_message: Option<DeletedMessage>,
    #[serde(default, deserialize_with = "maybe")]
    pub client_uuid: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub fallback_digest: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub fallback_plaintext_hash: Option<String>,
});

wire_struct!(DeleteForMe {
    #[serde(default, deserialize_with = "list")]
    pub message_deletes: Vec<MessageDeletes>,
    #[serde(default, deserialize_with = "list")]
    pub conversation_deletes: Vec<ConversationDelete>,
    #[serde(default, deserialize_with = "list")]
    pub local_only_conversation_deletes: Vec<LocalOnlyDelete>,
    #[serde(default, deserialize_with = "list")]
    pub attachment_deletes: Vec<AttachmentDelete>,
});

wire_struct!(SyncMessage {
    #[serde(default, deserialize_with = "maybe")]
    pub message_request_response: Option<RequestResponse>,
    #[serde(default, deserialize_with = "maybe")]
    pub delete_for_me: Option<DeleteForMe>,
    #[serde(default, deserialize_with = "maybe")]
    pub verified: Option<Verified>,
    #[serde(default, deserialize_with = "maybe")]
    pub sent_message: Option<SentTranscript>,
    #[serde(default, deserialize_with = "list")]
    pub blocked_numbers: Vec<String>,
    #[serde(default, deserialize_with = "list")]
    pub blocked_group_ids: Vec<String>,
    #[serde(default, deserialize_with = "list")]
    pub read_messages: Vec<SyncRead>,
    /// `CONTACTS_SYNC`, `GROUPS_SYNC` or nothing.
    #[serde(default, deserialize_with = "maybe", rename = "type")]
    pub kind: Option<String>,
});

wire_struct!(Receipt {
    #[serde(default, deserialize_with = "maybe")]
    pub is_delivery: Option<bool>,
    #[serde(default, deserialize_with = "maybe")]
    pub is_read: Option<bool>,
    #[serde(default, deserialize_with = "maybe")]
    pub is_viewed: Option<bool>,
    #[serde(default, deserialize_with = "list")]
    pub timestamps: Vec<Time>,
});

wire_struct!(Typing {
    pub action: String,
    #[serde(default, deserialize_with = "maybe")]
    pub timestamp: Option<f64>,
    #[serde(default, deserialize_with = "strict")]
    pub group_id: Option<NonEmpty>,
});

wire_struct!(Envelope {
    #[serde(default, deserialize_with = "maybe")]
    pub source: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub source_number: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub source_uuid: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub source_name: Option<String>,
    pub timestamp: f64,
    #[serde(default, deserialize_with = "maybe")]
    pub server_received_timestamp: Option<f64>,
    #[serde(default, deserialize_with = "maybe")]
    pub data_message: Option<DataMessage>,
    #[serde(default, deserialize_with = "maybe")]
    pub edit_message: Option<EditMessage>,
    #[serde(default)]
    pub story_message: Option<IgnoredAny>,
    #[serde(default, deserialize_with = "maybe")]
    pub sync_message: Option<SyncMessage>,
    #[serde(default)]
    pub call_message: Option<IgnoredAny>,
    #[serde(default, deserialize_with = "maybe")]
    pub receipt_message: Option<Receipt>,
    #[serde(default, deserialize_with = "maybe")]
    pub typing_message: Option<Typing>,
});

wire_struct!(ReceiveException {
    #[serde(default, deserialize_with = "maybe", rename = "type")]
    pub kind: Option<String>,
});

// One SSE `receive` event: `{ account, envelope?, exception? }`.
wire_struct!(Receive {
    #[serde(default, deserialize_with = "strict")]
    pub envelope: Option<Envelope>,
    #[serde(default, deserialize_with = "maybe")]
    pub exception: Option<ReceiveException>,
});

// ─── RPC results ─────────────────────────────────────────────────────────

/// A result of a call: camel case both ways, and `Debug` without its contents.
macro_rules! result_struct {
    ($(#[$meta:meta])* $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Deserialize, Serialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
        record!($name);
        private_debug!($name);
    };
}

/// An optional text that may be missing or wrong.
macro_rules! optional_fields {
    ($(#[$meta:meta])* $name:ident { $($field:ident),* } { $($rest:tt)* }) => {
        result_struct!($(#[$meta])* $name {
            $(
                #[serde(default, deserialize_with = "maybe", skip_serializing_if = "Option::is_none")]
                pub $field: Option<String>,
            )*
            $($rest)*
        });
    };
}

optional_fields!(
    /// A row of `listAccounts`.
    Account { number, aci } {}
);

optional_fields!(Profile { given_name, family_name, about, about_emoji } {
    #[serde(default, deserialize_with = "maybe", skip_serializing_if = "Option::is_none")]
    pub has_avatar: Option<bool>,
    /// When signal-cli last fetched this profile (epoch ms).
    #[serde(default, deserialize_with = "maybe", skip_serializing_if = "Option::is_none")]
    pub last_update_timestamp: Option<f64>,
});

optional_fields!(
    /// A row of `listContacts`.
    Contact {
        number, uuid, username, name, given_name, family_name, nick_name, nick_given_name,
        nick_family_name
    } {
        #[serde(default, deserialize_with = "or_default")]
        pub is_blocked: bool,
        #[serde(default, deserialize_with = "or_default")]
        pub is_hidden: bool,
        #[serde(default, deserialize_with = "or_default")]
        pub message_expiration_time: f64,
        #[serde(default, deserialize_with = "or_default")]
        pub unregistered: bool,
        /// Chatted with, or their message request accepted.
        #[serde(default, deserialize_with = "or_default")]
        pub profile_sharing: bool,
        #[serde(default, deserialize_with = "maybe")]
        pub profile: Option<Profile>,
    }
);

optional_fields!(GroupMember { number, uuid, label_emoji, label } {
    #[serde(default, deserialize_with = "maybe")]
    pub is_admin: Option<bool>,
});

optional_fields!(MemberAddress { number, uuid } {});

optional_fields!(
    /// A row of `listGroups`.
    Group {
        name, description, permission_add_member, permission_edit_details,
        permission_send_message, group_invite_link
    } {
        pub id: String,
        #[serde(default = "yes", deserialize_with = "or_yes")]
        pub is_member: bool,
        #[serde(default, deserialize_with = "or_default")]
        pub is_blocked: bool,
        #[serde(default, deserialize_with = "or_default")]
        pub message_expiration_time: f64,
        #[serde(default, deserialize_with = "list")]
        pub members: Vec<GroupMember>,
        /// Invited and not yet joined. `None`: an older daemon, so not known.
        #[serde(default, deserialize_with = "maybe_list")]
        pub pending_members: Option<Vec<MemberAddress>>,
        /// Waiting for an admin to let them in through the group link.
        #[serde(default, deserialize_with = "maybe_list")]
        pub requesting_members: Option<Vec<MemberAddress>>,
        #[serde(default, deserialize_with = "maybe_list")]
        pub banned: Option<Vec<MemberAddress>>,
        /// For daemons older than `members[].isAdmin`.
        #[serde(default, deserialize_with = "list")]
        pub admins: Vec<MemberAddress>,
    }
);

fn yes() -> bool {
    true
}

fn or_yes<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    maybe(d).map(|v| v.unwrap_or(true))
}

fn untrusted() -> String {
    "UNTRUSTED".to_owned()
}

fn or_untrusted<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    maybe(d).map(|v| v.unwrap_or_else(untrusted))
}

/// `null` or no field is "not known"; anything else is a list, maybe empty.
fn maybe_list<'de, D: Deserializer<'de>, T: Wire>(d: D) -> Result<Option<Vec<T>>, D::Error> {
    let value = Value::deserialize(d)?;
    Ok((!value.is_null()).then(|| items(value)))
}

optional_fields!(RecipientAddress { uuid, number, username } {});

optional_fields!(SendResultItem { group_id } {
    #[serde(default, deserialize_with = "maybe", skip_serializing_if = "Option::is_none")]
    pub recipient_address: Option<RecipientAddress>,
    /// `SUCCESS`, `NETWORK_FAILURE`, `UNREGISTERED_FAILURE`, `IDENTITY_FAILURE`,
    /// `RATE_LIMIT_FAILURE`, `INVALID_PRE_KEY_FAILURE`.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "maybe", skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<f64>,
});

result_struct!(
    /// The reply to a send.
    SendReply {
        pub timestamp: f64,
        #[serde(default, deserialize_with = "list")]
        pub results: Vec<SendResultItem>,
    }
);

optional_fields!(
    /// The reply to `updateGroup`: a change that needed no message has no timestamp.
    GroupReply { group_id } {
        #[serde(default, deserialize_with = "maybe")]
        pub timestamp: Option<f64>,
    }
);

optional_fields!(
    /// The reply to `sendReceipt`. `sync` is absent before patch 0019.
    ReceiptReply { sync } {
        #[serde(default, deserialize_with = "list")]
        pub results: Vec<SendResultItem>,
    }
);

result_struct!(PackSticker {
    pub id: f64,
    #[serde(default, deserialize_with = "or_default")]
    pub emoji: String,
});

result_struct!(
    /// A row of `listStickerPacks`. Its `url` embeds the pack's key, so it is never read.
    StickerPack {
        pub pack_id: String,
        #[serde(default, deserialize_with = "or_default")]
        pub installed: bool,
        #[serde(default, deserialize_with = "or_default")]
        pub title: String,
        #[serde(default, deserialize_with = "or_default")]
        pub author: String,
        #[serde(default, deserialize_with = "maybe", skip_serializing_if = "Option::is_none")]
        pub cover: Option<PackSticker>,
        #[serde(default, deserialize_with = "list")]
        pub stickers: Vec<PackSticker>,
    }
);

optional_fields!(
    /// A row of `getUserStatus`: `uuid` is null for someone not registered.
    UserStatus { recipient, number, username, uuid } {
        #[serde(default, deserialize_with = "or_default")]
        pub is_registered: bool,
    }
);

optional_fields!(
    /// A row of `listIdentities`. The key's own fingerprint is never read.
    Identity { number, uuid, safety_number, scannable_safety_number } {
        #[serde(default = "untrusted", deserialize_with = "or_untrusted")]
        pub trust_level: String,
    }
);

result_struct!(StartLink {
    pub device_link_uri: String,
});
optional_fields!(FinishLink { number, aci, history_transfer } {});
result_struct!(AttachmentData { pub data: String, });
result_struct!(DeletedAttachments { pub deleted: f64, });
optional_fields!(Version { version } {});

macro_rules! readers {
    ($($(#[$meta:meta])* $one:ident: $type:ty),* $(,)?) => {$(
        $(#[$meta])*
        pub fn $one(value: &Value) -> Option<$type> {
            <$type>::read(value.clone())
        }
    )*};
}

readers!(
    contact: Contact,
    group: Group,
    send_result: SendReply,
    group_result: GroupReply,
    receipt_reply: ReceiptReply,
    start_link: StartLink,
    finish_link: FinishLink,
    attachment_data: AttachmentData,
    deleted_attachments: DeletedAttachments,
    version: Version,
);

macro_rules! list_readers {
    ($($name:ident: $type:ty),* $(,)?) => {$(
        pub fn $name(value: &Value) -> Vec<$type> {
            items(value.clone())
        }
    )*};
}

list_readers!(
    accounts: Account,
    contacts: Contact,
    groups: Group,
    sticker_packs: StickerPack,
    user_statuses: UserStatus,
    identities: Identity,
);

/// `getConfiguration`: each is absent while the phone has not said.
pub fn phone_privacy(value: &Value) -> Option<PhonePrivacy> {
    let flag = |key| value.get(key).and_then(Value::as_bool);
    value.is_object().then(|| PhonePrivacy {
        read_receipts: flag("readReceipts"),
        typing_indicators: flag("typingIndicators"),
        link_previews: flag("linkPreviews"),
        sealed_sender_indicators: flag("unidentifiedDeliveryIndicators"),
    })
}
